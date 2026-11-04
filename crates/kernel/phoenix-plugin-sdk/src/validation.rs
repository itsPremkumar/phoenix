use std::collections::BTreeSet;

use crate::{PluginError, PluginManifest, PLUGIN_API_VERSION};

pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-'
                        || byte == b'_'
                })
        })
}

/// Whether `namespace` is a mountable plugin API namespace.
///
/// The rules mirror the API host's surface validation: every plugin surface lives under
/// `/api/plugins/`, uses only lowercase, digit, `-`, `_` and `.` path parts, and cannot
/// escape its namespace.
pub fn is_valid_plugin_namespace(namespace: &str) -> bool {
    namespace.starts_with(crate::routes::PLUGIN_NAMESPACE_PREFIX)
        && namespace.len() <= 256
        && !namespace.ends_with('/')
        && !namespace.contains("//")
        && namespace.split('/').skip(1).all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-'
                        || byte == b'_'
                        || byte == b'.'
                })
        })
}

pub fn risk_level(value: &str) -> Option<phoenix_core::RiskLevel> {
    use phoenix_core::RiskLevel;
    match value {
        "read_only" => Some(RiskLevel::ReadOnly),
        "mutating" => Some(RiskLevel::Mutating),
        "destructive" => Some(RiskLevel::Destructive),
        "external" => Some(RiskLevel::External),
        "privileged" => Some(RiskLevel::Privileged),
        _ => None,
    }
}

pub fn validate_manifest(manifest: &PluginManifest) -> Result<(), PluginError> {
    if !is_valid_plugin_id(&manifest.id) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid plugin id `{}`",
            manifest.id
        )));
    }
    // API v1 historically accepts bounded version labels, not only SemVer.
    if manifest.version.is_empty() || manifest.version.len() > 64 {
        return Err(PluginError::InvalidManifest(format!(
            "invalid version for `{}`",
            manifest.id
        )));
    }
    if manifest.api_version != PLUGIN_API_VERSION {
        return Err(PluginError::InvalidManifest(format!(
            "plugin `{}` API version {} is incompatible with host API {}",
            manifest.id, manifest.api_version, PLUGIN_API_VERSION,
        )));
    }
    if let Some(category) = &manifest.category {
        for (field, value) in [
            ("category", category.category.as_str()),
            ("subcategory", category.subcategory.as_str()),
        ] {
            if value.is_empty()
                || value.len() > 64
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
            {
                return Err(PluginError::InvalidManifest(format!(
                    "plugin `{}` has an invalid {field}; use 1..=64 lowercase ASCII letters, digits, or underscores",
                    manifest.id,
                )));
            }
        }
    }
    let unique = manifest.dependencies.iter().collect::<BTreeSet<_>>();
    if unique.len() != manifest.dependencies.len() || unique.contains(&&manifest.id) {
        return Err(PluginError::InvalidManifest(format!(
            "invalid dependencies for `{}`",
            manifest.id
        )));
    }
    if let Some(dependency) = manifest
        .dependencies
        .iter()
        .find(|dependency| !is_valid_plugin_id(dependency))
    {
        return Err(PluginError::InvalidManifest(format!(
            "plugin `{}` declares malformed dependency id `{dependency}`",
            manifest.id,
        )));
    }
    Ok(())
}

pub fn validate_service_name(name: &str) -> Result<(), PluginError> {
    if name.is_empty() || name.len() > 128 || name.contains(char::is_whitespace) {
        Err(PluginError::InvalidManifest(format!(
            "invalid service name `{name}`"
        )))
    } else {
        Ok(())
    }
}

pub fn validate_tool_spec(spec: &phoenix_core::ToolSpec) -> Result<(), PluginError> {
    if spec.name.is_empty()
        || spec.name.len() > 128
        || !spec
            .name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(PluginError::InvalidManifest(format!(
            "invalid tool name `{}`",
            spec.name
        )));
    }
    if spec.timeout_ms == 0 || spec.timeout_ms > 600_000 {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` timeout is outside 1..=600000 ms",
            spec.name
        )));
    }
    if spec.max_output_bytes == 0 || spec.max_output_bytes > 4 * 1024 * 1024 {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` output limit is outside 1..=4194304 bytes",
            spec.name
        )));
    }
    if !spec.input_schema.is_object()
        || serde_json::to_vec(&spec.input_schema).map_or(true, |schema| schema.len() > 64 * 1024)
    {
        return Err(PluginError::InvalidManifest(format!(
            "tool `{}` schema must be an object no larger than 64 KiB",
            spec.name
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_grammar_and_v1_version_labels_are_preserved() {
        assert!(is_valid_plugin_id("phoenix.tools.file-system"));
        for id in ["", "Phoenix.tools", "../plugin", "a..b", "a/b", "a b"] {
            assert!(!is_valid_plugin_id(id), "{id}");
        }
        assert!(validate_manifest(&PluginManifest::new("legacy.plugin", "preview-build")).is_ok());
    }

    #[test]
    fn invalid_dependencies_and_api_versions_fail() {
        let mut manifest = PluginManifest::new("plugin", "1.0.0");
        manifest.dependencies.push("plugin".into());
        assert!(validate_manifest(&manifest).is_err());
        manifest.dependencies.clear();
        manifest.api_version = 99;
        assert!(validate_manifest(&manifest).is_err());
    }
}
