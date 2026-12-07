use super::WarpgateHttpClientError;
use crate::helpers::is_insecure_url;
use async_trait::async_trait;
use core::ops::Deref;
use http::Extensions;
use http_cache_reqwest::CacheMode;
use netrc::Netrc;
use regex::Regex;
use reqwest::header::HeaderValue;
use reqwest::redirect::Policy;
use reqwest::{Client, Request, Response, Url};
use reqwest_middleware::{
    ClientBuilder, ClientWithMiddleware, Middleware, Next, RequestBuilder, RequestInitialiser,
};
use reqwest_retry::{
    RetryTransientMiddleware, Retryable, RetryableStrategy, default_on_request_failure,
    default_on_request_success, policies::ExponentialBackoff,
};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use starbase_utils::{
    envx, fs,
    net::{Downloader, NetError},
};
use std::env;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::time::Duration;
use tracing::{debug, instrument, trace, warn};

// ${ENV_VAR}
static ENV_VAR: LazyLock<Regex> = LazyLock::new(|| Regex::new("\\$\\{([A-Z0-9_]+)\\}").unwrap());

// hyper's default HTTP/2 windows (2 MiB per stream) cap a download at about
// 2 MiB per round trip, which is slow on high-latency links. 16 MiB matches the
// ceiling of hyper's adaptive window, and the connection fits two such streams.
const HTTP2_STREAM_WINDOW_SIZE: u32 = 16 * 1024 * 1024;
const HTTP2_CONNECTION_WINDOW_SIZE: u32 = HTTP2_STREAM_WINDOW_SIZE * 2;

/// A downloader that uses our internal HTTP(S) client. Downloads are never read
/// from, or written to, the HTTP cache, as the cache reads the entire response
/// into memory before returning it, and keeps a copy on disk, which for large
/// files (like tool archives) uses as much memory and disk space as the file.
#[derive(Clone, Debug)]
pub struct HttpDownloader {
    client: HttpClient,
    headers: FxHashMap<String, String>,
}

#[async_trait]
impl Downloader for HttpDownloader {
    #[instrument(skip(self))]
    async fn download(&self, url: Url) -> Result<Response, NetError> {
        let url_string = url.to_string();

        let mut request = self
            .client
            .get(url.clone())
            .with_extension(CacheMode::NoStore);

        if !self.headers.is_empty() {
            for (key, value) in &self.headers {
                request = request.header(key, self.client.expand_env_vars(value));
            }
        }

        request.send().await.map_err(|error| match error {
            // Include the error's causes, like why a redirect was refused,
            // as the retry middleware wraps every error that it returns
            reqwest_middleware::Error::Middleware(inner) => NetError::HttpUnknown {
                error: format!("{inner:#}"),
                url: url_string,
            },
            reqwest_middleware::Error::Reqwest(inner) => NetError::Http {
                error: Box::new(inner),
                url: url_string,
            },
        })
    }
}

// `ClientWithMiddleware` doesn't allow access to their inner `Client`,
// so we unfortunately need to keep a reference to both.
// https://github.com/TrueLayer/reqwest-middleware/issues/203

/// An HTTP(S) client with middleware that wraps [`reqwest::Client`].
#[derive(Clone, Debug)]
pub struct HttpClient {
    client: Client,
    middleware: ClientWithMiddleware,
}

impl HttpClient {
    /// Create a downloader ([`HttpDownloader`]) that utilizes this client.
    pub fn create_downloader(&self) -> HttpDownloader {
        HttpDownloader {
            client: self.clone(),
            headers: FxHashMap::default(),
        }
    }

    /// Create a downloader ([`HttpDownloader`]) that utilizes this client,
    /// and injects the provided headers into each request.
    pub fn create_downloader_with_headers(
        &self,
        headers: FxHashMap<String, String>,
    ) -> HttpDownloader {
        HttpDownloader {
            client: self.clone(),
            headers,
        }
    }

    /// Return the inner [`reqwest::Client`].
    pub fn as_inner(&self) -> &Client {
        &self.client
    }

    /// Map a [`reqwest_middleware::Error`] for the provided URL
    /// into a [`WarpgateHttpClientError`].
    pub fn map_error(url: String, error: reqwest_middleware::Error) -> WarpgateHttpClientError {
        match error {
            reqwest_middleware::Error::Middleware(inner) => {
                WarpgateHttpClientError::HttpMiddleware {
                    error: format!("{inner:#}"),
                    url,
                }
            }
            reqwest_middleware::Error::Reqwest(inner) => WarpgateHttpClientError::Http {
                error: Box::new(inner),
                url,
            },
        }
    }

