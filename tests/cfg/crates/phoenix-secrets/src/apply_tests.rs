// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-secrets\src\apply.rs
// original inline module name: tests

    use super::*;
    use crate::plan::{Plan, PlanTarget, SecretRef, TargetType};
    use tempfile::tempdir;

    fn auth_target(provider: &str, value: &str) -> PlanTarget {
        PlanTarget {
            target_type: TargetType::AuthStoreApiKey,
            path: format!("providers.{provider}"),
            path_segments: Some(vec!["providers".into(), provider.into()]),
            provider_id: Some(provider.into()),
            file: None,
            reference: SecretRef::inline(value),
        }
