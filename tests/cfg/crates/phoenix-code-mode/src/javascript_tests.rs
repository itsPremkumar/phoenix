// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-code-mode\src\javascript.rs
// original inline module name: tests

    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn slots(count: usize) -> Arc<tokio::sync::Semaphore> {
        Arc::new(tokio::sync::Semaphore::new(count))
    }

    fn echo() -> ToolCallback {
        Arc::new(|name, args| {
            Box::pin(async move {
                match name.as_str() {
                    "echo" => Ok(args),
                    "fail" => Err("permission denied".into()),
                    _ => Err("Unknown tool; use list_functions and get_function_details".into()),
                }
            })
