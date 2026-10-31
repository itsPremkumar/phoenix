// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\browser.rs
// original inline module name: tests

    use super::*;
    use std::net::TcpListener;
    use std::thread;

    fn read_client_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
        let mut header = [0u8; 2];
        stream.read_exact(&mut header).unwrap();
        assert_eq!(header[0] & 0x80, 0x80, "the client must set FIN");
        assert_eq!(header[1] & 0x80, 0x80, "a client frame must be masked");
        let opcode = header[0] & 0x0F;
        let mut length = u64::from(header[1] & 0x7F);
        if length == 126 {
            let mut extended = [0u8; 2];
            stream.read_exact(&mut extended).unwrap();
            length = u64::from(u16::from_be_bytes(extended));
        } else if length == 127 {
            let mut extended = [0u8; 8];
            stream.read_exact(&mut extended).unwrap();
            length = u64::from_be_bytes(extended);
        }
        let mut mask = [0u8; 4];
        stream.read_exact(&mut mask).unwrap();
        let mut payload = vec![0u8; length as usize];
        stream.read_exact(&mut payload).unwrap();
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
        (opcode, payload)
    }

    fn write_server_frame(stream: &mut TcpStream, payload: &[u8]) {
        let mut frame = vec![0x81];
        if payload.len() < 126 {
            frame.push(payload.len() as u8);
        } else {
            frame.push(126);
            frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
        }
        frame.extend_from_slice(payload);
        stream.write_all(&frame).unwrap();
        stream.flush().unwrap();
    }

    #[test]
    fn the_websocket_client_speaks_cdp() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.starts_with("GET /devtools/page/test HTTP/1.1"));
            let key = request
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("sec-websocket-key")
                        .then(|| value.trim().to_string())
                })
                .unwrap();
            let accept = base64::engine::general_purpose::STANDARD
                .encode(Sha1::digest(format!("{key}{WS_GUID}")));
            write!(
                stream,
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            )
            .unwrap();
            stream.flush().unwrap();
            for response in ["hello", "2"] {
                let (opcode, payload) = read_client_frame(&mut stream);
                assert_eq!(opcode, 0x1);
                let request: Value = serde_json::from_slice(&payload).unwrap();
                assert_eq!(request["method"], "Runtime.evaluate");
                let id = request["id"].as_u64().unwrap();
                let value = if response == "2" {
                    json!(2)
                } else {
                    json!(response)
                };
                write_server_frame(
                    &mut stream,
                    &serde_json::to_vec(&json!({
                        "id": id,
                        "result": {"result": {"type": "string", "value": value}}
