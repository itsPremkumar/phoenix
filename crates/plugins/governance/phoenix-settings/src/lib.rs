use std::collections::BTreeMap;
use std::sync::Mutex;

use phoenix_plugin_sdk::{PhoenixPlugin, PluginCategory, PluginContext, PluginManifest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use thiserror::Error;

pub const SETTINGS_SERVICE: &str = "settings.forms";
pub const DEFAULT_MAX_LEN: usize = 512;

fn default_max_len() -> usize {
    DEFAULT_MAX_LEN
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FieldKind {
    String {
        #[serde(default = "default_max_len")]
        max_len: usize,
    },
    Integer {
        min: i64,
        max: i64,
    },
    Boolean,
    Enum {
        values: Vec<String>,
    },
    Secret,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsField {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub default: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsSchema {
    pub namespace: String,
    pub fields: Vec<SettingsField>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsForm {
    pub namespace: String,
    pub values: Value,
    pub overrides: Value,
    pub revision: u64,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SettingsError {
    #[error("settings namespace {0} is already registered")]
    DuplicateNamespace(String),
    #[error("settings namespace {0} is not registered")]
    UnknownNamespace(String),
    #[error("settings key {0} is not declared")]
    UnknownKey(String),
    #[error("settings key {key} is invalid: {reason}")]
    InvalidValue {
        key: String,
        reason: String,
    },
    #[error("settings revision is stale: editor {expected}, current {actual}")]
    StaleRevision {
        expected: u64,
        actual: u64,
    },
}

#[derive(Debug)]
struct Entry {
    schema: SettingsSchema,
    base: Map<String, Value>,
    user: Map<String, Value>,
    revision: u64,
}

#[derive(Debug, Default)]
pub struct SettingsService {
    entries: Mutex<BTreeMap<String, Entry>>,
}

impl SettingsService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, schema: SettingsSchema) -> Result<(), SettingsError> {
        validate_schema(&schema).map_err(|reason| SettingsError::InvalidValue {
            key: schema.namespace.clone(),
            reason,
        })?;
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if entries.contains_key(&schema.namespace) {
            return Err(SettingsError::DuplicateNamespace(schema.namespace));
        }
        entries.insert(
            schema.namespace.clone(),
            Entry {
                schema,
                base: Map::new(),
                user: Map::new(),
                revision: 0,
            },
        );
        Ok(())
    }

    pub fn set_base(
        &self,
        namespace: &str,
        values: &Map<String, Value>,
    ) -> Result<(), SettingsError> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(namespace)
            .ok_or_else(|| SettingsError::UnknownNamespace(namespace.to_string()))?;
        validate_map(&entry.schema, values)?;
        entry.base = values.clone();
        entry.revision += 1;
        Ok(())
    }

    pub fn form(&self, namespace: &str) -> Result<SettingsForm, SettingsError> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get(namespace)
            .ok_or_else(|| SettingsError::UnknownNamespace(namespace.to_string()))?;
        Ok(render(entry))
    }

    pub fn update(
        &self,
        namespace: &str,
        patch: &Map<String, Value>,
        expected_revision: u64,
    ) -> Result<SettingsForm, SettingsError> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(namespace)
            .ok_or_else(|| SettingsError::UnknownNamespace(namespace.to_string()))?;
        check_revision(entry, expected_revision)?;
        validate_map(&entry.schema, patch)?;
        for (key, value) in patch {
            entry.user.insert(key.clone(), value.clone());
        }
        entry.revision += 1;
        Ok(render(entry))
    }

    pub fn replace(
        &self,
        namespace: &str,
        values: &Map<String, Value>,
        expected_revision: u64,
    ) -> Result<SettingsForm, SettingsError> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let entry = entries
            .get_mut(namespace)
            .ok_or_else(|| SettingsError::UnknownNamespace(namespace.to_string()))?;
        check_revision(entry, expected_revision)?;
        validate_map(&entry.schema, values)?;
        entry.user = values.clone();
        entry.revision += 1;
        Ok(render(entry))
    }

    pub fn mutate(
        &self,
        namespace: &str,
        key: &str,
        value: Value,
        expected_revision: u64,
    ) -> Result<SettingsForm, SettingsError> {
        let mut patch = Map::new();
        patch.insert(key.to_string(), value);
        self.update(namespace, &patch, expected_revision)
    }

    pub fn revision(&self, namespace: &str) -> Result<u64, SettingsError> {
        let entries = self
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        entries
            .get(namespace)
            .map(|entry| entry.revision)
            .ok_or_else(|| SettingsError::UnknownNamespace(namespace.to_string()))
    }
}

