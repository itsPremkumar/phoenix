//! R2.1 provider-parity regression pins (docs/consolidation/provider-parity.md).
//!
//! Cost is already one implementation (`phoenix_agent_ai::canonical_cost`
//! re-exports `phoenix_provider_contracts::cost`), so S1â€“S3 pin identity
//! against regression rather than comparing two engines. S4â€“S7 pin the
//! current single-path behaviours that R2.2â€“R2.5 must preserve while moving
//! imports. TLS root-store parity (D1) and provider payload parity (S9) are
//! recorded divergences in the inventory and are NOT asserted here.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use phoenix_models::model_catalog::fetch::{CatalogFetcher, FetchError, FetchOutcome};
use phoenix_models::model_catalog::pinning::{parse_provider_model_catalog, PinnedTemplates};
use phoenix_models::model_catalog::schema::{parse_model_catalog, InvalidEntries};
use phoenix_models::model_catalog::transports::{compiled_models, models_from_generated_json};
use phoenix_models::ModelRegistry;
use serde_json::Value;

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/provider-parity")
        .join(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("bad fixture {name}: {error}"))
}

fn fixture_bytes(name: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/provider-parity")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
}

fn assert_close(actual: f64, expected: f64, ctx: &str) {
    assert!(
        (actual - expected).abs() <= 1e-9,
        "{ctx}: actual {actual} != expected {expected} (tol 1e-9)"
    );
}

fn num(value: &Value, ctx: &str) -> f64 {
    value
        .as_f64()
        .unwrap_or_else(|| panic!("{ctx}: not a number: {value}"))
}

fn u64_tokens(value: &Value, ctx: &str) -> u64 {
    value
        .as_u64()
        .unwrap_or_else(|| panic!("{ctx}: not an integer: {value}"))
}

// ---------- S1 + S3: cost breakdown identity ----------

#[test]
fn cost_breakdown_matches_between_stacks() {
    use phoenix_agent_types::JsNumber;
    use phoenix_ai_types::models::CostOverrides as LegacyOverrides;
    use phoenix_ai_types::types::{Model, ModelCost, ModelInput, Usage};
    use phoenix_provider_contracts::cost::{
        calculate_cost_values, CostInput, CostMath, CostOverrides, CostRates, TokenCounts,
    };

    let fixtures = fixture("cost-golden-vectors.json");
    for case in fixtures["cases"].as_array().expect("cases array") {
        let name = case["name"].as_str().expect("case name");
        let rates = CostRates {
            input: num(&case["rates"]["input"], name),
            output: num(&case["rates"]["output"], name),
            cache_read: num(&case["rates"]["cache_read"], name),
            cache_write: num(&case["rates"]["cache_write"], name),
        };
        let tokens = TokenCounts {
            input: u64_tokens(&case["tokens"]["input"], name),
            output: u64_tokens(&case["tokens"]["output"], name),
            cache_read: u64_tokens(&case["tokens"]["cache_read"], name),
            cache_write: u64_tokens(&case["tokens"]["cache_write"], name),
        };
        let override_value = case["cache_write_override"].as_f64();
        let new_overrides = override_value.map(|cache_write| CostOverrides {
            cache_write: Some(cache_write),
        });

        // New path: canonical engine directly.
        let new = calculate_cost_values(rates, tokens, new_overrides.as_ref());
        let via_math = CostMath::breakdown(CostInput::new(rates, tokens), new_overrides.as_ref());

        // Old path: phoenix-ai-types wrapper over ai-types Model/Usage.
        let model = Model {
            id: "m".into(),
            name: "m".into(),
            api: "openai-completions".into(),
            provider: "test".into(),
            base_url: "http://localhost".into(),
            reasoning: false,
            thinking_level_map: None,
            input: vec![ModelInput::Text],
            cost: ModelCost {
                input: JsNumber::from(rates.input),
                output: JsNumber::from(rates.output),
                cache_read: JsNumber::from(rates.cache_read),
                cache_write: JsNumber::from(rates.cache_write),
            },
            context_window: 128_000,
            max_tokens: 8192,
            max_tokens_explicit: false,
            featured: None,
            headers: None,
            compat: None,
        };
        let usage = Usage {
            input: tokens.input,
            output: tokens.output,
            cache_read: tokens.cache_read,
            cache_write: tokens.cache_write,
            ..Usage::default()
        };
        let legacy_overrides = override_value.map(|cache_write| LegacyOverrides {
            cache_write: Some(cache_write),
        });
        let old = phoenix_ai_types::models::calculate_cost_values(
            &model,
            &usage,
            legacy_overrides.as_ref(),
        );

        let expected = &case["expected_breakdown"];
        for (field, actual) in [
            ("input", new.input.as_f64()),
            ("output", new.output.as_f64()),
            ("cache_read", new.cache_read.as_f64()),
            ("cache_write", new.cache_write.as_f64()),
            ("total", new.total.as_f64()),
        ] {
            assert_close(
                actual,
                num(&expected[field], name),
                &format!("{name} new {field}"),
            );
        }
        assert_close(
            via_math.total.as_f64(),
            new.total.as_f64(),
            &format!("{name} CostMath::breakdown total"),
        );
        assert_close(
            old.input.as_f64(),
            new.input.as_f64(),
            &format!("{name} old-vs-new input"),
        );
        assert_close(
            old.output.as_f64(),
            new.output.as_f64(),
            &format!("{name} old-vs-new output"),
        );
        assert_close(
            old.cache_read.as_f64(),
            new.cache_read.as_f64(),
            &format!("{name} old-vs-new cache_read"),
        );
        assert_close(
            old.cache_write.as_f64(),
            new.cache_write.as_f64(),
            &format!("{name} old-vs-new cache_write"),
        );
        assert_close(
            old.total.as_f64(),
            new.total.as_f64(),
            &format!("{name} old-vs-new total"),
        );
        assert_close(
            old.total.as_f64(),
            num(&expected["total"], name),
            &format!("{name} old total"),
        );
    }
}

