// extracted from crates\phoenix-terminal-workspace\src\color_support.rs
// original inline module name: fragile_glyph_tests

    use super::*;

    /// Pure environment lookup for the tests below: `vars` maps a variable
    /// name to the value the test wants it to have (`None` = unset). Nothing
    /// mutates the process environment.
    fn temp_env_scope(
        vars: &[(&str, Option<&str>)],
        body: impl FnOnce(&dyn Fn(&str) -> Option<String>),
    ) {
        let lookup = |key: &str| {
            vars.iter()
                .find(|(name, _)| *name == key)
                .and_then(|(_, value)| *value)
                .map(str::to_owned)
        };
        body(&lookup);
    }
