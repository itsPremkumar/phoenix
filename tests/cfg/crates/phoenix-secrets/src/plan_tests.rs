// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-secrets\src\plan.rs
// original inline module name: tests

    use super::*;

    fn target(path: &str, kind: TargetType, reference: SecretRef) -> PlanTarget {
        PlanTarget {
            target_type: kind,
            path: path.to_string(),
            path_segments: None,
            provider_id: match kind {
                TargetType::AuthStoreApiKey => {
                    Some(path.split('.').nth(1).unwrap_or_default().to_string())
                }
                TargetType::DotenvValue => None,
            },
            file: None,
            reference,
