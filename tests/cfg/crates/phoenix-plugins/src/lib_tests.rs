// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-plugins\src\lib.rs
// original inline module name: tests

    use super::*;
    use phoenix_core::{RiskLevel, ToolOutput, ToolSpec};
    use serde_json::json;
    use std::sync::Mutex;

    struct TestPlugin {
        manifest: PluginManifest,
        order: Arc<Mutex<Vec<String>>>,
        fail: bool,
    }

    #[async_trait]
    impl PhoenixPlugin for TestPlugin {
        fn manifest(&self) -> PluginManifest {
            self.manifest.clone()
        }
        async fn activate(&self, context: PluginContext) -> Result<(), String> {
            self.order
                .lock()
                .unwrap()
                .push(format!("+{}", self.manifest.id));
            if self.fail {
                return Err("requested test failure".into());
            }
            if self.manifest.id == "app" {
                let dependency = context
                    .service::<String>("test.value.core")
                    .map_err(|error| error.to_string())?;
                if dependency.as_str() != "core" {
                    return Err("dependency service did not match".into());
                }
            }
            context
                .register_service(
                    format!("test.value.{}", self.manifest.id),
                    Arc::new(self.manifest.id.clone()),
                )
                .map_err(|e| e.to_string())?;
            Ok(())
