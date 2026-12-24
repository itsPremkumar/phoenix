use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::PathBuf,
    sync::Arc,
};

use async_trait::async_trait;
use phoenix_plugin_sdk::{PhoenixPlugin, PluginContext, PluginFactory, PluginManifest};
use phoenix_plugins::{PluginActivation, PluginComposition, PluginHost, PluginSet};
use serde_json::Value;

struct GreetingFactory {
    id: &'static str,
    greeting: &'static str,
}
struct GreetingPlugin {
    manifest: PluginManifest,
    greeting: String,
}

#[async_trait]
impl PluginFactory for GreetingFactory {
    fn manifest(&self) -> PluginManifest {
        let mut manifest = PluginManifest::new(self.id, "1.0.0");
        manifest
            .requested_permissions
            .insert("services.register".into());
        manifest.capabilities.push("service.demo.greeting".into());
        manifest
    }

    fn validate_settings(&self, settings: &Value) -> Result<(), String> {
        let object = settings.as_object().ok_or("settings must be an object")?;
        if object.keys().any(|key| key != "greeting") {
            return Err("unknown greeting setting".into());
        }
        if let Some(greeting) = object.get("greeting") {
            let text = greeting.as_str().ok_or("greeting must be a string")?;
            if text.trim().is_empty() || text.len() > 256 || text.chars().any(char::is_control) {
                return Err("greeting must be nonempty, printable, and at most 256 bytes".into());
            }
        }
        Ok(())
    }

    async fn create(&self, context: &PluginContext) -> Result<Arc<dyn PhoenixPlugin>, String> {
        Ok(Arc::new(GreetingPlugin {
            manifest: self.manifest(),
            greeting: context
                .settings()
                .get("greeting")
                .and_then(Value::as_str)
                .unwrap_or(self.greeting)
                .into(),
        }))
    }
}

#[async_trait]
impl PhoenixPlugin for GreetingPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }
    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service("demo.greeting", Arc::new(self.greeting.clone()))
            .map_err(|error| error.to_string())
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut inspect = false;
    let mut path = None;
    for argument in std::env::args().skip(1) {
        if argument == "--inspect" {
            inspect = true;
        } else if argument.starts_with('-') {
            return Err(format!("unknown option `{argument}`").into());
        } else if path.is_none() {
            path = Some(PathBuf::from(argument));
        } else {
            return Err("supply only one composition file".into());
        }
    }
    let text = match path {
        Some(path) => {
            if std::fs::metadata(&path)?.len() > 1024 * 1024 {
                return Err("composition file exceeds 1 MiB".into());
            }
            let text = std::fs::read_to_string(path)?;
            if text.len() > 1024 * 1024 {
                return Err("composition file exceeds 1 MiB".into());
            }
            text
        }
        None => include_str!("../../../examples/plugins/composition/profile.toml").into(),
    };
    let composition: PluginComposition = toml::from_str(&text)?;
    let mut set = PluginSet::new();
    let mut defaults = BTreeMap::new();
    for (id, greeting) in [
        ("demo.greeting.english", "Hello"),
        ("demo.greeting.spanish", "Hola"),
    ] {
        set.register_factory(Arc::new(GreetingFactory { id, greeting }))?;
        defaults.insert(
            id.into(),
            PluginActivation {
                enabled: false,
                grants: BTreeSet::from(["services.register".into()]),
                ..Default::default()
            },
        );
    }
    if inspect {
        let plan = set.compile_composition(&defaults, &BTreeMap::new(), &composition)?;
        writeln!(
            std::io::stdout(),
            "{}",
            serde_json::to_string_pretty(&plan.inspection())?
        )?;
        return Ok(());
    }
    let mut host = PluginHost::new();
    set.mount_composition(&mut host, &defaults, &BTreeMap::new(), &composition)
        .await?;
    writeln!(
        std::io::stdout(),
        "{}",
        host.service::<String>("demo.greeting")?
    )?;
    host.shutdown().await?;
    Ok(())
}
