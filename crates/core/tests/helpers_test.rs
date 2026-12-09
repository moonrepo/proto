use proto_core::fetch_from_github;
use proto_core::warpgate::{HttpOptions, create_http_client_with_options};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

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

// Accept connections until the test ends, record the raw head of every request,
// and reply with the status returned by the handler for that attempt. The thread
// is never joined, as it blocks waiting for a connection that never comes.
fn spawn_server(
    mut handler: impl FnMut(usize) -> &'static str + Send + 'static,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(vec![]));
    let requests_clone = Arc::clone(&requests);

    thread::spawn(move || {
        for (attempt, stream) in listener.incoming().enumerate() {
            let mut stream = stream.unwrap();
            let request = read_request_head(&mut stream);
            let status = handler(attempt);

            requests_clone.lock().unwrap().push(request);
            stream
                .write_all(
                    format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
                        .as_bytes(),
                )
                .unwrap();
        }
    });

    (addr, requests)
}

mod fetch_from_github {
    use super::*;

    #[tokio::test]
    async fn applies_the_options_of_the_provided_client() {
        let (addr, requests) = spawn_server(|_| "200 OK");

        let client = create_http_client_with_options(&HttpOptions {
            user_agent: Some("proto-test-agent".into()),
            ..Default::default()
        })
        .unwrap();

        let response = fetch_from_github(&client, &format!("http://{addr}/version"))
            .await
            .unwrap();

        assert_eq!(response.status().as_u16(), 200);

        let requests = requests.lock().unwrap();

        assert_eq!(requests.len(), 1);
        assert!(requests[0].contains("user-agent: proto-test-agent\r\n"));
    }

    #[tokio::test]
    async fn retries_non_standard_status() {
        let (addr, requests) = spawn_server(|attempt| {
            if attempt == 0 {
                "618 Unknown"
            } else {
                "200 OK"
            }
        });

        let client = create_http_client_with_options(&HttpOptions::default()).unwrap();

        let response = fetch_from_github(&client, &format!("http://{addr}/version"))
            .await
            .unwrap();

        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(requests.lock().unwrap().len(), 2);
    }
}

mod parse_offline_timeout {
    use proto_core::parse_offline_timeout;

    #[test]
    fn uses_the_value() {
        assert_eq!(parse_offline_timeout(Some("1500")), 1500);
        assert_eq!(parse_offline_timeout(Some(" 200 ")), 200);
    }

    #[test]
    fn falls_back_to_the_default() {
        for value in [
            None,
            Some(""),
            Some("abc"),
            Some("1.5"),
            Some("-1"),
            Some("1s"),
        ] {
            assert_eq!(parse_offline_timeout(value), 750, "for {value:?}");
        }
    }
}
