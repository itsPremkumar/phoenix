//! Operator browser settings mapped onto the browser plugin's backend
//! configuration, plus the per-call engine checks shared by the browser tool
//! executor and the API capability report.
//!
//! Everything here is pure: it reads a typed configuration, resolves binaries
//! with the browser plugin's own detection, and never launches a process.

use std::path::PathBuf;

use phoenix_browser::{
    backend_status, select_engine, BackendStatus, BrowserBackend, BrowserCatalog, BrowserConfig,
    BrowserError,
};
use phoenix_config::{BrowserBackendSetting, ToolsConfig};

/// Map the operator's `[tools]` browser settings onto the browser plugin's
/// backend configuration.
///
/// Unset values keep the plugin defaults: the `chrome_cdp` backend, the
/// `["chrome"]` engine allowlist, its 300 s idle timeout and its bounded
/// snapshot caps. Existing Chrome/Edge behavior is therefore unchanged for a
/// configuration that predates the backend settings.
#[must_use]
pub fn settings_from_tools(tools: &ToolsConfig) -> BrowserConfig {
    BrowserConfig {
        backend: backend_from_setting(tools.browser_backend),
        engine_allowlist: tools.browser_engine_allowlist.clone(),
        agent_browser_binary: tools.browser_agent_browser_binary.clone(),
        obscura_binary: tools.browser_obscura_binary.clone(),
        idle_timeout_s: tools.browser_idle_timeout_s,
        snapshot_max_depth: tools.browser_snapshot_max_depth,
        snapshot_max_nodes: tools.browser_snapshot_max_nodes,
        allow_private_network: tools.browser_allow_private_network,
        binary: tools.browser_program.clone().unwrap_or_default(),
        headless: tools.browser_headless,
        command_timeout_ms: tools.browser_timeout_ms,
        ..BrowserConfig::default()
    }
}

/// The browser plugin backend selected by a typed configuration value.
#[must_use]
pub const fn backend_from_setting(setting: BrowserBackendSetting) -> BrowserBackend {
    match setting {
        BrowserBackendSetting::ChromeCdp => BrowserBackend::ChromeCdp,
        BrowserBackendSetting::AgentBrowser => BrowserBackend::AgentBrowser,
        BrowserBackendSetting::Obscura => BrowserBackend::Obscura,
    }
}

/// Validate one per-call `engine` request.
///
/// The value must be a bounded engine name, listed in the configured
/// allowlist, and drivable by the active backend according to the shipped
/// catalog. `None` means the backend's own default and is always accepted;
/// anything else is either returned normalized or refused with a typed error.
///
/// # Errors
///
/// Returns [`BrowserError::EngineNotAllowed`] for an engine outside the
/// allowlist or unsupported by the active backend, [`BrowserError::Protocol`]
/// for a malformed engine name, and [`BrowserError::Protocol`] when the
/// shipped catalog cannot be read.
pub fn engine_for_call(
    config: &BrowserConfig,
    requested: Option<&str>,
) -> Result<Option<String>, BrowserError> {
    let Some(engine) = select_engine(config, requested)? else {
        return Ok(None);
    };
    let catalog = BrowserCatalog::builtin()?;
    let supported = catalog.engines(config.backend);
    if !supported.iter().any(|entry| entry == &engine) {
        return Err(BrowserError::EngineNotAllowed {
            engine,
            allowed: supported.to_vec(),
        });
    }
    Ok(Some(engine))
}

/// Resolve the per-call engine and the CDP launch configuration the browser
/// tool executor will use. Every refusal happens here, before a process
/// starts: an engine outside the allowlist, an engine the backend cannot
/// drive, a missing engine binary, or an external backend the executor does
/// not speak to.
///
/// # Errors
///
/// Returns the typed error for the first refusal: [`BrowserError::EngineNotAllowed`],
/// [`BrowserError::BackendUnavailable`], [`BrowserError::BackendMisconfigured`]
/// or [`BrowserError::Protocol`] for a malformed engine name or catalog.
pub fn executor_config(
    backend: &BrowserConfig,
    cdp: &crate::browser::BrowserConfig,
    requested: Option<&str>,
) -> Result<crate::browser::BrowserConfig, BrowserError> {
    let engine = engine_for_call(backend, requested)?;
    if backend.backend != BrowserBackend::ChromeCdp {
        return Err(BrowserError::BackendMisconfigured {
            backend: backend.backend.as_str().to_owned(),
            reason: "the external backend is not wired into this executor; set tools.browser_backend = \"chrome_cdp\"".to_owned(),
        });
    }
    let mut config = cdp.clone();
    if let Some(engine) = engine.as_deref() {
        config.program = Some(engine_program(engine)?.display().to_string());
    }
    Ok(config)
}

