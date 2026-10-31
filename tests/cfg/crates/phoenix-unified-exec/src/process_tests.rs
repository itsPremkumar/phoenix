// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-unified-exec\src\process.rs
// original inline module name: tests

    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for_exit(child: &mut std::process::Child) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Ok(None) => return false,
                Err(_) => return true,
            }
