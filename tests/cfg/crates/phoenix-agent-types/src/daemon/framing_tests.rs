// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\daemon\framing.rs
// original inline module name: tests

    use super::*;

    fn header(kind: &str) -> serde_json::Value {
        serde_json::json!({ "kind": kind })
    }

    #[test]
    fn round_trips_frames() {
        let frame = encode_private_frame(
            &header("command"),
            b"{\"x\":1}",
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .unwrap();
        let mut decoder = PrivateFrameDecoder::new(DEFAULT_PRIVATE_FRAME_LIMITS);
        let frames = decoder.push(&frame).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].header["kind"], "command");
        assert_eq!(frames[0].payload, b"{\"x\":1}");
    }

    #[tokio::test]
    async fn segments_write_the_same_stream_as_the_buffered_frame() {
        // `i % 251` is 0..=250: non-negative, fits u8 exactly.
        #[allow(clippy::cast_sign_loss)]
        let payload: Vec<u8> = (0..100_000).map(|i| (i % 251) as u8).collect();
        let mut buffered = Vec::new();
        write_frame(
            &mut buffered,
            &header("outbound"),
            &payload,
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .await
        .unwrap();
        let mut segmented = Vec::new();
        write_frame_segments(
            &mut segmented,
            &header("outbound"),
            &payload,
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .await
        .unwrap();
        assert_eq!(buffered, segmented);

        let mut decoder = PrivateFrameDecoder::new(DEFAULT_PRIVATE_FRAME_LIMITS);
        let frames = decoder.push(&segmented).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].header["kind"], "outbound");
        assert_eq!(frames[0].payload, payload);
    }

    #[tokio::test]
    async fn segments_reject_the_same_oversized_frames() {
        let payload = vec![0u8; DEFAULT_PRIVATE_FRAME_LIMITS.max_payload_bytes + 1];
        let mut sink = Vec::new();
        let error = write_frame_segments(
            &mut sink,
            &header("outbound"),
            &payload,
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .await;
        assert!(error.is_err());
        assert!(sink.is_empty());
    }

    #[test]
    fn splits_and_reassembles_chunks() {
        let frame = encode_private_frame(
            &header("outbound"),
            &[7u8; 100],
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .unwrap();
        let mut decoder = PrivateFrameDecoder::new(DEFAULT_PRIVATE_FRAME_LIMITS);
        assert!(decoder.push(&frame[..10]).unwrap().is_empty());
        assert!(decoder.push(&frame[10..60]).unwrap().is_empty());
        let frames = decoder.push(&frame[60..]).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].payload, vec![7u8; 100]);
    }

    #[tokio::test]
    async fn read_frame_round_trips_over_duplex() {
        let (mut client, server) = tokio::io::duplex(64);
        // Interleave write/read: the 64-byte duplex buffer cannot hold two
        // frames at once, so a write blocks until the peer reads it.
        write_frame(
            &mut client,
            &header("command"),
            b"{\"x\":1}",
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .await
        .unwrap();
        let mut frame_reader = PrivateFrameReader::new(server, DEFAULT_PRIVATE_FRAME_LIMITS);
        let first = frame_reader
            .read_frame()
            .await
            .unwrap()
            .expect("first frame");
        assert_eq!(first.header["kind"], "command");
        assert_eq!(first.payload, b"{\"x\":1}");
        write_frame(
            &mut client,
            &header("command"),
            b"{\"y\":2}",
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .await
        .unwrap();
        let second = frame_reader
            .read_frame()
            .await
            .unwrap()
            .expect("second frame");
        assert_eq!(second.payload, b"{\"y\":2}");
    }

    #[tokio::test]
    async fn frame_reader_yields_every_frame_in_one_chunk() {
        // Two frames coalesced into one chunk must both come out.
        let first = encode_private_frame(
            &header("command"),
            b"{\"a\":1}",
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .unwrap();
        let second = encode_private_frame(
            &header("outbound"),
            b"{\"b\":2}",
            DEFAULT_PRIVATE_FRAME_LIMITS,
        )
        .unwrap();
        let wire: Vec<u8> = [first, second].concat();
        let mut frame_reader =
            PrivateFrameReader::new(std::io::Cursor::new(wire), DEFAULT_PRIVATE_FRAME_LIMITS);
        let frame = frame_reader.read_frame().await.unwrap().unwrap();
        assert_eq!(frame.payload, b"{\"a\":1}");
        let frame = frame_reader.read_frame().await.unwrap().unwrap();
        assert_eq!(frame.payload, b"{\"b\":2}");
        assert!(frame_reader.read_frame().await.unwrap().is_none());
    }

    #[test]
    fn rejects_oversized_headers() {
        let limits = PrivateFrameLimits {
            max_header_bytes: 8,
            max_payload_bytes: 1024,
        };
        let header_value = serde_json::json!({"kind": "aaaaaaaaaaaaaaaaaaaa"});
        let err = encode_private_frame(&header_value, &[], limits).unwrap_err();
        assert!(err
            .to_string()
            .contains("Invalid private frame header length"));
    }
