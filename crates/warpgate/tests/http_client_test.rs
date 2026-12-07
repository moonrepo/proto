use rustc_hash::FxHashMap;
use starbase_utils::net::Downloader;
use std::env;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use warpgate::{HttpOptions, create_http_client, create_http_client_with_options};

// Env var names are unique per test since tests run in parallel threads
// within the same process.
fn set_env(key: &str, value: &str) {
    unsafe { env::set_var(key, value) };
}

// Read the raw request head from the stream.
fn read_request_head(stream: &mut TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];

    loop {
        let bytes = stream.read(&mut buffer).unwrap();
        request.extend_from_slice(&buffer[..bytes]);

        if bytes == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }

    String::from_utf8_lossy(&request).into_owned()
}

// Accept a single connection, capture the raw request head, and reply
// with an empty 200 so the client resolves without retrying.
fn spawn_server(listener: TcpListener) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request_head(&mut stream);

        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .unwrap();

        request
    })
}

// Build a raw response that closes the connection, so that
// every request (including retries) opens a new connection.
fn build_response(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

// Accept connections until the test ends, record the path of every request,
// and reply with the response returned by the handler for that path. The
// thread is never joined, as it blocks waiting for a connection that never comes.
fn spawn_routing_server(
    mut handler: impl FnMut(&str) -> String + Send + 'static,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let paths = Arc::new(Mutex::new(vec![]));
    let paths_clone = Arc::clone(&paths);

    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let request = read_request_head(&mut stream);
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            let response = handler(&path);

            paths_clone.lock().unwrap().push(path);
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    (addr, paths)
}

// Download a file with the provided options, and return the raw request head.
async fn capture_request(options: HttpOptions) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = spawn_server(listener);

    let downloader = create_http_client_with_options(&options)
        .unwrap()
        .create_downloader();

    downloader
        .download(format!("http://{addr}/file.txt").parse().unwrap())
        .await
        .unwrap();

    server.join().unwrap()
}

mod expand_env_vars {
    use super::*;

    #[test]
    fn expands_set_var() {
        set_env("WARPGATE_TEST_EXPAND_SINGLE", "abc123");

        let client = create_http_client().unwrap();

        assert_eq!(
            client.expand_env_vars("Bearer ${WARPGATE_TEST_EXPAND_SINGLE}"),
            "Bearer abc123"
        );
    }

    #[test]
    fn expands_var_set_to_empty_string() {
        set_env("WARPGATE_TEST_EXPAND_EMPTY", "");

        let client = create_http_client().unwrap();

        assert_eq!(
            client.expand_env_vars("Bearer ${WARPGATE_TEST_EXPAND_EMPTY}"),
            "Bearer "
        );
    }

    #[test]
    fn keeps_placeholder_when_var_unset() {
        let client = create_http_client().unwrap();

        assert_eq!(
            client.expand_env_vars("Bearer ${WARPGATE_TEST_EXPAND_UNSET}"),
            "Bearer ${WARPGATE_TEST_EXPAND_UNSET}"
        );
    }

    #[test]
    fn expands_multiple_vars_and_keeps_unset_ones() {
        set_env("WARPGATE_TEST_EXPAND_MIXED_SET", "abc");

        let client = create_http_client().unwrap();

        assert_eq!(
            client.expand_env_vars(
                "${WARPGATE_TEST_EXPAND_MIXED_SET}:${WARPGATE_TEST_EXPAND_MIXED_UNSET}"
            ),
            "abc:${WARPGATE_TEST_EXPAND_MIXED_UNSET}"
        );
    }

    #[test]
    fn expands_repeated_occurrences_of_same_var() {
        set_env("WARPGATE_TEST_EXPAND_REPEAT", "xyz");

        let client = create_http_client().unwrap();

        assert_eq!(
            client.expand_env_vars(
                "${WARPGATE_TEST_EXPAND_REPEAT} and ${WARPGATE_TEST_EXPAND_REPEAT}"
            ),
            "xyz and xyz"
        );
    }