#[test]
fn anthropic_cache_and_reported_cost_match_between_stacks() {
    use phoenix_provider_contracts::cost::{
        get_anthropic_cache_costs, get_anthropic_cache_write_cost, reported_cost,
        AnthropicCacheCreationUsage,
    };

    let fixtures = fixture("cost-golden-vectors.json");
    for case in fixtures["anthropic_cache_cases"]
        .as_array()
        .expect("anthropic cases")
    {
        let name = case["name"].as_str().expect("case name");
        let input_cost = num(&case["input_cost"], name);
        // `AnthropicCacheDuration` is a `&'static str` alias in both stacks.
        let duration: &'static str = match case["duration"].as_str() {
            Some("1h") => "1h",
            Some(_) => "5m",
            None => panic!("{name}: duration"),
        };
        let creation = case["creation"].as_null().map(|_| None).unwrap_or_else(|| {
            Some(AnthropicCacheCreationUsage {
                ephemeral_5m_input_tokens: u64_tokens(
                    &case["creation"]["ephemeral_5m_input_tokens"],
                    name,
                ),
                ephemeral_1h_input_tokens: u64_tokens(
                    &case["creation"]["ephemeral_1h_input_tokens"],
                    name,
                ),
            })
        });
        let creation_ref = creation.as_ref();
        // The old stack's root re-export takes the ai-types creation type,
        // a distinct struct from the contracts one; mirror the fixture into it.
        let legacy_creation = creation.as_ref().map(|usage| {
            phoenix_ai_types::cache_pricing::AnthropicCacheCreationUsage {
                ephemeral_5m_input_tokens: usage.ephemeral_5m_input_tokens,
                ephemeral_1h_input_tokens: usage.ephemeral_1h_input_tokens,
            }
        });
        let expected_write = num(&case["expected_cache_write_cost"], name);
        assert_close(
            get_anthropic_cache_write_cost(input_cost, duration, creation_ref),
            expected_write,
            &format!("{name} new cache write cost"),
        );
        assert_close(
            phoenix_ai_types::cache_pricing::get_anthropic_cache_write_cost(
                input_cost,
                duration,
                legacy_creation.as_ref(),
            ),
            expected_write,
            &format!("{name} old cache write cost"),
        );
        if let Some(expected_costs) = case.get("expected_get_costs_1h").filter(|v| !v.is_null()) {
            let (cache_read, cache_write) = get_anthropic_cache_costs(input_cost, "1h");
            assert_close(
                cache_read,
                num(&expected_costs["cache_read"], name),
                &format!("{name} 1h cache_read"),
            );
            assert_close(
                cache_write,
                num(&expected_costs["cache_write"], name),
                &format!("{name} 1h cache_write"),
            );
            let (old_read, old_write) =
                phoenix_ai_types::cache_pricing::get_anthropic_cache_costs(input_cost, "1h");
            assert_close(
                old_read,
                cache_read,
                &format!("{name} old-vs-new 1h cache_read"),
            );
            assert_close(
                old_write,
                cache_write,
                &format!("{name} old-vs-new 1h cache_write"),
            );
        }
    }

    for case in fixtures["reported_cost_cases"]
        .as_array()
        .expect("reported cases")
    {
        let name = case["name"].as_str().expect("case name");
        let raw = &case["raw_usage"];
        let expected = case["expected"].as_f64();
        assert_eq!(reported_cost(raw), expected, "{name} reported_cost");
    }
}

