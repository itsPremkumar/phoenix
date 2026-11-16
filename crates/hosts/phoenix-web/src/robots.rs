use std::collections::HashMap;
use std::time::Duration;

use crate::http::WebClient;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub allow: bool,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Group {
    pub rules: Vec<Rule>,
    pub crawl_delay: Option<u64>,
    pub sitemaps: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Robots {
    groups: HashMap<String, Group>,
    pub sitemaps: Vec<String>,
}

impl Robots {
    pub fn parse(text: &str, user_agent: &str) -> Self {
        let mut robots = Robots::default();
        let mut agents: Vec<String> = Vec::new();
        let mut last_was_agent = false;
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "user-agent" => {
                    if !last_was_agent {
                        agents.clear();
                    }
                    let agent = value.to_ascii_lowercase();
                    if !agents.iter().any(|existing| *existing == agent) {
                        agents.push(agent.clone());
                    }
                    robots.groups.entry(agent).or_default();
                    last_was_agent = true;
                }
                "allow" | "disallow" => {
                    if agents.is_empty() {
                        continue;
                    }
                    let rule = Rule {
                        allow: key == "allow",
                        path: value.to_string(),
                    };
                    for agent in &agents {
                        robots
                            .groups
                            .entry(agent.clone())
                            .or_default()
                            .rules
                            .push(rule.clone());
                    }
                    last_was_agent = false;
                }
                "crawl-delay" => {
                    let seconds = value.parse::<f64>().ok();
                    for agent in &agents {
                        let group = robots.groups.entry(agent.clone()).or_default();
                        group.crawl_delay = seconds.map(|value| value.round() as u64);
                    }
                    last_was_agent = false;
                }
                "sitemap" => {
                    if !value.is_empty() {
                        robots.sitemaps.push(value.to_string());
                    }
                }
                _ => {}
            }
        }
        let _ = user_agent;
        robots
    }

    pub fn group_for(&self, user_agent: &str) -> Option<&Group> {
        let agent = user_agent.to_ascii_lowercase();
        if let Some(group) = self.groups.get(&agent) {
            return Some(group);
        }
        let mut best: Option<(usize, &Group)> = None;
        for (name, group) in &self.groups {
            if name == "*" {
                continue;
            }
            if agent.contains(name) && name.len() > best.map(|(len, _)| len).unwrap_or(0) {
                best = Some((name.len(), group));
            }
        }
        if let Some((_, group)) = best {
            return Some(group);
        }
        self.groups.get("*")
    }

    pub fn is_allowed(&self, path: &str, user_agent: &str) -> bool {
        let Some(group) = self.group_for(user_agent) else {
            return true;
        };
        let mut best: Option<(bool, usize)> = None;
        for rule in &group.rules {
            if rule.path.is_empty() {
                continue;
            }
            if !matches_path(&rule.path, path) {
                continue;
            }
            let length = rule.path.len();
            let better = match best {
                None => true,
                Some((best_allow, best_length)) => {
                    length > best_length || (length == best_length && rule.allow && !best_allow)
                }
            };
            if better {
                best = Some((rule.allow, length));
            }
        }
        match best {
            Some((allow, _)) => allow,
            None => true,
        }
    }

    pub fn crawl_delay(&self, user_agent: &str) -> Option<Duration> {
        self.group_for(user_agent)
            .and_then(|group| group.crawl_delay)
            .map(Duration::from_secs)
    }

    pub fn sitemap_urls(&self) -> Vec<String> {
        let mut out: Vec<String> = self.sitemaps.clone();
        for group in self.groups.values() {
            for sitemap in &group.sitemaps {
                if !out.contains(sitemap) {
                    out.push(sitemap.clone());
                }
            }
        }
        out
    }
}

fn matches_path(pattern: &str, path: &str) -> bool {
    let anchored = pattern.ends_with('$');
    let pattern = pattern.trim_end_matches('$');
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        if anchored {
            return path == pattern;
        }
        return path == pattern || path.starts_with(pattern);
    }
    let mut cursor = 0usize;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if index == 0 {
            if !path[cursor..].starts_with(part) {
                return false;
            }
            cursor += part.len();
            continue;
        }
        if index == parts.len() - 1 {
            if anchored {
                if !path[cursor..].ends_with(part) {
                    return false;
                }
            } else if !path[cursor..].contains(part) {
                return false;
            }
            continue;
        }
        match path[cursor..].find(part) {
            Some(position) => cursor += position + part.len(),
            None => return false,
        }
    }
    true
}

pub async fn fetch_robots(client: &WebClient, base_url: &str, user_agent: &str) -> Robots {
    let Ok(parsed) = url::Url::parse(base_url) else {
        return Robots::default();
    };
    let Some(host) = parsed.host_str() else {
        return Robots::default();
    };
    let scheme = parsed.scheme();
    let robots_url = format!("{scheme}://{host}/robots.txt");
    match client.get(&robots_url).await {
        Ok(response) if response.status < 400 => Robots::parse(&response.text(), user_agent),
        _ => Robots::default(),
    }
}

#[cfg(test)]
mod tests {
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
}
