// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-web\src\robots.rs
// original inline module name: tests

    use super::*;

    const SAMPLE: &str = r#"
# a comment
User-agent: *
Disallow: /private
Allow: /private/public
Crawl-delay: 5

User-agent: Phoenix
Disallow: /nope

User-agent: PhoenixBot
Disallow: /other
Crawl-delay: 1

Sitemap: https://example.com/sitemap.xml
"#;

    #[test]
    fn a_group_is_selected() {
        let robots = Robots::parse(SAMPLE, "Phoenix");
        assert_eq!(
            robots.group_for("Phoenix").map(|group| group.rules.len()),
            Some(1)
        );
        assert_eq!(
            robots
                .group_for("PhoenixBot")
                .map(|group| group.crawl_delay),
            Some(Some(1))
        );
    }

    #[test]
    fn the_longest_rule_wins() {
        let robots = Robots::parse(SAMPLE, "Other");
        assert!(robots.is_allowed("/private/public/page", "Other"));
        assert!(!robots.is_allowed("/private/secret", "Other"));
        assert!(robots.is_allowed("/open", "Other"));
    }

    #[test]
    fn a_named_agent_overrides_the_wildcard() {
        let robots = Robots::parse(SAMPLE, "Phoenix");
        assert!(!robots.is_allowed("/nope", "Phoenix"));
        assert!(robots.is_allowed("/private/x", "Phoenix"));
    }

    #[test]
    fn a_wildcard_pattern_matches() {
        let robots = Robots::parse("User-agent: *\nDisallow: /*.pdf", "Any");
        assert!(!robots.is_allowed("/docs/a.pdf", "Any"));
        assert!(robots.is_allowed("/docs/a.txt", "Any"));
    }

    #[test]
    fn an_anchored_pattern_matches_the_end() {
        let robots = Robots::parse("User-agent: *\nDisallow: /page$", "Any");
        assert!(!robots.is_allowed("/page", "Any"));
        assert!(robots.is_allowed("/page/more", "Any"));
    }

    #[test]
    fn a_sitemap_is_found() {
        let robots = Robots::parse(SAMPLE, "Any");
        assert_eq!(
            robots.sitemap_urls(),
            vec!["https://example.com/sitemap.xml".to_string()]
        );
    }

    #[test]
    fn a_file_without_rules_allows_everything() {
        let robots = Robots::parse("", "Any");
        assert!(robots.is_allowed("/anything", "Any"));
    }