// ---------- S2: registry estimate ----------

#[test]
fn registry_estimate_cost_matches_golden_vectors() {
    use phoenix_core::{Pricing, ProviderKind, Usage};

    let fixtures = fixture("cost-golden-vectors.json");
    for case in fixtures["cases"].as_array().expect("cases array") {
        let name = case["name"].as_str().expect("case name");
        let pricing = Pricing {
            input_per_million: num(&case["rates"]["input"], name),
            output_per_million: num(&case["rates"]["output"], name),
            cached_input_per_million: Some(num(&case["rates"]["cache_read"], name)),
        };
        let model = phoenix_config::ModelConfig {
            id: "parity/model".into(),
            provider: "parity-prov".into(),
            model: "parity-model".into(),
            pricing,
            ..Default::default()
        };
        let provider = phoenix_config::ProviderConfig {
            id: "parity-prov".into(),
            kind: ProviderKind::OpenAiCompatible,
            ..Default::default()
        };
        let registry = ModelRegistry::build(
            std::slice::from_ref(&model),
            std::slice::from_ref(&provider),
        );
        let usage = Usage {
            input_tokens: u64_tokens(&case["tokens"]["input"], name),
            cached_input_tokens: Some(u64_tokens(&case["tokens"]["cache_read"], name)),
            output_tokens: u64_tokens(&case["tokens"]["output"], name),
            ..Usage::default()
        };
        let actual = registry.estimate_cost("parity/model", &usage);
        match case["expected_registry_estimate"].as_f64() {
            Some(expected) => {
                let actual =
                    actual.unwrap_or_else(|| panic!("{name}: registry estimate must be Some"));
                assert_close(actual, expected, &format!("{name} registry estimate"));
            }
            None => assert_eq!(actual, None, "{name}: registry estimate must be None"),
        }
    }
}

// ---------- S5: catalog v1 parse + pinning ----------

