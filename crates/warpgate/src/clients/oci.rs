use super::http::{HttpOptions, create_proxy, parse_user_agent, split_proxies};
use super::http_error::WarpgateHttpClientError;
use oci_client::Client;
use oci_client::client::{Certificate, CertificateEncoding, ClientConfig, ClientProtocol};
use oci_client::secrets::RegistryAuth;
use starbase_utils::{envx, fs};
use std::time::Duration;
use tracing::{debug, instrument, trace, warn};

/// An OCI client that wraps [`oci_client::Client`]s.
///
/// A client keeps the credentials it first pulls with from a registry host, for the
/// rest of its lifetime, so pulls without credentials and pulls with them (from the
/// Docker config of the host, which are the same for every pull) use separate clients.
#[derive(Clone)]
pub struct OciClient {
    anonymous: Client,
    authenticated: Client,
}

impl OciClient {
    /// Return the client to pull with the provided credentials.
    pub fn get_client(&self, auth: &RegistryAuth) -> &Client {
        match auth {
            RegistryAuth::Anonymous => &self.anonymous,
            _ => &self.authenticated,
        }
    }
}

/// Create an OCI client with the provided options, that'll be
/// used for interacting with OCI registries.
#[instrument(skip(options))]
pub fn create_oci_client_with_options(
    options: &HttpOptions,
) -> Result<OciClient, WarpgateHttpClientError> {
    create_oci_client_with_protocol(options, ClientProtocol::Https)
}

pub(crate) fn create_oci_client_with_protocol(
    options: &HttpOptions,
    protocol: ClientProtocol,
) -> Result<OciClient, WarpgateHttpClientError> {
    debug!("Creating OCI client");

    let user_agent = get_user_agent(options)?;
    let (insecure_proxies, secure_proxies) = split_proxies(options);
    let http_proxy = get_first_proxy(insecure_proxies, false)?;
    let https_proxy = get_first_proxy(secure_proxies, true)?;
    let root_certs = get_root_certs(options)?;
    let timeouts = !envx::bool_var("WARPGATE_OCI_NO_TIMEOUTS");

    if options.allow_invalid_certs {
        trace!("Allowing invalid certificates (I hope you know what you're doing!)");
    }

    let create_client = || {
        let config = ClientConfig {
            protocol: protocol.clone(),
            accept_invalid_certificates: options.allow_invalid_certs,
            extra_root_certificates: root_certs.clone(),
            read_timeout: timeouts.then_some(Duration::from_mins(5)),
            connect_timeout: timeouts.then_some(Duration::from_mins(1)),
            user_agent,
            http_proxy: http_proxy.clone(),
            https_proxy: https_proxy.clone(),
            ..ClientConfig::default()
        };

        Client::try_from(config).map_err(|error| WarpgateHttpClientError::OciClient {
            error: Box::new(error),
        })
    };

    let client = OciClient {
        anonymous: create_client()?,
        authenticated: create_client()?,
    };

    debug!("Created OCI client");

    Ok(client)
}

fn get_user_agent(options: &HttpOptions) -> Result<&'static str, WarpgateHttpClientError> {
    let Some(user_agent) = &options.user_agent else {
        return Ok(concat!("warpgate@", env!("CARGO_PKG_VERSION")));
    };

    trace!(user_agent, "Using a user provided user agent");

    parse_user_agent(user_agent)?;

    // The client requires a static string, so this leaks once per client
    Ok(Box::leak(user_agent.clone().into_boxed_str()))
}

fn get_first_proxy(
    proxies: Vec<&String>,
    secure: bool,
) -> Result<Option<String>, WarpgateHttpClientError> {
    // Validate all of them, like the HTTP client
    for proxy in &proxies {
        create_proxy(proxy, secure)?;
    }

    let Some(proxy) = proxies.first() else {
        return Ok(None);
    };

    trace!(
        proxy,
        "Adding {} proxy to client",
        if secure { "secure" } else { "insecure" }
    );

    // Like the HTTP client, which only uses the first proxy that matches a request
    if proxies.len() > 1 {
        trace!(proxies = ?&proxies[1..], "Only the first proxy is used, ignoring the others");
    }

    Ok(Some(proxy.to_string()))
}

fn get_root_certs(options: &HttpOptions) -> Result<Vec<Certificate>, WarpgateHttpClientError> {
    let mut certs = vec![];

    if let Some(root_cert) = &options.root_cert {
        trace!(root_cert = ?root_cert, "Adding user provided root certificate");

        match root_cert.extension().and_then(|ext| ext.to_str()) {
            Some("der" | "DER") => {
                certs.push(Certificate {
                    encoding: CertificateEncoding::Der,
                    data: fs::read_file_bytes(root_cert)?,
                });
            }
            Some("pem" | "PEM") => {
                certs.push(Certificate {
                    encoding: CertificateEncoding::Pem,
                    data: fs::read_file_bytes(root_cert)?,
                });
            }
            _ => {
                warn!(
                    root_cert = ?root_cert,
                    "Invalid root certificate type, must be a DER or PEM file",
                );
            }
        };
    }

    Ok(certs)
}
