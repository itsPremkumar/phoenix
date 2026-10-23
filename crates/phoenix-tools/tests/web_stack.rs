//! The live web stack, as the tool registry exposes it.
//!
//! The tests here cover the wiring: which tools are advertised, what the policy allows,
//! and what the tools answer. The tests that reach the network are marked `ignored`,
//! because the live web is not a fixture and a test suite must not depend on it.

use phoenix_core::RiskLevel;
use phoenix_tools::{ToolPolicyConfig, ToolRegistry};
use serde_json::json;

/// A policy with the live web turned on.
fn web_policy() -> ToolPolicyConfig {
    ToolPolicyConfig {
        web_search_enabled: true,
        web: phoenix_tools::web::WebStackConfig {
            enabled: true,
            crawl_enabled: true,
            archive_enabled: true,
            render_enabled: true,
            ..phoenix_tools::web::WebStackConfig::default()
        },
        ..ToolPolicyConfig::default()
    }
}

/// A policy with the live web turned off.
fn offline_policy() -> ToolPolicyConfig {
    ToolPolicyConfig::default()
}

#[test]
fn the_web_tools_are_advertised_when_the_operator_enables_them() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    let names: Vec<String> = registry.specs().into_iter().map(|spec| spec.name).collect();
    for expected in [
        "web_search",
        "web_extract",
        "web_crawl",
        "web_archive",
        "web_sources",
        "web_browse",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "{expected} must be advertised, got {names:?}"
        );
    }
}

#[test]
fn the_web_tools_are_hidden_when_the_operator_does_not() {
    let registry = ToolRegistry::with_policy(&offline_policy()).expect("the registry builds");
    let names: Vec<String> = registry.specs().into_iter().map(|spec| spec.name).collect();
    for name in [
        "web_search",
        "web_extract",
        "web_crawl",
        "web_archive",
        "web_browse",
    ] {
        assert!(
            !names.iter().any(|held| held == name),
            "{name} must not be advertised"
        );
    }
}

#[test]
fn the_crawling_tool_needs_its_own_switch() {
    let mut policy = web_policy();
    policy.web.crawl_enabled = false;
    policy.web.archive_enabled = false;
    policy.web.render_enabled = false;
    let registry = ToolRegistry::with_policy(&policy).expect("the registry builds");
    let names: Vec<String> = registry.specs().into_iter().map(|spec| spec.name).collect();
    assert!(names.iter().any(|name| name == "web_search"));
    for name in ["web_crawl", "web_archive", "web_browse"] {
        assert!(!names.iter().any(|held| held == name), "{name} must be off");
    }
}

#[tokio::test]
async fn the_web_tools_reach_the_network_and_are_gated_by_it() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    for name in [
        "web_search",
        "web_extract",
        "web_crawl",
        "web_archive",
        "web_browse",
    ] {
        let spec = registry
            .specs()
            .into_iter()
            .find(|spec| spec.name == name)
            .expect("the tool is registered");
        assert_eq!(spec.risk, RiskLevel::External, "{name} reaches the network");
    }
}

#[tokio::test]
async fn the_source_catalogue_names_free_sources() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    let output = registry.execute("web_sources", &json!({})).await;
    assert!(!output.is_error, "the catalogue must be readable");
    assert!(output.content.contains("Wikipedia"));
    assert!(output.content.contains("arXiv"));
    // Every source in the catalogue is free, and the catalogue says so.
    let structured = output.structured.expect("the catalogue is structured");
    let sources = structured["sources"]
        .as_array()
        .expect("the sources are a list");
    assert!(!sources.is_empty());
    for source in sources {
        assert_eq!(
            source["needs_key"],
            json!(false),
            "{} must not need a key",
            source["id"]
        );
    }
}

#[tokio::test]
async fn the_source_catalogue_is_narrowed_by_kind() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    let output = registry
        .execute("web_sources", &json!({"kind": "archive"}))
        .await;
    assert!(!output.is_error);
    assert!(output.content.contains("Common Crawl"));
    assert!(!output.content.contains("Wiby"));
}

#[tokio::test]
#[ignore = "reaches the live web"]
async fn a_search_answers_from_the_free_backends() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    let output = registry
        .execute(
            "web_search",
            &json!({"query": "rust programming language", "limit": 5}),
        )
        .await;
    assert!(!output.is_error, "the search must answer: {output:?}");
    let structured = output.structured.expect("the search is structured");
    let results = structured["results"]
        .as_array()
        .expect("the results are a list");
    assert!(!results.is_empty(), "the search must find something");
    for result in results {
        assert!(result["url"]
            .as_str()
            .unwrap_or_default()
            .starts_with("http"));
    }
}

#[tokio::test]
#[ignore = "reaches the live web"]
async fn a_page_is_read() {
    let registry = ToolRegistry::with_policy(&web_policy()).expect("the registry builds");
    let output = registry
        .execute("web_extract", &json!({"url": "https://example.com/"}))
        .await;
    assert!(!output.is_error, "the page must be read: {output:?}");
    let structured = output.structured.expect("the read is structured");
    assert!(structured["words"].as_u64().unwrap_or_default() > 0);
}
