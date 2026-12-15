//! Test-only helpers shared by the CLI's HTTP client test modules.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread::JoinHandle;
use std::time::Duration;

/// A minimal HTTP/1.1 host for tests.
///
/// It answers the scripted `(status, body)` responses in order and returns the
/// raw requests it received. The first return value is the `host:port`
/// authority (clients that need a URL prepend `http://`). One connection is
/// served per scripted response and closed afterwards, so the client's
/// `Connection: close` handling is exercised too.
pub fn spawn_fake_http(responses: Vec<(u16, &'static str)>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a fake HTTP listener");
    let authority = listener
        .local_addr()
        .expect("the fake listener address")
        .to_string();
    let worker = std::thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().expect("accept one request");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("set a read timeout");
            let mut raw = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                match stream.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(read) => {
                        raw.extend_from_slice(&buffer[..read]);
                        let text = String::from_utf8_lossy(&raw);
                        if let Some(header_end) = text.find("\r\n\r\n") {
                            let content_length = text[..header_end]
                                .lines()
                                .find_map(|line| {
                                    let lowered = line.to_ascii_lowercase();
                                    lowered
                                        .strip_prefix("content-length:")
                                        .and_then(|value| value.trim().parse::<usize>().ok())
                                })
                                .unwrap_or(0);
                            if raw.len() >= header_end + 4 + content_length {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            requests.push(String::from_utf8_lossy(&raw).to_string());
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream
                .write_all(response.as_bytes())
                .expect("write the fake response");
        }
        requests
    });
    (authority, worker)
}
