// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent-types\src\slash_commands.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn registry_resolves_aliases() {
        let registry = SlashCommandRegistry::builtin();
        assert_eq!(registry.resolve_name("clear"), Some("new"));
        assert_eq!(registry.resolve_name("thinking"), Some("effort"));
        assert_eq!(registry.resolve_name("usage"), Some("context"));
        assert_eq!(registry.resolve_name("rename"), Some("name"));
        assert_eq!(registry.resolve_name("side"), Some("btw"));
        assert!(registry.is_builtin("model"));
        assert!(!registry.is_builtin("nope"));
        // /clear remains the no-argument alias.
        assert!(!registry.takes_argument("clear"));
        assert!(registry.takes_argument("new"));
    }

    #[test]
    fn cached_registry_matches_owned_registry() {
        let owned = SlashCommandRegistry::builtin();
        let cached = SlashCommandRegistry::builtin_cached();
        assert!(std::ptr::eq(cached, SlashCommandRegistry::builtin_cached()));
        assert_eq!(cached.all(), owned.all());
        assert_eq!(
            cached.suggestion_candidates(),
            owned.suggestion_candidates()
        );
        for name in owned.suggestion_candidates().into_iter().chain(["unknown"]) {
            assert_eq!(cached.resolve_name(name), owned.resolve_name(name));
            assert_eq!(cached.get(name), owned.get(name));
            assert_eq!(cached.is_builtin(name), owned.is_builtin(name));
            assert_eq!(cached.takes_argument(name), owned.takes_argument(name));
            let input = format!("/{name} -- example");
            assert_eq!(cached.parse(&input), owned.parse(&input));
        }
