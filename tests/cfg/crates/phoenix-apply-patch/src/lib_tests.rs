// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-apply-patch\src\lib.rs
// original inline module name: tests

    use super::*;
    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemoryFs {
        files: Mutex<HashMap<String, String>>,
        unreadable: HashSet<String>,
        failing_writes: HashSet<String>,
        failing_removes: HashSet<String>,
    }

    impl MemoryFs {
        fn with_files(entries: &[(&str, &str)]) -> Self {
            let fs = Self::default();
            {
                let mut files = fs.files.lock().unwrap();
                for (path, contents) in entries {
                    files.insert((*path).to_string(), (*contents).to_string());
                }
            }
            fs