    #[test]
    fn returns_value_without_placeholders_unchanged() {
        let client = create_http_client().unwrap();

        assert_eq!(client.expand_env_vars(""), "");
        assert_eq!(
            client.expand_env_vars("application/vnd.github+json"),
            "application/vnd.github+json"
        );
    }

    // Only the `${VAR}` syntax is supported, where VAR is uppercase
    // alphanumeric or underscore.
    #[test]
    fn ignores_unsupported_syntax_even_when_var_is_set() {
        set_env("WARPGATE_TEST_EXPAND_BRACELESS", "abc");
        set_env("warpgate_test_expand_lower", "abc");

        let client = create_http_client().unwrap();

        for value in [
            "$WARPGATE_TEST_EXPAND_BRACELESS",
            "${warpgate_test_expand_lower}",
            "${WARPGATE-TEST-EXPAND-DASHES}",
            "${}",
        ] {
            assert_eq!(client.expand_env_vars(value), value);
        }
    }
}

mod downloader_headers {
    use super::*;

    #[tokio::test]
    async fn expands_env_vars_in_request_headers() {
        set_env("WARPGATE_TEST_DOWNLOAD_TOKEN", "wg-secret-value");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = spawn_server(listener);

        let downloader = create_http_client()
            .unwrap()
            .create_downloader_with_headers(FxHashMap::from_iter([(
                "Authorization".into(),
                "Bearer ${WARPGATE_TEST_DOWNLOAD_TOKEN}".into(),
            )]));

        let response = downloader
            .download(format!("http://{addr}/file.txt").parse().unwrap())
            .await
            .unwrap();

        assert_eq!(response.status().as_u16(), 200);

        let request = server.join().unwrap();

        assert!(!request.contains("${"));
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer wg-secret-value")
        );
    }
}

mod user_agent {
    use super::*;

    #[tokio::test]
    async fn keeps_client_default_when_not_configured() {
        let request = capture_request(HttpOptions::default()).await;

        assert!(request.contains(&format!(
            "user-agent: warpgate@{}\r\n",
            env!("CARGO_PKG_VERSION")
        )));
    }

    #[tokio::test]
    async fn sends_configured_value() {
        let request = capture_request(HttpOptions {
            user_agent: Some("acme-corp/1.2.3 (+https://acme.corp)".into()),
            ..Default::default()
        })
        .await;

        assert!(request.contains("user-agent: acme-corp/1.2.3 (+https://acme.corp)\r\n"));
        assert!(!request.contains("warpgate@"));
    }

    #[test]
    fn errors_when_empty() {
        let error = create_http_client_with_options(&HttpOptions {
            user_agent: Some("".into()),
            ..Default::default()
        })
        .unwrap_err();

        assert!(error.to_string().starts_with("Invalid user agent"));
    }

    #[test]
    fn errors_when_not_a_valid_header_value() {
        for value in [
            "proto\nX-Injected: yes",
            "proto\rX-Injected: yes",
            "proto\u{0}",
        ] {
            let error = create_http_client_with_options(&HttpOptions {
                user_agent: Some(value.into()),
                ..Default::default()
            })
            .unwrap_err();

            assert!(error.to_string().starts_with("Invalid user agent"));
        }
    }
}

mod retries {
    use super::*;

    fn create_downloader(retry_count: u32) -> warpgate::HttpDownloader {
        create_http_client_with_options(&HttpOptions {
            retry_count: Some(retry_count),
            ..Default::default()
        })
        .unwrap()
        .create_downloader()
    }