    /// Expand all environment variables (`${VAR}`) in the provided value.
    /// If the environment variable is not set, it will be replaced with the
    /// original `${VAR}` string.
    pub fn expand_env_vars(&self, value: &str) -> String {
        ENV_VAR
            .replace_all(value, |caps: &regex::Captures| {
                env::var(&caps[1]).unwrap_or_else(|_| caps[0].to_string())
            })
            .to_string()
    }
}

impl Deref for HttpClient {
    type Target = ClientWithMiddleware;

    fn deref(&self) -> &Self::Target {
        &self.middleware
    }
}

/// Configures the HTTP(S) client used for making requests.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "kebab-case")]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
pub struct HttpOptions {
    /// Allow invalid certificates. This is dangerous and should only be used as a last resort!
    pub allow_invalid_certs: bool,

    /// Allow downloads from, and redirects to, insecure `http://` URLs, which are
    /// otherwise rejected, excluding loopback hosts (like `localhost`).
    pub allow_insecure_urls: bool,

    /// Absolute path to a directory in which to cache GET and HEAD requests,
    /// excluding downloads (with [`HttpDownloader`]).
    pub cache_dir: Option<PathBuf>,

    /// A list of proxy URLs that all requests should pass through. URLs that start with
    /// `http:` will handle insecure requests, while `https:` will handle secure requests.
    pub proxies: Vec<String>,

    /// Maximum number of times to retry a request if it fails due to a transient error.
    pub retry_count: Option<u32>,

    /// A list of proxy URLs that all `https:` requests should pass through.
    pub secure_proxies: Vec<String>,

    /// Absolute path to the root certificate. Supports `.pem` and `.der` files.
    pub root_cert: Option<PathBuf>,

    /// Override the user agent that is sent with every request.
    pub user_agent: Option<String>,
}

/// Parse a user agent into a header value.
pub(crate) fn parse_user_agent(user_agent: &str) -> Result<HeaderValue, WarpgateHttpClientError> {
    HeaderValue::from_str(user_agent)
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| WarpgateHttpClientError::InvalidUserAgent {
            value: user_agent.to_owned(),
        })
}

/// Split the proxies into those for insecure `http://` requests, and those for
/// secure `https://` requests, in the order they're used.
pub(crate) fn split_proxies(options: &HttpOptions) -> (Vec<&String>, Vec<&String>) {
    let mut insecure_proxies = vec![];
    let mut secure_proxies = options.secure_proxies.iter().collect::<Vec<_>>();

    for proxy in &options.proxies {
        if proxy.starts_with("https:") || (proxy.starts_with("http:") && proxy.contains(":443")) {
            secure_proxies.push(proxy);
        } else if proxy.starts_with("http:") {
            insecure_proxies.push(proxy);
        } else {
            warn!(proxy, "Invalid proxy, only http or https URLs allowed");
        };
    }

    (insecure_proxies, secure_proxies)
}

/// Create a proxy for insecure `http://` requests, or secure `https://` requests.
pub(crate) fn create_proxy(
    proxy: &str,
    secure: bool,
) -> Result<reqwest::Proxy, WarpgateHttpClientError> {
    if secure {
        reqwest::Proxy::https(proxy)
    } else {
        reqwest::Proxy::http(proxy)
    }
    .map_err(|error| WarpgateHttpClientError::InvalidProxy {
        url: proxy.to_owned(),
        error: Box::new(error),
    })
}

/// Return true if following a redirect to the next URL would downgrade a request
/// to an insecure `http://` URL. A request that started at an insecure URL may
/// redirect to another, as the request was already insecure.
fn is_insecure_redirect(first: &Url, next: &Url) -> bool {
    is_insecure_url(next.as_str()) && !is_insecure_url(first.as_str())
}

/// Follow redirects like the default policy (up to 10 times), but refuse to
/// follow a redirect to an insecure `http://` URL.
fn create_redirect_policy() -> Policy {
    let default_policy = Policy::default();

    Policy::custom(move |attempt| {
        // The first URL is the original request, not a redirect
        if attempt
            .previous()
            .first()
            .is_some_and(|first| is_insecure_redirect(first, attempt.url()))
        {
            let url = attempt.url().to_string();

            return attempt.error(WarpgateHttpClientError::InsecureRedirect { url });
        }

        default_policy.redirect(attempt)
    })
}

