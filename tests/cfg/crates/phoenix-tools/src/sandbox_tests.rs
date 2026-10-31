// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-tools\src\sandbox.rs
// original inline module name: tests

    use super::*;

    #[tokio::test]
    async fn unavailable_backend_fails_closed() {
        let backend = UnavailableSandboxBackend;
        assert_eq!(backend.capability(), SandboxCapability::Unavailable);
        let error = backend
            .execute(SandboxRequest {
                program: "echo".into(),
                args: vec![],
                working_directory: PathBuf::new(),
                readable_roots: vec![],
                writable_roots: vec![],
                deny_network: true,
                timeout_ms: 100,
                max_output_bytes: 1024,
            })
            .await
            .unwrap_err();
        assert!(error.contains("no OS-enforced"));
    }