    async fn download(retry_count: u32, addr: SocketAddr, path: &str) -> (u16, String) {
        let response = create_downloader(retry_count)
            .download(format!("http://{addr}{path}").parse().unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();

        (status, response.text().await.unwrap())
    }

    // Mimics GitHub release downloads, which redirect to a signed URL that
    // may have already expired, responding with a non-standard 618.
    #[tokio::test]
    async fn retries_non_standard_status_from_the_original_url() {
        let mut attempt = 0;

        let (addr, paths) = spawn_routing_server(move |path| match path {
            "/download" => {
                attempt += 1;

                let location = if attempt == 1 { "/expired" } else { "/fresh" };

                build_response("302 Found", &format!("location: {location}\r\n"), "")
            }
            "/expired" => build_response("618 Unknown", "", "jwt:expired"),
            _ => build_response("200 OK", "", "contents"),
        });

        let (status, body) = download(3, addr, "/download").await;

        assert_eq!(status, 200);
        assert_eq!(body, "contents");
        assert_eq!(
            *paths.lock().unwrap(),
            ["/download", "/expired", "/download", "/fresh"]
        );
    }

    #[tokio::test]
    async fn returns_non_standard_status_when_retries_are_exhausted() {
        let (addr, paths) =
            spawn_routing_server(|_| build_response("618 Unknown", "", "jwt:expired"));

        let (status, _) = download(1, addr, "/file").await;

        assert_eq!(status, 618);
        assert_eq!(*paths.lock().unwrap(), ["/file", "/file"]);
    }

    #[tokio::test]
    async fn retries_server_errors() {
        let mut attempt = 0;

        let (addr, paths) = spawn_routing_server(move |_| {
            attempt += 1;

            if attempt == 1 {
                build_response("503 Service Unavailable", "", "")
            } else {
                build_response("200 OK", "", "contents")
            }
        });

        let (status, _) = download(3, addr, "/file").await;

        assert_eq!(status, 200);
        assert_eq!(*paths.lock().unwrap(), ["/file", "/file"]);
    }

    #[tokio::test]
    async fn doesnt_retry_client_errors() {
        let (addr, paths) = spawn_routing_server(|_| build_response("404 Not Found", "", ""));

        let (status, _) = download(3, addr, "/file").await;

        assert_eq!(status, 404);
        assert_eq!(*paths.lock().unwrap(), ["/file"]);
    }
}

mod redirects {
    use super::*;
    use std::error::Error;

    // Download a file whose URL redirects to the provided location, and
    // return the download's status (or its error chain) and requested paths.
    async fn download(
        options: HttpOptions,
        location: &'static str,
    ) -> (Result<u16, String>, Vec<String>) {
        let (addr, paths) = spawn_routing_server(move |path| match path {
            "/start" => build_response("302 Found", &format!("location: {location}\r\n"), ""),
            _ => build_response("200 OK", "", ""),
        });

        let result = create_http_client_with_options(&HttpOptions {
            retry_count: Some(0),
            ..options
        })
        .unwrap()
        .create_downloader()
        .download(format!("http://{addr}/start").parse().unwrap())
        .await
        .map(|response| response.status().as_u16())
        .map_err(|error| {
            let mut chain = error.to_string();
            let mut source = error.source();

            while let Some(error) = source {
                chain.push_str(&format!(": {error}"));
                source = error.source();
            }

            chain
        });

        let paths = paths.lock().unwrap().clone();

        (result, paths)
    }

    #[tokio::test]
    async fn refuses_a_redirect_to_an_insecure_url() {
        let (result, paths) =
            download(HttpOptions::default(), "http://example.invalid/final").await;

        let error = result.unwrap_err();

        assert!(error.contains("Refused to follow a redirect"), "{error}");
        assert_eq!(paths, ["/start"]);
    }

    #[tokio::test]
    async fn follows_a_redirect_to_a_loopback_url() {
        let (result, paths) = download(HttpOptions::default(), "/final").await;

        assert_eq!(result.unwrap(), 200);
        assert_eq!(paths, ["/start", "/final"]);
    }

