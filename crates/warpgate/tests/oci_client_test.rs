use oci_client::Reference;
use oci_client::secrets::RegistryAuth;
use std::io::{ErrorKind, Read};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};
use warpgate::{HttpOptions, WarpgateHttpClientError, create_oci_client_with_options};

// Accept a single connection as a proxy, capture the raw request head (the
// `CONNECT` request for a secure request), and close it without a reply.
// Returns an empty string if the proxy isn't used within 10 seconds.
fn spawn_proxy() -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    listener.set_nonblocking(true).unwrap();

    let handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);

        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() > deadline {
                        return String::new();
                    }

                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("{error}"),
            }
        };

        stream.set_nonblocking(false).unwrap();

        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];

        loop {
            let bytes = stream.read(&mut buffer).unwrap();
            request.extend_from_slice(&buffer[..bytes]);

            if bytes == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }

        String::from_utf8_lossy(&request).to_lowercase()
    });

    (url, handle)
}

// Pull an image from a host that doesn't resolve, so the
// request only succeeds in reaching the proxy.
async fn pull_through_proxy(options: HttpOptions) -> String {
    let (url, proxy) = spawn_proxy();
    let client = create_oci_client_with_options(&HttpOptions {
        secure_proxies: vec![url],
        ..options
    })
    .unwrap();

    let reference = Reference::try_from("oci.example.test/ns/plugin:1.0").unwrap();
    let auth = RegistryAuth::Anonymous;

    let result = client
        .get_client(&auth)
        .pull(&reference, &auth, vec!["application/wasm"])
        .await;

    assert!(result.is_err());

    proxy.join().unwrap()
}

mod oci {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_through_a_proxy() {
        let request = pull_through_proxy(HttpOptions::default()).await;

        assert!(
            request.starts_with("connect oci.example.test:443 "),
            "{request}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sends_the_default_user_agent() {
        let request = pull_through_proxy(HttpOptions::default()).await;

        assert!(
            request.contains(&format!(
                "user-agent: warpgate@{}",
                env!("CARGO_PKG_VERSION")
            )),
            "{request}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sends_a_custom_user_agent() {
        let request = pull_through_proxy(HttpOptions {
            user_agent: Some("custom-agent/1.0".into()),
            ..HttpOptions::default()
        })
        .await;

        assert!(
            request.contains("user-agent: custom-agent/1.0"),
            "{request}"
        );
    }

    #[test]
    fn errors_for_an_invalid_proxy() {
        let result = create_oci_client_with_options(&HttpOptions {
            secure_proxies: vec!["https://[invalid".into()],
            ..HttpOptions::default()
        });

        assert!(matches!(
            result,
            Err(WarpgateHttpClientError::InvalidProxy { .. })
        ));
    }

    #[test]
    fn errors_for_an_invalid_user_agent() {
        let result = create_oci_client_with_options(&HttpOptions {
            user_agent: Some("bad\nagent".into()),
            ..HttpOptions::default()
        });

        assert!(matches!(
            result,
            Err(WarpgateHttpClientError::InvalidUserAgent { .. })
        ));
    }
}
