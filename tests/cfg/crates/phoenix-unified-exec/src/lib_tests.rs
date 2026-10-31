// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-unified-exec\src\lib.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn head_tail_buffer_keeps_the_head_and_the_newest_tail() {
        let mut buffer = HeadTailBuffer::<16>::default();
        buffer.push_chunk(b"0123456789");
        assert_eq!(buffer.retained_bytes(), 10);
        buffer.push_chunk(b"abcdefghij");
        // 8 bytes of head, 8 bytes of tail; the middle 4 bytes were dropped.
        assert_eq!(buffer.head, b"01234567");
        assert_eq!(buffer.to_bytes(), b"01234567cdefghij");
        assert_eq!(buffer.omitted_bytes(), 4);
        assert_eq!(buffer.total_bytes(), 20);
        let rendered = String::from_utf8(buffer.to_bytes_with_omission_marker()).unwrap();
        assert_eq!(rendered, "01234567\n... 4 bytes omitted ...\ncdefghij");
    }

    #[test]
    fn head_tail_buffer_merges_polls_without_losing_the_omission_count() {
        let mut first = HeadTailBuffer::<16>::default();
        first.push_chunk(b"abcdefghijklmnopq");
        let mut second = HeadTailBuffer::<16>::default();
        second.push_chunk(b"QRSTUVWXYZ012345");
        first.push_buffer(second);
        assert_eq!(first.omitted_bytes(), 17);
        assert_eq!(first.total_bytes(), 33);
        assert_eq!(first.to_bytes(), b"abcdefghYZ012345");
    }

    #[test]
    fn yield_clamps_match_codex_bounds() {
        assert_eq!(clamp_initial_exec_yield_for(0, false), MIN_YIELD_TIME_MS);
        assert_eq!(clamp_initial_exec_yield_for(5_000, false), 5_000);
        assert_eq!(
            clamp_initial_exec_yield_for(60_000, false),
            MAX_YIELD_TIME_MS
        );
        assert_eq!(clamp_initial_exec_yield_for(0, true), 10_000);
        assert_eq!(clamp_initial_exec_yield_for(15_000, true), 15_000);
        assert_eq!(
            clamp_initial_exec_yield_for(60_000, true),
            MAX_YIELD_TIME_MS
        );

        assert_eq!(clamp_write_yield(0, false, 300_000), MIN_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(60_000, false, 300_000), MAX_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(0, true, 300_000), MIN_EMPTY_YIELD_TIME_MS);
        assert_eq!(clamp_write_yield(30_000, true, 300_000), 30_000);
        assert_eq!(clamp_write_yield(999_999, true, 300_000), 300_000);
        assert_eq!(
            clamp_write_yield(999_999, true, 1_000),
            MIN_EMPTY_YIELD_TIME_MS
        );
    }

    #[test]
    fn pruning_prefers_exited_sessions_and_protects_the_newest_eight() {
        let base = Instant::now();
        let mut meta: Vec<(u32, Instant, bool)> = (0..10)
            .map(|id| (id, base + Duration::from_millis(id as u64), false))
            .collect();
        // The newest eight (ids 2..=9) are protected.
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[0].2 = true;
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[1].2 = true;
        // The oldest exited session wins even when a younger live one exists.
        assert_eq!(select_process_to_prune(&meta), Some(0));
        meta[0].1 = base + Duration::from_millis(100);
        assert_eq!(select_process_to_prune(&meta), Some(1));
        assert_eq!(select_process_to_prune(&[]), None);
    }

    fn echo_request(output: &str, tty: bool) -> SpawnRequest {
        if cfg!(windows) {
            SpawnRequest {
                program: "cmd".into(),
                args: vec!["/C".into(), "echo".into(), output.into()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty,
            }
        } else {
            SpawnRequest {
                program: "echo".into(),
                args: vec![output.into()],
                cwd: std::env::temp_dir(),
                env: Vec::new(),
                tty,
            }
        }
