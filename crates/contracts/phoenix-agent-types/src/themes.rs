pub const BUILTIN_THEME_NAMES: [&str; 3] = ["phoenix", "dark", "light"];

pub const PHOENIX_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/phoenix.json");
pub const DARK_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/dark.json");
pub const LIGHT_THEME_JSON: &str = include_str!("../../../../config/catalogs/themes/light.json");

#[must_use]
pub fn builtin_theme_json(name: &str) -> Option<&'static str> {
    match name {
        "phoenix" => Some(PHOENIX_THEME_JSON),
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
            assert!(value["name"].is_string(), "{name} has a name");
            assert!(value["colors"].is_object(), "{name} has colors");
        }
    }
}