/// Build a [`reqwest::ClientBuilder`] with the provided options.
#[instrument]
pub fn build_http_client(
    options: &HttpOptions,
) -> Result<reqwest::ClientBuilder, WarpgateHttpClientError> {
    let mut client_builder = reqwest::Client::builder()
        .user_agent(format!("warpgate@{}", env!("CARGO_PKG_VERSION")))
        .use_rustls_tls()
        .http2_initial_stream_window_size(HTTP2_STREAM_WINDOW_SIZE)
        .http2_initial_connection_window_size(HTTP2_CONNECTION_WINDOW_SIZE);

    if let Some(user_agent) = &options.user_agent {
        trace!(user_agent, "Using a user provided user agent");

        client_builder = client_builder.user_agent(parse_user_agent(user_agent)?);
    }

    if !envx::bool_var("WARPGATE_HTTP_NO_TIMEOUTS") {
        client_builder = client_builder
            .read_timeout(Duration::from_mins(5))
            .connect_timeout(Duration::from_mins(1));
    }

    if options.allow_insecure_urls {
        trace!("Allowing redirects to insecure URLs");
    } else {
        client_builder = client_builder.redirect(create_redirect_policy());
    }

    if options.allow_invalid_certs {
        trace!("Allowing invalid certificates (I hope you know what you're doing!)");

        client_builder = client_builder.danger_accept_invalid_certs(true);
    }

    if let Some(root_cert) = &options.root_cert {
        trace!(root_cert = ?root_cert, "Adding user provided root certificate");

        match root_cert.extension().and_then(|ext| ext.to_str()) {
            Some("der" | "DER") => {
                client_builder = client_builder.add_root_certificate(
                    reqwest::Certificate::from_der(&fs::read_file_bytes(root_cert)?).map_err(
                        |error| WarpgateHttpClientError::InvalidCert {
                            path: root_cert.to_path_buf(),
                            error: Box::new(error),
                        },
                    )?,
                )
            }
            Some("pem" | "PEM") => {
                client_builder = client_builder.add_root_certificate(
                    reqwest::Certificate::from_pem(&fs::read_file_bytes(root_cert)?).map_err(
                        |error| WarpgateHttpClientError::InvalidCert {
                            path: root_cert.to_path_buf(),
                            error: Box::new(error),
                        },
                    )?,
                )
            }
            _ => {
                warn!(
                    root_cert = ?root_cert,
                    "Invalid root certificate type, must be a DER or PEM file",
                );
            }
        };
    }

    let (insecure_proxies, secure_proxies) = split_proxies(options);

    if !insecure_proxies.is_empty() {
        trace!(proxies = ?insecure_proxies, "Adding insecure proxies to client");

        for proxy in insecure_proxies {
            client_builder = client_builder.proxy(create_proxy(proxy, false)?);
        }
    }

    if !secure_proxies.is_empty() {
        trace!(proxies = ?secure_proxies, "Adding secure proxies to client");

        for proxy in secure_proxies {
            client_builder = client_builder.proxy(create_proxy(proxy, true)?);
        }
    }

    Ok(client_builder)
}

/// Build a [`reqwest_middleware::ClientBuilder`] with the provided options.
#[instrument]
pub fn build_http_middleware(
    client: Client,
    options: &HttpOptions,
) -> Result<ClientBuilder, WarpgateHttpClientError> {
    let mut middleware_builder = ClientBuilder::new(client);

    trace!("Adding retry support");

    middleware_builder =
        middleware_builder.with(RetryTransientMiddleware::new_with_policy_and_strategy(
            ExponentialBackoff::builder().build_with_max_retries(options.retry_count.unwrap_or(3)),
            HttpRetryableStrategy,
        ));

    match NetrcMiddleware::new() {
        Ok(netrc) => {
            trace!("Adding .netrc support");

            middleware_builder = middleware_builder.with_init(netrc);
        }
        Err(error) => {
            if matches!(error, netrc::Error::Parsing { .. }) {
                warn!("Failed to initialize .netrc support: {error}");
            }
        }
    };

    if let Some(cache_dir) = &options.cache_dir
        && !envx::is_docker()
    {
        use http_cache_reqwest::{
            CACacheManager, Cache, CacheOptions, HttpCache, HttpCacheOptions,
        };

        trace!("Adding GET and HEAD request caching");

        middleware_builder = middleware_builder.with(NoStoreWithHeadersMiddleware);
        middleware_builder = middleware_builder.with(Cache(HttpCache {
            manager: CACacheManager {
                path: cache_dir.to_owned(),
                remove_opts: Default::default(),
            },
            mode: CacheMode::Default,
            options: HttpCacheOptions {
                // https://github.com/kornelski/rusty-http-cache-semantics
                cache_options: Some(CacheOptions {
                    cache_heuristic: 0.025,
                    ..Default::default()
                }),
                max_ttl: Some(Duration::from_secs(604800)), // 7 days
                ..Default::default()
            },
        }));
    }

    Ok(middleware_builder)
}

