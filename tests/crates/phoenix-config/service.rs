//! The always-on service settings: their defaults and their bounds.

use phoenix_config::{Config, RestartPolicy, ServiceConfig, ServiceScope};

fn a_config_with_service(toml: &str) -> Result<Config, String> {
    let mut config = Config::default();
    let value: toml::Value = toml::from_str(toml)
        .map_err(|error| format!("the test document is not valid TOML: {error}"))?;
    let table = value
        .as_table()
        .ok_or_else(|| "the test document is not a table".to_string())?;
    let section = table
        .get("service")
        .ok_or_else(|| "the test document has no service section".to_string())?;
    let service: ServiceConfig = section
        .clone()
        .try_into()
        .map_err(|error| format!("the service section is not valid: {error}"))?;
    config.service = service;
    Ok(config)
}

#[test]
fn the_defaults_are_a_service_that_comes_back() {
    let service = ServiceConfig::default();
    assert!(service.autostart, "auto-start is on by default");
    assert_eq!(
        service.restart_policy,
        RestartPolicy::Always,
        "an always-on service comes back"
    );
    assert_eq!(
        service.scope,
        ServiceScope::System,
        "SL-07: the default survives a reboot without an interactive logon"
    );
    assert!(service.enabled, "SL-11: the lifecycle gate is on by default");
    assert!(service.max_restarts > 0, "the restart bound is not zero");
    assert!(service.backoff_max_ms >= service.backoff_base_ms);
    assert!(service.health_check_failure_threshold > 0);
    assert!(
        service.min_free_disk_mb > 0,
        "a service insists on free disk"
    );
}

#[test]
fn the_defaults_validate() {
    let errors = ServiceConfig::default().validate();
    assert!(errors.is_empty(), "the defaults are valid: {errors:?}");
}

#[test]
fn an_unbounded_restart_count_is_refused() {
    let mut service = ServiceConfig::default();
    service.max_restarts = 100_000;
    let errors = service.validate();
    assert!(
        errors
            .iter()
            .any(|error| error.path == "service.max_restarts"),
        "the bound is refused: {errors:?}"
    );
}

#[test]
fn a_backoff_that_shrinks_is_refused() {
    let mut service = ServiceConfig::default();
    service.backoff_base_ms = 10_000;
    service.backoff_max_ms = 1_000;
    let errors = service.validate();
    assert!(
        errors
            .iter()
            .any(|error| error.path == "service.backoff_max_ms"),
        "the ceiling has to be above the base: {errors:?}"
    );
}

#[test]
fn a_jitter_outside_the_range_is_refused() {
    let mut service = ServiceConfig::default();
    service.backoff_jitter = 1.5;
    let errors = service.validate();
    assert!(
        errors
            .iter()
            .any(|error| error.path == "service.backoff_jitter"),
        "the jitter is refused: {errors:?}"
    );
}

#[test]
fn a_health_check_that_never_fails_is_refused() {
    let mut service = ServiceConfig::default();
    service.health_check_failure_threshold = 0;
    let errors = service.validate();
    assert!(
        errors
            .iter()
            .any(|error| error.path == "service.health_check_failure_threshold"),
        "a threshold of zero would never trip: {errors:?}"
    );
}

#[test]
fn an_unknown_key_in_the_service_section_is_refused() {
    let result = a_config_with_service(
        r#"
[service]
enabled = true
this_is_not_a_setting = 3
"#,
    );
    assert!(
        result.is_err(),
        "an unknown setting is a configuration error"
    );
}

#[test]
fn the_service_section_is_read_from_the_document() {
    let config = a_config_with_service(
        r#"
[service]
enabled = true
autostart = false
scope = "system"
restart_policy = "on_failure"
max_restarts = 4
health_check_interval_seconds = 30
"#,
    )
    .expect("the document is valid");
    assert!(config.service.enabled);
    assert!(!config.service.autostart);
    assert_eq!(config.service.scope, ServiceScope::System);
    assert_eq!(config.service.restart_policy, RestartPolicy::OnFailure);
    assert_eq!(config.service.max_restarts, 4);
    assert_eq!(config.service.health_check_interval_seconds, 30);
}

#[test]
fn the_service_section_is_recognised_as_a_top_level_key() {
    // The strict loader rejects a top-level key it does not know. The service
    // section has to be one it knows.
    let mut config = Config::default();
    config.service.enabled = true;
    let serialized = serde_json::to_value(&config).expect("the configuration serializes");
    let keys: Vec<&String> = serialized
        .as_object()
        .expect("the configuration is an object")
        .keys()
        .collect();
    assert!(
        keys.contains(&&"service".to_string()),
        "the service section is a known key: {keys:?}"
    );
}