fn check_revision(entry: &Entry, expected: u64) -> Result<(), SettingsError> {
    if entry.revision != expected {
        return Err(SettingsError::StaleRevision {
            expected,
            actual: entry.revision,
        });
    }
    Ok(())
}

fn validate_schema(schema: &SettingsSchema) -> Result<(), String> {
    if schema.namespace.trim().is_empty() {
        return Err("namespace is empty".into());
    }
    let mut seen = std::collections::BTreeSet::new();
    for field in &schema.fields {
        if field.key.trim().is_empty() {
            return Err("a field key is empty".into());
        }
        if !seen.insert(field.key.clone()) {
            return Err(format!("duplicate field key {}", field.key));
        }
        if !matches!(field.kind, FieldKind::Secret) {
            validate_value(&field.key, &field.kind, &field.default)?;
        }
    }
    Ok(())
}

fn validate_map(schema: &SettingsSchema, values: &Map<String, Value>) -> Result<(), SettingsError> {
    for (key, value) in values {
        let field = schema
            .fields
            .iter()
            .find(|field| &field.key == key)
            .ok_or_else(|| SettingsError::UnknownKey(key.clone()))?;
        validate_value(key, &field.kind, value).map_err(|reason| SettingsError::InvalidValue {
            key: key.clone(),
            reason,
        })?;
    }
    Ok(())
}

fn validate_value(key: &str, kind: &FieldKind, value: &Value) -> Result<(), String> {
    match kind {
        FieldKind::String { max_len } => {
            let Some(text) = value.as_str() else {
                return Err(format!("{key} must be a string"));
            };
            if text.chars().count() > *max_len {
                return Err(format!("{key} exceeds {max_len} characters"));
            }
            Ok(())
        }
        FieldKind::Integer { min, max } => {
            let Some(number) = value.as_i64() else {
                return Err(format!("{key} must be an integer"));
            };
            if number < *min || number > *max {
                return Err(format!("{key} must be between {min} and {max}"));
            }
            Ok(())
        }
        FieldKind::Boolean => {
            if value.as_bool().is_none() {
                return Err(format!("{key} must be a boolean"));
            }
            Ok(())
        }
        FieldKind::Enum { values } => {
            let Some(text) = value.as_str() else {
                return Err(format!("{key} must be a string"));
            };
            if !values.iter().any(|allowed| allowed == text) {
                return Err(format!("{key} must be one of {}", values.join(", ")));
            }
            Ok(())
        }
        FieldKind::Secret => {
            let Some(text) = value.as_str() else {
                return Err(format!("{key} must be a string"));
            };
            if text.is_empty() {
                return Err(format!("{key} must not be empty"));
            }
            Ok(())
        }
    }
}

fn render(entry: &Entry) -> SettingsForm {
    let mut values = Map::new();
    let mut overrides = Map::new();
    for field in &entry.schema.fields {
        let resolved = entry
            .user
            .get(&field.key)
            .or_else(|| entry.base.get(&field.key))
            .cloned()
            .unwrap_or_else(|| field.default.clone());
        if matches!(field.kind, FieldKind::Secret) {
            let set = entry.user.contains_key(&field.key) || entry.base.contains_key(&field.key);
            values.insert(field.key.clone(), json!({"$secret": true, "$set": set}));
        } else {
            values.insert(field.key.clone(), resolved);
        }
        if let Some(value) = entry.user.get(&field.key) {
            let masked = if matches!(field.kind, FieldKind::Secret) {
                json!({"$secret": true, "$set": true})
            } else {
                value.clone()
            };
            overrides.insert(field.key.clone(), masked);
        }
    }
    SettingsForm {
        namespace: entry.schema.namespace.clone(),
        values: Value::Object(values),
        overrides: Value::Object(overrides),
        revision: entry.revision,
    }
}

pub struct SettingsPlugin {
    manifest: PluginManifest,
    service: std::sync::Arc<SettingsService>,
}

impl SettingsPlugin {
    pub const ID: &'static str = "phoenix.settings";

    pub fn new() -> Self {
        let mut manifest = PluginManifest::new(Self::ID, "0.1.0");
        manifest.category = Some(PluginCategory::new("governance", "settings"));
        manifest.capabilities.extend([
            "settings.forms".to_string(),
            "settings.revision_guard".to_string(),
        ]);
        manifest
            .requested_permissions
            .insert("services.register".into());
        Self {
            manifest,
            service: std::sync::Arc::new(SettingsService::new()),
        }
    }