/// Decides which responses and errors are retried, extending the default
/// strategy (server errors, timeouts, and connection failures) with status
/// codes that are outside of the HTTP specification.
struct HttpRetryableStrategy;

impl RetryableStrategy for HttpRetryableStrategy {
    fn handle(&self, result: &Result<Response, reqwest_middleware::Error>) -> Option<Retryable> {
        match result {
            // Non-standard status codes give no indication that a failure is
            // permanent, so treat them as transient. For example, GitHub release
            // downloads may redirect to an already expired signed URL, which
            // responds with a 618, and retrying from the original URL will
            // redirect to a freshly signed URL.
            Ok(response) if response.status().as_u16() >= 600 => Some(Retryable::Transient),
            Ok(response) => default_on_request_success(response),
            Err(error) => default_on_request_failure(error),
        }
    }
}

/// Create an HTTP(S) client that'll be used for downloading files.
pub fn create_http_client() -> Result<HttpClient, WarpgateHttpClientError> {
    create_http_client_with_options(&HttpOptions::default())
}

/// Create an HTTP(S) client with the provided options, that'll be
/// used for downloading files.
#[instrument]
pub fn create_http_client_with_options(
    options: &HttpOptions,
) -> Result<HttpClient, WarpgateHttpClientError> {
    debug!("Creating HTTP client");

    let client =
        build_http_client(options)?
            .build()
            .map_err(|error| WarpgateHttpClientError::Client {
                error: Box::new(error),
            })?;

    trace!("Applying middleware to client");

    let middleware = build_http_middleware(client.clone(), options)?.build();

    debug!("Created HTTP client");

    Ok(HttpClient { client, middleware })
}

/// HTTP client middleware that keeps requests with headers out of the request cache,
/// as it stores the headers of a request (like credentials, or values expanded from
/// environment variables) in clear text, alongside its response. Headers that the
/// client adds to every request (like the user agent) are added after middleware.
struct NoStoreWithHeadersMiddleware;

#[async_trait]
impl Middleware for NoStoreWithHeadersMiddleware {
    async fn handle(
        &self,
        req: Request,
        extensions: &mut Extensions,
        next: Next<'_>,
    ) -> reqwest_middleware::Result<Response> {
        if !req.headers().is_empty() {
            extensions.insert(CacheMode::NoStore);
        }

        next.run(req, extensions).await
    }
}

/// HTTP client middleware that applies credentials from
/// the user's `.netrc` file to each request.
pub struct NetrcMiddleware {
    nrc: Netrc,
}

impl NetrcMiddleware {
    /// Create a new middleware instance by loading the `.netrc` file.
    pub fn new() -> netrc::Result<Self> {
        Netrc::new().map(|nrc| NetrcMiddleware { nrc })
    }
}

impl RequestInitialiser for NetrcMiddleware {
    fn init(&self, req: RequestBuilder) -> RequestBuilder {
        match req.try_clone() {
            Some(nr) => nr
                .try_clone()
                .unwrap()
                .build()
                .ok()
                .and_then(|r| {
                    r.url()
                        .host_str()
                        .and_then(|host| {
                            self.nrc
                                .hosts
                                .get(host)
                                .or_else(|| self.nrc.hosts.get("default"))
                        })
                        .map(|auth| {
                            nr.basic_auth(
                                &auth.login,
                                if auth.password.is_empty() {
                                    None
                                } else {
                                    Some(&auth.password)
                                },
                            )
                        })
                })
                .unwrap_or(req),
            None => req,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_insecure(first: &str, next: &str) -> bool {
        is_insecure_redirect(&Url::parse(first).unwrap(), &Url::parse(next).unwrap())
    }

    #[test]
    fn refuses_a_redirect_from_a_secure_to_an_insecure_url() {
        assert!(is_insecure(
            "https://example.com/file",
            "http://example.com/file"
        ));
        assert!(is_insecure(
            "http://localhost/file",
            "http://example.com/file"
        ));
    }

    #[test]
    fn allows_a_redirect_to_a_secure_or_loopback_url() {
        assert!(!is_insecure(
            "https://example.com/file",
            "https://example.org/file"
        ));
        assert!(!is_insecure(
            "https://example.com/file",
            "http://127.0.0.1/file"
        ));
        assert!(!is_insecure(
            "http://example.com/file",
            "https://example.com/file"
        ));
    }

    #[test]
    fn allows_a_redirect_when_the_request_started_at_an_insecure_url() {
        assert!(!is_insecure(
            "http://example.com/file",
            "http://example.org/file"
        ));
    }
}
