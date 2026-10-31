// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-extensions\src\manifest.rs
// original inline module name: tests

    use super::*;
    use crate::channel::ChannelSurface;

    fn manifest() -> ExtensionManifest {
        let mut manifest =
            ExtensionManifest::new(ExtensionId::new("telegram"), Runtime::FirstParty);
        manifest.tools.push(ToolDeclaration {
            name: "telegram.send".to_string(),
            description: "Send a message".to_string(),
            risk: "external".to_string(),
        });
        manifest.credentials.push(CredentialSpec {
            name: CredentialName::new("telegram_bot_token"),
            vendor: VendorId::new("telegram"),
            audience: Audience {
                scheme: "https".to_string(),
                host: "api.telegram.org".to_string(),
            },
            injection: Injection::PathPlaceholder {
                parameter: "token".to_string(),
            },
            scopes: Vec::new(),
            path_patterns: vec!["/bot{token}/*".to_string()],
        });
        manifest