    pub fn service(&self) -> std::sync::Arc<SettingsService> {
        self.service.clone()
    }
}

impl Default for SettingsPlugin {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl PhoenixPlugin for SettingsPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    async fn activate(&self, context: PluginContext) -> Result<(), String> {
        context
            .register_service(SETTINGS_SERVICE, self.service.clone())
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema() -> SettingsSchema {
        SettingsSchema {
            namespace: "phoenix.demo".into(),
            fields: vec![
                SettingsField {
                    key: "model".into(),
                    label: "Model".into(),
                    kind: FieldKind::String { max_len: 32 },
                    default: json!("default-model"),
                },
                SettingsField {
                    key: "retries".into(),
                    label: "Retries".into(),
                    kind: FieldKind::Integer { min: 0, max: 5 },
                    default: json!(2),
                },
                SettingsField {
                    key: "api_key".into(),
                    label: "API key".into(),
                    kind: FieldKind::Secret,
                    default: Value::Null,
                },
            ],
        }
    }

    fn service() -> SettingsService {
        let service = SettingsService::new();
        service.register(schema()).unwrap();
        service
    }

    #[test]
    fn layers_resolve_default_then_base_then_user() {
        let service = service();
        assert_eq!(
            service.form("phoenix.demo").unwrap().values["model"],
            "default-model"
        );
        let mut base = Map::new();
        base.insert("model".into(), json!("base-model"));
        service.set_base("phoenix.demo", &base).unwrap();
        assert_eq!(
            service.form("phoenix.demo").unwrap().values["model"],
            "base-model"
        );
        let mut patch = Map::new();
        patch.insert("model".into(), json!("user-model"));
        let form = service.update("phoenix.demo", &patch, 1).unwrap();
        assert_eq!(form.values["model"], "user-model");
        assert_eq!(form.overrides["model"], "user-model");
    }

    #[test]
    fn a_stale_revision_is_refused() {
        let service = service();
        let mut patch = Map::new();
        patch.insert("model".into(), json!("first"));
        service.update("phoenix.demo", &patch, 0).unwrap();
        let error = service.update("phoenix.demo", &patch, 0).unwrap_err();
        assert_eq!(
            error,
            SettingsError::StaleRevision {
                expected: 0,
                actual: 1
            }
        );
    }

    #[test]
    fn invalid_values_and_unknown_keys_are_refused() {
        let service = service();
        let mut too_big = Map::new();
        too_big.insert("retries".into(), json!(9));
        assert!(matches!(
            service.update("phoenix.demo", &too_big, 0),
            Err(SettingsError::InvalidValue { .. })
        ));
        let mut unknown = Map::new();
        unknown.insert("nope".into(), json!(1));
        assert!(matches!(
            service.update("phoenix.demo", &unknown, 0),
            Err(SettingsError::UnknownKey(_))
        ));
    }

    #[test]
    fn secrets_are_never_returned() {
        let service = service();
        let mut patch = Map::new();
        patch.insert("api_key".into(), json!("sk-live-secret"));
        let form = service.update("phoenix.demo", &patch, 0).unwrap();
        let rendered = form.values.to_string();
        assert!(!rendered.contains("sk-live-secret"));
        assert_eq!(form.values["api_key"]["$set"], true);
    }

    #[test]
    fn replace_resets_to_the_inherited_layers() {
        let service = service();
        let mut patch = Map::new();
        patch.insert("model".into(), json!("mine"));
        service.update("phoenix.demo", &patch, 0).unwrap();
        let form = service.replace("phoenix.demo", &Map::new(), 1).unwrap();
        assert_eq!(form.values["model"], "default-model");
        assert!(form.overrides.as_object().unwrap().is_empty());
    }

    #[test]
    fn duplicate_namespaces_are_refused() {
        let service = service();
        assert!(matches!(
            service.register(schema()),
            Err(SettingsError::DuplicateNamespace(_))
        ));
    }

    #[tokio::test]
    async fn the_plugin_registers_the_service() {
        let plugin = SettingsPlugin::new();
        let mut grants = std::collections::BTreeSet::new();
        grants.insert("services.register".to_string());
        let context = PluginContext::for_test(SettingsPlugin::ID, grants);
        plugin.activate(context).await.unwrap();
        assert!(plugin.service().revision("missing").is_err());
    }
}