/// Resolve an engine name to the installed Chromium-family executable the CDP
/// backend launches.
///
/// The browser plugin owns binary detection; this only asks it what is
/// installed. A name that is not installed is a typed refusal naming it, never
/// a silent fallback to a different browser.
///
/// # Errors
///
/// Returns [`BrowserError::BackendUnavailable`] when the engine is not
/// installed, or [`BrowserError::BackendMisconfigured`] when the name looks
/// like a path that is not a file.
pub fn engine_program(engine: &str) -> Result<PathBuf, BrowserError> {
    let mut refused = None;
    for candidate in engine_candidates(engine) {
        let probe = BrowserConfig {
            binary: candidate,
            ..BrowserConfig::default()
        };
        match backend_status(&probe, BrowserBackend::ChromeCdp) {
            BackendStatus::Available { path, .. } => return Ok(path),
            status => refused = Some(status),
        }
    }
    match refused {
        Some(BackendStatus::NotConfigured { reason }) => Err(BrowserError::BackendMisconfigured {
            backend: BrowserBackend::ChromeCdp.as_str().to_owned(),
            reason,
        }),
        _ => Err(BrowserError::BackendUnavailable {
            backend: BrowserBackend::ChromeCdp.as_str().to_owned(),
            binary: engine.to_owned(),
        }),
    }
}

/// Candidate executable names for an engine: the engine itself, plus every
/// entry of the browser plugin's published Chromium binary list that names it
/// (for example `edge` is installed as `msedge`). The plugin's list stays the
/// single source of binary names.
fn engine_candidates(engine: &str) -> Vec<String> {
    let mut candidates = vec![engine.to_owned()];
    for binary in phoenix_browser::CHROMIUM_BINARIES {
        if *binary != engine && binary.contains(engine) {
            candidates.push((*binary).to_owned());
        }
    }
    candidates
}

