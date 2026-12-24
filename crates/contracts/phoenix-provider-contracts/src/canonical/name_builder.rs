use regex::Regex;
use std::sync::LazyLock;

static NORMALIZE_VERSION_RE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"-(\d)-(\d)(-|@|$)").ok());

static STRIP_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"-latest$",
        r"-\d{8}$",
        r"@\d{8}$",
        r"-\d{4}$",
        r"-\d{4}-\d{2}-\d{2}$",
        r"-bedrock$",
    ]
    .into_iter()
    .filter_map(|pattern| Regex::new(pattern).ok())
    .collect()
});

static CLAUDE_PATTERNS: LazyLock<Vec<(Regex, Regex, &'static str)>> = LazyLock::new(|| {
    ["sonnet", "opus", "haiku", "fable"]
        .into_iter()
        .filter_map(|size| {
            Some((
                Regex::new(&format!("claude-([0-9.-]+)-{size}")).ok()?,
                Regex::new(&format!("claude-{size}-([0-9.-]+)")).ok()?,
                size,
            ))
        })
        .collect()
});

#[must_use]
pub fn canonical_name(provider: &str, model: &str) -> String {
    let model_base = strip_version_suffix(model);
    format!("{provider}/{model_base}")
}

pub(crate) fn is_meta_provider(provider: &str) -> bool {
    matches!(
        provider,
        "databricks" | "databricks_v2" | "tetrate" | "bedrock" | "azure" | "azure_foundry"
    )
}

#[must_use]
pub fn map_provider_name(provider: &str) -> &str {
    match provider {
        "xai" | "xai_oauth" => "x-ai",
        "azure_openai" | "azure_foundry" => "azure",
        "aws_bedrock" => "amazon-bedrock",
        "gcp_vertex_ai" => "google-vertex",
        "gemini_oauth" => "google",
        "chatgpt_codex" => "openai",
        "databricks_v2" => "databricks",
        "zhipu" => "zhipuai",
        "moonshot" => "moonshotai",
        "together" => "togetherai",
        "novita" => "novita-ai",
        "opencode_go" => "opencode-go",
        "opencode_zen" => "opencode",
        "ollama_cloud" => "ollama-cloud",
        "kimi_code" => "kimi-code-plan-cn",
        "muse_code" => "meta",
        _ => provider,
    }
}

#[must_use]
pub fn strip_openrouter_variant(model: &str) -> Option<&str> {
    let (base, tag) = model.rsplit_once(':')?;
    (!tag.is_empty() && tag.bytes().all(|byte| byte.is_ascii_lowercase())).then_some(base)
}

#[must_use]
pub fn map_to_canonical_model(
    provider: &str,
    model: &str,
    registry: &super::CanonicalModelRegistry,
) -> Option<String> {
    let registry_provider = map_provider_name(provider);

    if provider == "gcp_vertex_ai" {
        let normalized_model = strip_version_suffix(model);
        if let Some(canonical) = registry.get(registry_provider, &normalized_model) {
            return Some(canonical.id.clone());
        }
        if let Some(canonical) = registry.get(registry_provider, model) {
            return Some(canonical.id.clone());
        }
        if model.starts_with("gemini-") {
            return None;
        }
    }

    if !is_meta_provider(provider) && provider != "gcp_vertex_ai" {
        let normalized_model = strip_version_suffix(model);
        if let Some(canonical) = registry.get(registry_provider, &normalized_model) {
            return Some(canonical.id.clone());
        }
        if let Some(canonical) = registry.get(registry_provider, model) {
            return Some(canonical.id.clone());
        }
    }

    let model_stripped = strip_common_prefixes(model);

    if let Some(swapped) = swap_claude_word_order(&model_stripped) {
        if let Some(inferred_provider) = infer_provider_from_model(&swapped) {
            let normalized = strip_version_suffix(&swapped);
            if let Some(canonical) = registry.get(inferred_provider, &normalized) {
                return Some(canonical.id.clone());
            }
        }
    }

    if let Some(inferred_provider) = infer_provider_from_model(&model_stripped) {
        let normalized = strip_version_suffix(&model_stripped);
        if let Some(canonical) = registry.get(inferred_provider, &normalized) {
            return Some(canonical.id.clone());
        }
    }

    if let Some(inferred_provider) = infer_provider_from_model(model) {
        let normalized = strip_version_suffix(model);
        if let Some(canonical) = registry.get(inferred_provider, &normalized) {
            return Some(canonical.id.clone());
        }
    }

    if let Some((extracted_provider, extracted_model)) = extract_provider_prefix(&model_stripped) {
        let normalized = strip_version_suffix(extracted_model);
        if let Some(canonical) = registry.get(extracted_provider, &normalized) {
            return Some(canonical.id.clone());
        }
    }

    if is_meta_provider(provider) {
        let normalized_model = strip_version_suffix(model);
        let lowercased_model = normalized_model.to_ascii_lowercase();
        for key in [model, normalized_model.as_str(), lowercased_model.as_str()] {
            if let Some(canonical) = registry.get(registry_provider, key) {
                return Some(canonical.id.clone());
            }
        }
    }

    None
}