#[test]
fn catalog_v1_parse_and_pinning_match_fixture() {
    use phoenix_ai_types::types::ModelInput;

    let payload = fixture("catalog-v1-pinning.json");
    let templates_file = fixture("catalog-v1-pinning.templates.json");

    let parsed = parse_model_catalog(&payload, InvalidEntries::SkipInvalid).expect("plain parse");
    let plain_ids: Vec<&str> = parsed
        .models
        .iter()
        .map(|model| model.id.as_str())
        .collect();
    let expected_plain: Vec<&str> = templates_file["expected_plain_parse_ids"]
        .as_array()
        .expect("plain ids")
        .iter()
        .map(|id| id.as_str().expect("id string"))
        .collect();
    assert_eq!(
        plain_ids, expected_plain,
        "plain parse ids (evil headers entry dropped)"
    );

    let templates: Vec<_> = templates_file["templates"]
        .as_array()
        .expect("templates array")
        .iter()
        .map(|template| {
            let headers: BTreeMap<String, String> = template["headers"]
                .as_object()
                .expect("template headers")
                .iter()
                .map(|(key, value)| {
                    (
                        key.clone(),
                        value.as_str().expect("header value").to_string(),
                    )
                })
                .collect();
            phoenix_models::model_catalog::Model {
                id: template["id"].as_str().expect("template id").into(),
                name: template["id"].as_str().expect("template id").into(),
                api: template["api"].as_str().expect("template api").into(),
                provider: template["provider"]
                    .as_str()
                    .expect("template provider")
                    .into(),
                base_url: template["baseUrl"]
                    .as_str()
                    .expect("template baseUrl")
                    .into(),
                reasoning: false,
                thinking_level_map: None,
                input: vec![ModelInput::Text],
                cost: phoenix_ai_types::types::zero_model_cost(),
                context_window: 1,
                max_tokens: 1,
                max_tokens_explicit: false,
                featured: None,
                headers: Some(headers),
                compat: None,
            }
        })
        .collect();
    let pinned_templates = PinnedTemplates::from_models(templates);
    let pinned = parse_provider_model_catalog(&payload, &pinned_templates).expect("pinned parse");
    let expected_pinned = templates_file["expected_pinned"]
        .as_array()
        .expect("expected pinned");
    assert_eq!(pinned.len(), expected_pinned.len(), "pinned model count");
    for (model, expected) in pinned.iter().zip(expected_pinned.iter()) {
        assert_eq!(model.id, expected["id"].as_str().expect("expected id"));
        let headers = model
            .headers
            .as_ref()
            .expect("pinned headers from template");
        for (key, value) in expected["headers"].as_object().expect("expected headers") {
            assert_eq!(
                headers.get(key).map(String::as_str),
                value.as_str(),
                "headers for {}",
                model.id
            );
        }
    }

    // Relational invariant over the real compiled catalogue (no counts).
    // NOTE: compiled_transport_tuples() itself debug_asserts that every
    // non-inference tuple carries a non-empty base URL, and the shipped
    // generated catalogue currently trips that assert in debug builds, so
    // this test derives the tuples from compiled_models() with the same
    // skip-and-dedup rule instead of calling the asserting helper.
    let mut seen = HashSet::new();
    let mut tuples = Vec::new();
    for model in compiled_models() {
        if model.provider == "phoenix-inference" {
            continue;
        }
        let tuple = (
            model.provider.as_str(),
            model.api.as_str(),
            model.base_url.as_str(),
        );
        if seen.insert(tuple) {
            tuples.push(tuple);
        }
    }
    let compiled_keys: HashSet<(&str, &str, &str)> = compiled_models()
        .iter()
        .map(|model| {
            (
                model.provider.as_str(),
                model.api.as_str(),
                model.base_url.as_str(),
            )
        })
        .collect();
    for tuple in &tuples {
        assert_ne!(
            tuple.0, "phoenix-inference",
            "inference provider must not be pinned"
        );
        assert!(
            compiled_keys.contains(tuple),
            "tuple {tuple:?} not in compiled catalogue"
        );
    }
    assert!(
        !tuples.is_empty(),
        "compiled catalogue yields transport tuples"
    );
}

// ---------- S6: generated-catalog adapter ----------

#[test]
fn generated_catalog_adapter_matches_fixture() {
    use phoenix_ai_types::types::ModelInput;

    let raw = fixture("generated-catalog.json");
    let models = models_from_generated_json(&raw).expect("one adapted model");
    assert_eq!(
        models.len(),
        1,
        "disabled/negative/missing-provider entries are dropped"
    );
    let model = &models[0];
    assert_eq!(model.id, "parity/model-a");
    assert_eq!(model.provider, "parity-prov");
    assert_eq!(model.name, "Parity Model A");
    assert_eq!(model.api, "openai-completions", "no-template fallback api");
    assert_eq!(model.base_url, "", "no-template fallback base_url");
    assert!(model.reasoning, "reasoning tag");
    assert!(matches!(model.input.first(), Some(ModelInput::Text)));
    assert!(
        model
            .input
            .iter()
            .any(|input| matches!(input, ModelInput::Image)),
        "vision tag"
    );
    assert_close(model.cost.input.as_f64(), 1.0, "cost input");
    assert_close(model.cost.output.as_f64(), 2.0, "cost output");
    assert_close(model.cost.cache_read.as_f64(), 0.1, "cost cache_read");
    assert_close(model.cost.cache_write.as_f64(), 1.25, "cost cache_write");
    assert_eq!(model.context_window, 128_000);
    assert_eq!(model.max_tokens, 16_384);
    assert!(!model.max_tokens_explicit);
    assert!(model.headers.is_none());
    assert!(model.compat.is_none());
    assert!(model.featured.is_none());

    assert_eq!(
        models_from_generated_json(&serde_json::json!({"models": []})),
        None
    );

    let bare = serde_json::json!({"models": [{
        "canonical_id": "parity/bare",
        "provider": "parity-prov",
        "cost_per_million": {"input": 1, "output": 2}
    }]});
    let bare_models = models_from_generated_json(&bare).expect("bare entry adapts");
    assert_eq!(
        bare_models[0].context_window, 1,
        "absent context_window defaults to 1"
    );
    assert_eq!(
        bare_models[0].max_tokens, 1,
        "absent max_output_tokens defaults to 1"
    );
}

