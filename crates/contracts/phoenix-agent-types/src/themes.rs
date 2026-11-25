pub const BUILTIN_THEME_NAMES: [&str; 3] = ["phoenix", "dark", "light"];

pub const PHOENIX_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/prime.json");
pub const DARK_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/dark.json");
pub const LIGHT_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/light.json");

/// Deprecated alias kept so downstream crates using the old constant still build.
pub const PRIME_THEME_JSON: &str = PHOENIX_THEME_JSON;

#[must_use]
pub fn builtin_theme_json(name: &str) -> Option<&'static str> {
    match name {
        // "prime" is a deprecated alias: saved configs using it must keep loading.
        "phoenix" | "prime" => Some(PHOENIX_THEME_JSON),
        "dark" => Some(DARK_THEME_JSON),
        "light" => Some(LIGHT_THEME_JSON),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_theme_files_parse_and_match_their_names() {
        for name in BUILTIN_THEME_NAMES {
            let raw = builtin_theme_json(name).unwrap();
            let value: serde_json::Value = serde_json::from_str(raw).expect("valid JSON");
            // The bundled catalog file retains its legacy "prime" name on disk.
            let expected = if name == "phoenix" { "prime" } else { name };
            assert_eq!(value["name"], expected);
            assert!(value["colors"].is_object(), "{name} has colors");
        }
    }

    #[test]
    fn legacy_prime_theme_key_is_still_accepted() {
        assert_eq!(
            builtin_theme_json("prime"),
            builtin_theme_json("phoenix"),
            "the deprecated theme key must resolve to the same catalog"
        );
        assert_eq!(PRIME_THEME_JSON, PHOENIX_THEME_JSON);
    }
}
