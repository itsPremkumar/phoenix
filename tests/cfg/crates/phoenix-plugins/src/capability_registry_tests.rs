// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\capability_registry.rs
// original inline module name: tests

    use super::*;
    use std::sync::Mutex;

    struct Named {
        name: String,
        available: bool,
        reason: String,
        used: Mutex<usize>,
    }

    impl std::fmt::Debug for Named {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Named").field("name", &self.name).finish()
        }
    }

    impl Provider for Named {
        fn name(&self) -> &str {
            &self.name
        }

        fn availability(&self) -> Result<(), String> {
            if self.available {
                Ok(())
            } else {
                Err(self.reason.clone())
            }
        }
