// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-api\src\ownership.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn thread_paths_resolve_to_the_thread_family() {
        let target = ownership_target("/api/threads/thr_1").unwrap();
        assert_eq!(target.resource, OwnedResource::Threads);
        assert_eq!(target.id, "thr_1");
    }

    #[test]
    fn a_thread_sub_resource_carries_the_thread_ownership() {
        // A session's mode and its name are the session's own: a stranger may not widen
        // the permissions of somebody else's session.
        for path in [
            "/api/threads/thr_1/mode",
            "/api/threads/thr_1/name",
            "/api/threads/thr_1/fork",
        ] {
            let target = ownership_target(path).unwrap();
            assert_eq!(target.resource, OwnedResource::Threads, "{path}");
            assert_eq!(target.id, "thr_1", "{path}");
        }
