// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-research\src\lib.rs
// original inline module name: tests

    use super::*;
    use std::sync::Mutex;

    struct StubSearcher {
        calls: Mutex<Vec<String>>,
    }

    impl StubSearcher {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
            }
        }