fn swap_claude_word_order(model: &str) -> Option<String> {
    if !model.starts_with("claude-") {
        return None;
    }

    for (forward_re, reverse_re, size) in CLAUDE_PATTERNS.iter() {
        if let Some(captures) = forward_re.captures(model) {
            let version = &captures[1];
            return Some(format!("claude-{size}-{version}"));
        }

        if let Some(captures) = reverse_re.captures(model) {
            let version = &captures[1];
            return Some(format!("claude-{version}-{size}"));
        }
    }

    None
}

fn infer_provider_from_model(model: &str) -> Option<&'static str> {
    let model_lower = model.to_lowercase();

    if model_lower.contains("claude") {
        return Some("anthropic");
    }

    if model_lower.starts_with("gpt-")
        || model_lower.starts_with("o1")
        || model_lower.starts_with("o3")
        || model_lower.starts_with("o4")
        || model_lower.starts_with("chatgpt-")
    {
        return Some("openai");
    }

    if model_lower.starts_with("gemini-") || model_lower.starts_with("gemma-") {
        return Some("google");
    }

    if model_lower.contains("llama") {
        return Some("meta-llama");
    }

    if model_lower.starts_with("mistral")
        || model_lower.starts_with("mixtral")
        || model_lower.starts_with("codestral")
        || model_lower.starts_with("ministral")
        || model_lower.starts_with("pixtral")
        || model_lower.starts_with("devstral")
        || model_lower.starts_with("voxtral")
    {
        return Some("mistralai");
    }

    if model_lower.contains("deepseek") {
        return Some("deepseek");
    }

    if model_lower.contains("qwen") {
        return Some("qwen");
    }

    if model_lower.contains("grok") {
        return Some("x-ai");
    }

    if model_lower.contains("jamba") {
        return Some("ai21");
    }

    if model_lower.contains("command") {
        return Some("cohere");
    }

    if model_lower.starts_with("glm-") {
        return Some("zhipuai");
    }

    None
}

fn strip_common_prefixes(model: &str) -> String {
    let model_patterns = [
        "claude-",
        "gpt-",
        "gemini-",
        "gemma-",
        "o1-",
        "o1",
        "o3-",
        "o3",
        "o4-",
        "llama-",
        "mistral-",
        "mixtral-",
        "chatgpt-",
        "deepseek-",
        "qwen-",
        "grok-",
        "jamba-",
        "command-",
        "codestral",
        "ministral-",
        "pixtral-",
        "devstral-",
        "glm-",
    ];

    let mut earliest_pos = None;

    for pattern in &model_patterns {
        if let Some(pos) = model.to_lowercase().find(pattern) {
            if earliest_pos.is_none_or(|earliest| pos < earliest) {
                earliest_pos = Some(pos);
            }
        }
    }

    if let Some(pos) = earliest_pos {
        return model.get(pos..).unwrap_or(model).to_string();
    }

    model.to_string()
}

fn extract_provider_prefix(model: &str) -> Option<(&'static str, &str)> {
    let known_providers = [
        "anthropic",
        "openai",
        "google",
        "meta-llama",
        "mistralai",
        "cohere",
        "ai21",
        "amazon",
        "deepseek",
        "qwen",
        "x-ai",
        "nvidia",
        "microsoft",
        "perplexity",
    ];

    for provider in &known_providers {
        let prefix = format!("{provider}-");
        if model.starts_with(&prefix) {
            if let Some(model_part) = model.strip_prefix(&prefix) {
                return Some((provider, model_part));
            }
        }
    }

    None
}

