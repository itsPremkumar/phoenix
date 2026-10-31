// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-models\src\credentials.rs
// original inline module name: tests

    use super::*;

    fn credential(id: &str, priority: u32) -> Credential {
        Credential {
            id: id.into(),
            secret: format!("secret-{id}"),
            priority,
        }