    #[tokio::test]
    async fn follows_a_redirect_to_an_insecure_url_when_allowed() {
        let (result, _) = download(
            HttpOptions {
                allow_insecure_urls: true,
                ..Default::default()
            },
            "http://example.invalid/final",
        )
        .await;

        // The redirect is followed, but the host doesn't exist (errors are
        // reported for the original URL)
        let error = result.unwrap_err();

        assert!(error.contains("(Connect)"), "{error}");
        assert!(!error.contains("Refused to follow a redirect"), "{error}");
    }
}

mod cache {
    use super::*;
    use starbase_sandbox::create_empty_sandbox;
    use starbase_utils::envx;

    // A response that the HTTP cache stores, and serves for an hour.
    fn cacheable_response(_path: &str) -> String {
        build_response("200 OK", "cache-control: max-age=3600\r\n", "contents")
    }

    fn create_client(cache_dir: &std::path::Path) -> warpgate::HttpClient {
        create_http_client_with_options(&HttpOptions {
            cache_dir: Some(cache_dir.to_path_buf()),
            ..Default::default()
        })
        .unwrap()
    }

    // The cache reads the entire response into memory before returning it,
    // and keeps a copy on disk, which for tool archives can be gigabytes
    #[tokio::test]
    async fn doesnt_cache_downloads() {
        let sandbox = create_empty_sandbox();
        let (addr, paths) = spawn_routing_server(cacheable_response);
        let client = create_client(sandbox.path());

        for _ in 0..2 {
            let response = client
                .create_downloader()
                .download(format!("http://{addr}/archive.tar.gz").parse().unwrap())
                .await
                .unwrap();

            assert_eq!(response.text().await.unwrap(), "contents");
        }

        assert_eq!(
            *paths.lock().unwrap(),
            ["/archive.tar.gz", "/archive.tar.gz"]
        );
    }

    // Other requests (like API calls) are small, and still cached
    #[tokio::test]
    async fn caches_other_requests() {
        // The cache is disabled in Docker
        if envx::is_docker() {
            return;
        }

        let sandbox = create_empty_sandbox();
        let (addr, paths) = spawn_routing_server(cacheable_response);
        let client = create_client(sandbox.path());

        for _ in 0..2 {
            let response = client
                .get(format!("http://{addr}/api/versions"))
                .send()
                .await
                .unwrap();

            assert_eq!(response.text().await.unwrap(), "contents");
        }

        assert_eq!(*paths.lock().unwrap(), ["/api/versions"]);
    }

    // The cache stores the headers of a request alongside its response, so a request
    // with headers (like credentials) is never cached, even when its response allows it
    #[tokio::test]
    async fn doesnt_cache_requests_with_headers() {
        if envx::is_docker() {
            return;
        }

        let sandbox = create_empty_sandbox();
        let (addr, paths) = spawn_routing_server(|_| {
            build_response(
                "200 OK",
                "cache-control: public, max-age=3600\r\n",
                "contents",
            )
        });
        let client = create_client(sandbox.path());

        for (name, value) in [
            ("authorization", "Bearer secret-token"),
            ("x-api-key", "secret-key"),
        ] {
            for _ in 0..2 {
                let response = client
                    .get(format!("http://{addr}/{name}"))
                    .header(name, value)
                    .send()
                    .await
                    .unwrap();

                assert_eq!(response.text().await.unwrap(), "contents");
            }
        }

        assert_eq!(
            *paths.lock().unwrap(),
            [
                "/authorization",
                "/authorization",
                "/x-api-key",
                "/x-api-key"
            ]
        );

        // Nothing written to the cache contains the values
        for entry in walkdir(sandbox.path()) {
            let contents = std::fs::read(&entry).unwrap();

            for secret in [b"secret-token".as_slice(), b"secret-key".as_slice()] {
                assert!(
                    !contents
                        .windows(secret.len())
                        .any(|window| window == secret),
                    "{entry:?} contains a secret"
                );
            }
        }
    }

    fn walkdir(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut files = vec![];

        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();

            if path.is_dir() {
                files.extend(walkdir(&path));
            } else {
                files.push(path);
            }
        }

        files
    }
}
