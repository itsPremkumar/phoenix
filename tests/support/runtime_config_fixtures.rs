// Shared TOML inputs for CLI runtime-config boot and phoenix-config watch tests.
pub(super) const DEFAULT_MODEL: &str = "p/m";

pub(super) const MODELS: &str = r#"
schema_version = 1

[aliases]
a = "p/m"
b = "p/m"

[[models]]
canonical_id = "p/m"
provider = "p"
upstream_name = "m"
display_name = "M"
context_window = 1
max_output_tokens = 1

[models.cost_per_million]
input = 0.0
output = 0.0
"#;

pub(super) const PROVIDERS: &str = r#"
schema_version = 1

[[providers]]
id = "p"
base_url = "https://example.invalid/v1"
"#;

pub(super) fn operator(default_model: &str) -> String {
    format!(
        r#"
schema_version = 1
profile = "default"

[defaults]
default_provider = "p"

[profiles.default]
default_model = "{default_model}"
"#
    )
}