/// Add the optional per-call `engine` property to a browser tool schema.
///
/// The executor validates the value with [`engine_for_call`] before it reaches
/// a backend, so the schema is only widened for tools that honor it.
#[must_use]
pub fn with_engine_argument(mut spec: phoenix_core::ToolSpec) -> phoenix_core::ToolSpec {
    if let Some(properties) = spec
        .input_schema
        .get_mut("properties")
        .and_then(serde_json::Value::as_object_mut)
    {
        properties.insert(
            "engine".to_owned(),
            serde_json::json!({
                "type": "string",
                "maxLength": 64,
                "description": "Optional engine for this call. It must be listed in the configured engine allowlist and supported by the active browser backend; an unlisted engine is refused."
            }),
        );
    }
    spec
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_settings_keep_the_chrome_cdp_defaults() {
        let config = settings_from_tools(&ToolsConfig::default());

        assert_eq!(config.backend, BrowserBackend::ChromeCdp);
        assert_eq!(config.engine_allowlist, vec!["chrome".to_owned()]);
        assert_eq!(config.agent_browser_binary, None);
        assert_eq!(config.obscura_binary, None);
        assert_eq!(config.idle_timeout_s, 300);
        assert_eq!(config.snapshot_max_depth, 8);
        assert_eq!(config.snapshot_max_nodes, 500);
        assert!(!config.allow_private_network);
    }

    #[test]
    fn configured_settings_map_onto_the_backend_configuration() {
        let tools = ToolsConfig {
            browser_backend: BrowserBackendSetting::AgentBrowser,
            browser_engine_allowlist: vec!["chrome".into(), "obscura".into()],
            browser_agent_browser_binary: Some("C:/tools/agent-browser.exe".into()),
            browser_obscura_binary: Some("obscura".into()),
            browser_idle_timeout_s: 45,
            browser_snapshot_max_depth: 3,
            browser_snapshot_max_nodes: 90,
            browser_allow_private_network: true,
            ..ToolsConfig::default()
        };

        let config = settings_from_tools(&tools);

        assert_eq!(config.backend, BrowserBackend::AgentBrowser);
        assert_eq!(config.engine_allowlist, vec!["chrome", "obscura"]);
        assert_eq!(
            config.agent_browser_binary.as_deref(),
            Some("C:/tools/agent-browser.exe")
        );
        assert_eq!(config.obscura_binary.as_deref(), Some("obscura"));
        assert_eq!(config.idle_timeout_s, 45);
        assert_eq!(config.snapshot_max_depth, 3);
        assert_eq!(config.snapshot_max_nodes, 90);
        assert!(config.allow_private_network);
    }

    #[test]
    fn an_unlisted_engine_is_a_typed_refusal() {
        let config = BrowserConfig {
            engine_allowlist: vec!["chrome".into()],
            ..BrowserConfig::default()
        };

        let error = engine_for_call(&config, Some("obscura")).expect_err("must refuse");

        assert!(matches!(error, BrowserError::EngineNotAllowed { .. }));
        assert!(error.to_string().contains("obscura"), "{error}");
    }

    #[test]
    fn an_allowed_engine_passes_through_and_an_absent_one_stays_default() {
        let config = BrowserConfig {
            engine_allowlist: vec!["chrome".into()],
            ..BrowserConfig::default()
        };

        assert_eq!(
            engine_for_call(&config, Some("chrome")).expect("allowed"),
            Some("chrome".to_owned())
        );
        assert_eq!(engine_for_call(&config, None).expect("default"), None);
        assert_eq!(
            engine_for_call(&config, Some("  ")).expect("blank is default"),
            None
        );
    }

    #[test]
    fn an_engine_the_active_backend_cannot_drive_is_refused() {
        // chrome_cdp drives Chromium-family engines only; obscura is a real
        // engine name but this backend cannot use it.
        let config = BrowserConfig {
            engine_allowlist: vec!["obscura".into()],
            ..BrowserConfig::default()
        };

        let error = engine_for_call(&config, Some("obscura")).expect_err("must refuse");

        assert!(matches!(error, BrowserError::EngineNotAllowed { .. }));
        assert_eq!(config.backend, BrowserBackend::ChromeCdp);
    }

    #[test]
    fn an_engine_name_is_bounded_and_never_a_url() {
        let config = BrowserConfig {
            engine_allowlist: vec!["../evil".into()],
            ..BrowserConfig::default()
        };

        let error = engine_for_call(&config, Some("../evil")).expect_err("must refuse");

        assert!(!matches!(error, BrowserError::EngineNotAllowed { .. }));
        assert!(
            error.to_string().contains("not a valid engine name"),
            "{error}"
        );
    }

    #[test]
    fn an_installed_engine_resolves_to_its_executable() {
        let file = tempfile::NamedTempFile::new().expect("temp file");

        let resolved =
            engine_program(&file.path().display().to_string()).expect("the file resolves");

        assert_eq!(resolved, file.path().to_path_buf());
    }

    #[test]
    fn a_missing_engine_is_a_typed_refusal_naming_it() {
        let error = engine_program("phoenix-missing-engine-xyz").expect_err("must refuse");

        assert!(matches!(error, BrowserError::BackendUnavailable { .. }));
        assert!(error.to_string().contains("phoenix-missing-engine-xyz"));
    }

    #[test]
    fn the_executor_refuses_an_unlisted_engine() {
        let backend = BrowserConfig {
            engine_allowlist: vec!["chrome".into()],
            ..BrowserConfig::default()
        };

        let error = executor_config(
            &backend,
            &crate::browser::BrowserConfig::default(),
            Some("obscura"),
        )
        .expect_err("must refuse");

        assert!(matches!(error, BrowserError::EngineNotAllowed { .. }));
        assert!(error.to_string().contains("obscura"), "{error}");
    }

    #[test]
    fn the_executor_refuses_an_external_backend_instead_of_falling_back() {
        let backend = BrowserConfig {
            backend: BrowserBackend::AgentBrowser,
            ..BrowserConfig::default()
        };

        let error = executor_config(&backend, &crate::browser::BrowserConfig::default(), None)
            .expect_err("must refuse");

        assert!(matches!(error, BrowserError::BackendMisconfigured { .. }));
        assert!(error.to_string().contains("not wired"), "{error}");
    }

    #[test]
    fn the_executor_keeps_the_cdp_configuration_without_an_engine() {
        let cdp = crate::browser::BrowserConfig {
            program: Some("C:/browsers/chrome.exe".into()),
            headless: false,
            ..crate::browser::BrowserConfig::default()
        };

        let config = executor_config(&BrowserConfig::default(), &cdp, None).expect("resolves");

        assert_eq!(config.program.as_deref(), Some("C:/browsers/chrome.exe"));
        assert!(!config.headless);
    }

    #[test]
    fn the_engine_argument_is_added_to_a_browser_schema() {
        let spec = phoenix_core::ToolSpec::new(
            "browser_probe",
            "probe",
            serde_json::json!({"type":"object","properties":{"url":{"type":"string"}}}),
            phoenix_core::RiskLevel::External,
        );

        let widened = with_engine_argument(spec);

        assert_eq!(
            widened.input_schema["properties"]["engine"]["type"],
            "string"
        );
        assert_eq!(widened.input_schema["properties"]["url"]["type"], "string");
    }
}