pub fn strip_version_suffix(model: &str) -> String {
    let mut result = NORMALIZE_VERSION_RE.as_ref().map_or_else(
        || model.to_string(),
        |re| re.replace_all(model, "-$1.$2$3").to_string(),
    );

    let mut changed = true;
    while changed {
        let before = result.clone();
        for pattern in STRIP_PATTERNS.iter() {
            result = pattern.replace(&result, "").to_string();
        }
        changed = result != before;
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(
        r: &super::super::CanonicalModelRegistry,
        provider: &str,
        model: &str,
        expected: &str,
    ) {
        assert_eq!(
            map_to_canonical_model(provider, model, r),
            Some(expected.to_string()),
            "{provider}/{model}"
        );
    }

    #[test]
    fn test_map_to_canonical_model() {
        let r = super::super::CanonicalModelRegistry::bundled().unwrap();

        check(
            &r,
            "anthropic",
            "claude-sonnet-4-5-20250929",
            "anthropic/claude-sonnet-4.5",
        );
        check(&r, "openai", "gpt-4o-latest", "openai/gpt-4o");
        check(&r, "xai_oauth", "grok-4.5", "x-ai/grok-4.5");
        check(&r, "openai", "gpt-4-turbo-2024-04-09", "openai/gpt-4-turbo");
        check(&r, "chatgpt_codex", "gpt-5.6-sol", "openai/gpt-5.6-sol");
        check(&r, "opencode_go", "kimi-k3", "opencode-go/kimi-k3");
        check(&r, "opencode_zen", "kimi-k3", "opencode/kimi-k3");

        check(
            &r,
            "openrouter",
            "anthropic/claude-sonnet-4.5",
            "openrouter/anthropic/claude-sonnet-4.5",
        );

        check(
            &r,
            "databricks",
            "claude-sonnet-4-5",
            "anthropic/claude-sonnet-4.5",
        );
        check(
            &r,
            "databricks",
            "claude-sonnet-4-5-20250929",
            "anthropic/claude-sonnet-4.5",
        );
        check(
            &r,
            "databricks",
            "claude-sonnet-4-5-latest",
            "anthropic/claude-sonnet-4.5",
        );

        check(
            &r,
            "databricks",
            "claude-sonnet-4-5",
            "anthropic/claude-sonnet-4.5",
        );

        check(
            &r,
            "databricks",
            "raml-claude-opus-4-5",
            "anthropic/claude-opus-4.5",
        );

        check(
            &r,
            "databricks",
            "claude-sonnet-4-5-bedrock",
            "anthropic/claude-sonnet-4.5",
        );
        check(
            &r,
            "databricks",
            "phoenix-claude-sonnet-4-5-bedrock",
            "anthropic/claude-sonnet-4.5",
        );
        check(
            &r,
            "bedrock",
            "claude-sonnet-4-5",
            "anthropic/claude-sonnet-4.5",
        );
        check(
            &r,
            "aws_bedrock",
            "global.anthropic.claude-sonnet-5",
            "amazon-bedrock/global.anthropic.claude-sonnet-5",
        );
        check(
            &r,
            "anthropic",
            "claude-sonnet-5",
            "anthropic/claude-sonnet-5",
        );

        check(&r, "databricks", "gpt-4o", "openai/gpt-4o");
        check(&r, "databricks", "gpt-4o-2024-11-20", "openai/gpt-4o");
        check(&r, "databricks", "gpt-4o-latest", "openai/gpt-4o");
        check(&r, "databricks", "kphoenix-gpt-4o", "openai/gpt-4o");
        check(&r, "azure", "gpt-4o", "openai/gpt-4o");
        check(&r, "azure_foundry", "gpt-4o", "openai/gpt-4o");
        check(&r, "azure_foundry", "Phi-4", "azure/phi-4");

        check(&r, "databricks", "phoenix-o1", "openai/o1");
        check(&r, "databricks", "kphoenix-o3", "openai/o3");
        check(
            &r,
            "databricks",
            "headless-phoenix-o3-mini",
            "openai/o3-mini",
        );

        check(
            &r,
            "databricks",
            "gemini-2-5-flash",
            "google/gemini-2.5-flash",
        );

        check(
            &r,
            "databricks",
            "meta-llama-3-3-70b-instruct",
            "meta-llama/llama-3.3-70b-instruct",
        );

        check(&r, "databricks", "codestral", "mistralai/codestral");
        check(&r, "databricks", "ministral-3b", "mistralai/ministral-3b");

        check(
            &r,
            "databricks",
            "databricks-deepseek-v4-flash",
            "deepseek/deepseek-v4-flash",
        );
        check(
            &r,
            "databricks",
            "deepseek-v4-pro",
            "deepseek/deepseek-v4-pro",
        );

        check(&r, "databricks", "grok-4.3", "x-ai/grok-4.3");
        check(&r, "databricks", "databricks-grok-4.3", "x-ai/grok-4.3");
        check(&r, "databricks", "kphoenix-grok-4.3", "x-ai/grok-4.3");

        check(
            &r,
            "databricks",
            "command-r-plus-08-2024",
            "cohere/command-r-plus-08",
        );
        check(
            &r,
            "databricks",
            "phoenix-command-r-08-2024",
            "cohere/command-r-08",
        );

        check(
            &r,
            "databricks",
            "anthropic-claude-sonnet-4-5",
            "anthropic/claude-sonnet-4.5",
        );
        check(&r, "databricks", "openai-gpt-4o", "openai/gpt-4o");
        check(
            &r,
            "databricks",
            "google-gemini-2-5-flash",
            "google/gemini-2.5-flash",
        );
        check(
            &r,
            "databricks",
            "mistralai-codestral",
            "mistralai/codestral",
        );
        check(
            &r,
            "databricks",
            "deepseek-deepseek-v4-flash",
            "deepseek/deepseek-v4-flash",
        );
        check(&r, "databricks", "x-ai-grok-4.3", "x-ai/grok-4.3");

        check(&r, "zhipu", "glm-4.7", "zhipuai/glm-4.7");
        check(&r, "zhipu", "glm-5", "zhipuai/glm-5");

        check(
            &r,
            "kimi_code",
            "kimi-for-coding",
            "kimi-code-plan-cn/kimi-for-coding",
        );
        check(
            &r,
            "kimi_code",
            "kimi-for-coding-highspeed",
            "kimi-code-plan-cn/kimi-for-coding-highspeed",
        );
        check(&r, "kimi_code", "k3", "kimi-code-plan-cn/k3");

        check(
            &r,
            "gcp_vertex_ai",
            "gemini-2.5-flash",
            "google-vertex/gemini-2.5-flash",
        );
        check(
            &r,
            "gcp_vertex_ai",
            "gemini-2.5-pro",
            "google-vertex/gemini-2.5-pro",
        );
        check(
            &r,
            "gcp_vertex_ai",
            "claude-sonnet-4@20250514",
            "google-vertex/claude-sonnet-4",
        );
        check(
            &r,
            "gcp_vertex_ai",
            "claude-sonnet-4-5@20250929",
            "google-vertex/claude-sonnet-4.5",
        );
        check(
            &r,
            "gcp_vertex_ai",
            "claude-opus-4-5@20251101",
            "google-vertex/claude-opus-4.5",
        );
        check(
            &r,
            "gcp_vertex_ai",
            "claude-haiku-4-5@20251001",
            "google-vertex/claude-haiku-4.5",
        );
    }

    #[test]
    fn test_databricks_native_open_weight_ids_resolve() {
        let r = super::super::CanonicalModelRegistry::bundled().unwrap();

        check(
            &r,
            "databricks_v2",
            "databricks-gpt-oss-120b",
            "databricks/databricks-gpt-oss-120b",
        );
        check(
            &r,
            "databricks_v2",
            "databricks-gpt-oss-20b",
            "databricks/databricks-gpt-oss-20b",
        );
        check(
            &r,
            "databricks",
            "databricks-gpt-oss-120b",
            "databricks/databricks-gpt-oss-120b",
        );

        check(
            &r,
            "databricks",
            "databricks-claude-opus-4-7",
            "anthropic/claude-opus-4.7",
        );
    }
}