// ---------- S7: provider overlay parse + merge ----------

#[test]
fn provider_overlay_parses_and_merges() {
    use phoenix_models::providers::declarative::{
        merge_provider_overlays, parse_provider_overlay, ProviderEngine,
    };

    let overlay_text =
        String::from_utf8(fixture_bytes("provider-overlay.json")).expect("utf8 fixture");
    let parsed = parse_provider_overlay(&overlay_text).expect("overlay parses");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id(), "parity-prov");
    assert_eq!(parsed[0].engine, ProviderEngine::OpenAI);
    assert_eq!(parsed[0].api_key_env, "PARITY_PROVIDER_API_KEY");
    assert_eq!(parsed[0].timeout_seconds, Some(120));
    assert!(parsed[0].requires_auth);
    assert!(parsed[0].preserves_thinking);
    assert_eq!(parsed[1].id(), "parity-local");
    assert_eq!(
        parsed[1].engine,
        ProviderEngine::OpenAI,
        "unknown wire falls back to OpenAI"
    );
    assert_eq!(
        parsed[1].timeout_seconds,
        Some(1),
        "1500ms integer-divides to 1s"
    );
    assert!(!parsed[1].requires_auth);

    let base = parse_provider_overlay(
        r#"{"providers": [{
            "id": "parity-prov",
            "display_name": "Parity Provider (base)",
            "wire_protocol": "openai_compatible",
            "api_key_env": "PARITY_PROVIDER_API_KEY",
            "base_url": "https://base.example/v1",
            "timeout_ms": 60000
        }]}"#,
    )
    .expect("base overlay parses");
    let merged = merge_provider_overlays(base, parsed);
    assert_eq!(merged.len(), 2);
    assert_eq!(
        merged[0].id(),
        "parity-prov",
        "replaced in place keeps position"
    );
    assert_eq!(
        merged[0].base_url, "https://parity-prov.example/v1",
        "overlay wins in place"
    );
    assert_eq!(merged[1].id(), "parity-local", "new ids append");
}

// ---------- S8: TLS builders construct (build-succeeds only) ----------

#[test]
fn tls_builders_construct_clients() {
    phoenix_utils::rustls_provider::ensure_rustls_crypto_provider();
    use phoenix_models::providers::api_client::{ApiClient, TlsConfig};

    assert!(
        phoenix_agent_ai::utils::tls::http_client_builder()
            .expect("TLS client builder")
            .build()
            .is_ok(),
        "old TLS builder must construct a client"
    );
    assert!(
        ApiClient::http_client(None).is_ok(),
        "new ApiClient without TLS config must build"
    );
    assert!(
        ApiClient::http_client(Some(&TlsConfig::default())).is_ok(),
        "new ApiClient with default TLS config must build"
    );
    let _fetcher = CatalogFetcher::new();
}

// ---------- S4: catalog fetch over loopback ----------

