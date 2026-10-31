// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-sandbox\src\proxy\server.rs
// original inline module name: tests

    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener as StdListener;

    fn request(addr: SocketAddr, raw: &str) -> String {
        let mut stream = std::net::TcpStream::connect(addr).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[tokio::test]
    async fn connect_denials_carry_the_codex_shape() {
        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["example.com".into()],
            denied_hosts: vec![],
            allow_local_binding: false,
        })
        .await
        .unwrap();
        let addr = handle.addr;

        let response = tokio::task::spawn_blocking(move || {
            request(
                addr,
                "CONNECT blocked.example:443 HTTP/1.1\r\nHost: blocked.example:443\r\n\r\n",
            )
        })
        .await
        .unwrap();
        assert!(response.starts_with("HTTP/1.1 403 FORBIDDEN"), "{response}");
        assert!(response.contains("x-proxy-error: blocked-by-allowlist"));
        assert!(response.contains("Domain not in allowlist."));

        let response = tokio::task::spawn_blocking(move || {
            request(
                addr,
                "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n",
            )
        })
        .await
        .unwrap();
        // The allowlisted host passes the policy check and then fails upstream (no listener);
        // either a 502 or a tunnel attempt is acceptable, as long as it is not a policy denial.
        assert!(!response.contains("403 FORBIDDEN"), "{response}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn socks5_denials_use_the_socks_reply_code() {
        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["example.com".into()],
            denied_hosts: vec![],
            allow_local_binding: false,
        })
        .await
        .unwrap();
        let addr = handle.addr;

        let reply = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            // Greeting: version 5, one method (no authentication).
            stream.write_all(&[0x05, 0x01, 0x00]).unwrap();
            let mut greeting = [0u8; 2];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, [0x05, 0x00], "the proxy must accept the greeting");

            // Request: CONNECT a host that is not allowlisted.
            let host = b"blocked.example";
            let mut request = vec![0x05, 0x01, 0x00, SOCKS5_DOMAIN, host.len() as u8];
            request.extend_from_slice(host);
            request.extend_from_slice(&443u16.to_be_bytes());
            stream.write_all(&request).unwrap();
            let mut reply = [0u8; 10];
            stream.read_exact(&mut reply).unwrap();
            reply
        })
        .await
        .unwrap();
        assert_eq!(reply[0], 0x05);
        assert_ne!(
            reply[1], SOCKS5_GRANTED,
            "a host outside the allowlist must not be granted"
        );
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn loopback_is_blocked_without_local_binding() {
        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["**".into()],
            denied_hosts: vec![],
            allow_local_binding: false,
        })
        .await
        .unwrap();
        let addr = handle.addr;
        let response = tokio::task::spawn_blocking(move || {
            request(addr, "CONNECT 127.0.0.1:9 HTTP/1.1\r\n\r\n")
        })
        .await
        .unwrap();
        assert!(response.starts_with("HTTP/1.1 403 FORBIDDEN"), "{response}");
        assert!(
            response.contains("x-proxy-error: blocked-by-policy"),
            "{response}"
        );
        assert!(response.contains("local/private"), "{response}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn disabled_proxy_answers_503() {
        let handle = start_proxy(ProxyConfig::disabled()).await.unwrap();
        let addr = handle.addr;
        let response = tokio::task::spawn_blocking(move || {
            request(addr, "CONNECT example.com:443 HTTP/1.1\r\n\r\n")
        })
        .await
        .unwrap();
        assert!(
            response.starts_with("HTTP/1.1 503 SERVICE UNAVAILABLE"),
            "{response}"
        );
        assert!(response.contains("network proxy is disabled"));
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn tunnels_flow_when_allowed() {
        // A tiny upstream that greets and closes.
        let upstream = StdListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = upstream.accept() {
                let _ = socket.write_all(b"hello-from-upstream");
            }
        });

        let handle = start_proxy(ProxyConfig {
            enabled: true,
            allowed_hosts: vec!["127.0.0.1".into()],
            denied_hosts: vec![],
            allow_local_binding: true,
        })
        .await
        .unwrap();
        let addr = handle.addr;
        let payload = tokio::task::spawn_blocking(move || {
            let mut stream = std::net::TcpStream::connect(addr).unwrap();
            stream
                .write_all(format!("CONNECT {upstream_addr} HTTP/1.1\r\n\r\n").as_bytes())
                .unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 256];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buffer.extend_from_slice(&chunk[..n]);
                        if buffer
                            .windows(b"hello-from-upstream".len())
                            .any(|w| w == b"hello-from-upstream")
                        {
                            break;
                        }
                    }