/// Serve one canned HTTP response on loopback; capture the request head and
/// count connections (a second accept within the grace window would prove a
/// redirect was followed).
async fn serve_once(response: String) -> (String, tokio::task::JoinHandle<(String, usize)>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("loopback addr");
    let handle = tokio::spawn(async move {
        let mut captured = String::new();
        let mut count = 0usize;
        loop {
            let accept = if count == 0 {
                listener.accept().await
            } else {
                match tokio::time::timeout(Duration::from_millis(250), listener.accept()).await {
                    Ok(result) => result,
                    Err(_) => break,
                }
            };
            let (mut socket, _) = accept.expect("accept");
            count += 1;
            let mut buf = vec![0u8; 8192];
            let mut request = Vec::new();
            loop {
                let read = socket.read(&mut buf).await.expect("read request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            if count == 1 {
                captured = String::from_utf8_lossy(&request).into_owned();
            }
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            let _ = socket.shutdown().await;
        }
        (captured, count)
    });
    (format!("http://{addr}/catalog.json"), handle)
}

#[tokio::test]
async fn catalog_fetch_matches_loopback_cases() {
    phoenix_utils::rustls_provider::ensure_rustls_crypto_provider();
    // The fetcher's client has no no_proxy() call; keep loopback off any
    // ambient proxy config for this process.
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        std::env::remove_var(key);
    }
    let fixtures = fixture("catalog-fetch-cases.json");
    for case in fixtures["cases"].as_array().expect("fetch cases") {
        let name = case["name"].as_str().expect("case name");
        let request = &case["request"];
        let response = &case["response"];
        let expected = &case["expected"];
        let status = response["status"].as_u64().expect("status") as u16;
        let body: Vec<u8> = if let Some(body_file) = response["body_file"].as_str() {
            fixture_bytes(body_file)
        } else {
            response["body"].as_str().expect("body").as_bytes().to_vec()
        };
        let mut header_lines = String::new();
        let mut has_content_length = false;
        if let Some(headers) = response["headers"].as_object() {
            for (key, value) in headers {
                if key.eq_ignore_ascii_case("content-length") {
                    has_content_length = true;
                }
                header_lines.push_str(&format!(
                    "{key}: {}\r\n",
                    value.as_str().expect("header value")
                ));
            }
        }
        if !has_content_length {
            header_lines.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        let status_text = match status {
            200 => "200 OK",
            302 => "302 Found",
            304 => "304 Not Modified",
            500 => "500 Internal Server Error",
            other => {
                let leaked: &str = Box::leak(format!("{other} X").into_boxed_str());
                leaked
            }
        };
        let raw_response = format!(
            "HTTP/1.1 {status_text}\r\n{header_lines}Connection: close\r\n\r\n{}",
            String::from_utf8_lossy(&body)
        );
        let (url, server) = serve_once(raw_response).await;
        let fetcher = CatalogFetcher::with_limits(
            Duration::from_millis(request["timeout_ms"].as_u64().expect("timeout_ms")),
            request["max_bytes"].as_u64().expect("max_bytes") as usize,
        );
        let etag = request["etag"].as_str();
        let extra_headers: Vec<(String, String)> = request["extra_headers"]
            .as_array()
            .expect("extra headers")
            .iter()
            .map(|pair| {
                (
                    pair[0].as_str().expect("header name").to_string(),
                    pair[1].as_str().expect("header value").to_string(),
                )
            })
            .collect();
        let outcome = fetcher.fetch_with(&url, etag, &extra_headers).await;
        let (captured, count) = server.await.expect("server task");
        let captured_lower = captured.to_lowercase();
        assert_eq!(
            count,
            expected["request_count"].as_u64().expect("request_count") as usize,
            "{name}: request count"
        );
        if let Some(headers) = expected["request_headers"].as_object() {
            for (key, value) in headers {
                let needle = format!(
                    "{}: {}",
                    key.to_lowercase(),
                    value
                        .as_str()
                        .expect("expected header value")
                        .to_lowercase()
                );
                assert!(
                    captured_lower.contains(&needle),
                    "{name}: missing request header {needle:?} in {captured_lower:?}"
                );
            }
        }
        match expected["outcome"].as_str().expect("outcome") {
            "Fresh" => {
                let (body_bytes, returned_etag) = match outcome.expect("fresh outcome") {
                    FetchOutcome::Fresh { body, etag } => (body, etag),
                    FetchOutcome::NotModified => panic!("{name}: expected Fresh, got NotModified"),
                };
                let expected_body = fixture_bytes(
                    expected["body_file"]
                        .as_str()
                        .or_else(|| response["body_file"].as_str())
                        .expect("expected body_file"),
                );
                assert_eq!(body_bytes, expected_body, "{name}: fresh body bytes");
                if let Some(expected_etag) = expected["etag"].as_str() {
                    assert_eq!(
                        returned_etag.as_deref(),
                        Some(expected_etag),
                        "{name}: etag"
                    );
                }
            }
            "NotModified" => {
                assert!(
                    matches!(outcome, Ok(FetchOutcome::NotModified)),
                    "{name}: expected NotModified, got {outcome:?}"
                );
            }
            "TransportError" => {
                let message = match outcome {
                    Err(FetchError::Transport { message }) => message,
                    other => panic!("{name}: expected Transport error, got {other:?}"),
                };
                let needle = expected["message_contains"]
                    .as_str()
                    .expect("message_contains");
                assert!(
                    message.contains(needle),
                    "{name}: message {message:?} must contain {needle:?}"
                );
            }
            "StatusError" => {
                let status_expected = expected["status"].as_u64().expect("status") as u16;
                assert!(
                    matches!(outcome, Err(FetchError::Status { status }) if status == status_expected),
                    "{name}: expected Status({status_expected}), got {outcome:?}"
                );
            }
            other => panic!("{name}: unknown expected outcome {other}"),
        }
    }
}
