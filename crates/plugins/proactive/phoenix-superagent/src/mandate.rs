use serde::{Deserialize, Serialize};

pub use crate::gate::Basis;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Strength {
    Explicit,
    #[default]
    Inferred,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct PathSpec {
    #[serde(default)]
    pub glob: String,
    #[serde(default)]
    pub write: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct HostSpec {
    #[serde(default)]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Capabilities {
    #[serde(default)]
    pub fs: Vec<PathSpec>,
    #[serde(default)]
    pub net: Vec<HostSpec>,
    #[serde(default)]
    pub shell_allow: Vec<String>,
    #[serde(default)]
    pub shell_block: Vec<String>,
    #[serde(default)]
    pub scm_open_pr: bool,
    #[serde(default)]
    pub scm_comment: bool,
    #[serde(default)]
    pub scm_merge: bool,
    #[serde(default)]
    pub merge_requires_approval: bool,
    #[serde(default)]
    pub secret_refs: Vec<String>,
    #[serde(default)]
    pub max_turns: u32,
    #[serde(default)]
    pub max_wall_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_cap: Option<u64>,
    #[serde(default)]
    pub delegation: DelegationGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct DelegationGrant {
    #[serde(default)]
    pub max_children: u16,
    #[serde(default)]
    pub max_depth: u8,
    #[serde(default)]
    pub bots: Vec<String>,
    #[serde(default)]
    pub swarm: bool,
    #[serde(default)]
    pub council: bool,
}

impl DelegationGrant {
    pub fn enabled(&self) -> bool {
        self.max_children > 0 && self.max_depth > 0 && !self.bots.is_empty()
    }

    pub fn clamp(proposed: Self, maximum: &Self) -> Self {
        Self {
            max_children: proposed.max_children.min(maximum.max_children).min(16),
            max_depth: proposed.max_depth.min(maximum.max_depth).min(5),
            bots: proposed
                .bots
                .into_iter()
                .filter(|bot| maximum.bots.contains(bot))
                .collect(),
            swarm: proposed.swarm && maximum.swarm,
            council: proposed.council && maximum.council,
        }
    }
}

impl Capabilities {
    pub fn clamp(proposed: Capabilities, max: &Capabilities) -> Capabilities {
        let fs = proposed
            .fs
            .into_iter()
            .filter_map(|path| clamp_path(path, &max.fs))
            .collect();
        let net = proposed
            .net
            .into_iter()
            .filter(|host| host_covered(host, &max.net))
            .collect();
        let shell_allow = proposed
            .shell_allow
            .into_iter()
            .filter(|command| max.shell_allow.iter().any(|allowed| allowed == command))
            .collect();
        let mut shell_block = proposed.shell_block;
        for blocked in &max.shell_block {
            if !shell_block.contains(blocked) {
                shell_block.push(blocked.clone());
            }
        }
        let secret_refs = proposed
            .secret_refs
            .into_iter()
            .filter(|name| max.secret_refs.iter().any(|allowed| allowed == name))
            .collect();
        let spend_cap = match (proposed.spend_cap, max.spend_cap) {
            (Some(p), Some(m)) => Some(p.min(m)),
            (Some(p), None) => Some(p),
            (None, Some(m)) => Some(m),
            (None, None) => None,
        };
        Capabilities {
            fs,
            net,
            shell_allow,
            shell_block,
            scm_open_pr: proposed.scm_open_pr && max.scm_open_pr,
            scm_comment: proposed.scm_comment && max.scm_comment,
            scm_merge: proposed.scm_merge && max.scm_merge,
            merge_requires_approval: proposed.merge_requires_approval
                || max.merge_requires_approval,
            secret_refs,
            max_turns: finite_min_u64(proposed.max_turns.into(), max.max_turns.into()) as u32,
            max_wall_ms: finite_min_u64(proposed.max_wall_ms, max.max_wall_ms),
            spend_cap,
            delegation: DelegationGrant::clamp(proposed.delegation, &max.delegation),
        }
    }
}

fn finite_min_u64(a: u64, b: u64) -> u64 {
    match (a, b) {
        (0, b) => b,
        (a, 0) => a,
        (a, b) => a.min(b),
    }
}

fn glob_covers(max_glob: &str, proposed_glob: &str) -> bool {
    let valid = |glob: &str| {
        !glob.is_empty()
            && !glob.starts_with('/')
            && !glob.contains(['\\', ':'])
            && !glob.chars().any(char::is_control)
            && !glob
                .split('/')
                .any(|p| p == ".." || p == "." || p.is_empty())
    };
    if !valid(max_glob) || !valid(proposed_glob) {
        return false;
    }
    if max_glob == proposed_glob {
        return true;
    }
    let proposed: Vec<_> = proposed_glob.split('/').collect();
    if !proposed_glob.contains('*') {
        return crate::enforce::glob_matches(max_glob, &proposed);
    }
    let maximum: Vec<_> = max_glob.split('/').collect();
    for (index, segment) in maximum.iter().enumerate() {
        if *segment == "**" {
            return index == maximum.len() - 1;
        }
        let Some(candidate) = proposed.get(index) else {
            return false;
        };
        if *candidate == "**" {
            return false;
        }
        if segment == candidate || *segment == "*" {
            continue;
        }
        if candidate.contains('*') || !crate::enforce::glob_matches(segment, &[*candidate]) {
            return false;
        }
    }
    maximum.len() == proposed.len()
}

fn clamp_path(proposed: PathSpec, max: &[PathSpec]) -> Option<PathSpec> {
    let mut covered = false;
    let mut policy_allows_write = false;
    for policy in max {
        if glob_covers(&policy.glob, &proposed.glob) {
            covered = true;
            policy_allows_write |= policy.write;
        }
    }
    if !covered {
        return None;
    }
    Some(PathSpec {
        glob: proposed.glob,
        write: proposed.write && policy_allows_write,
    })
}

fn host_covered(proposed: &HostSpec, max: &[HostSpec]) -> bool {
    max.iter().any(|policy| {
        policy
            .host
            .trim()
            .eq_ignore_ascii_case(proposed.host.trim())
            && match (proposed.port, policy.port) {
                (_, None) => true,
                (Some(p), Some(policy_port)) => p == policy_port,
                (None, Some(_)) => false,
            }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct Mandate {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub strength: Strength,
    #[serde(default)]
    pub basis: Basis,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub rules: Vec<String>,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(glob: &str, write: bool) -> PathSpec {
        PathSpec {
            glob: glob.to_string(),
            write,
        }
    }

    fn host(host: &str, port: Option<u16>) -> HostSpec {
        HostSpec {
            host: host.to_string(),
            port,
        }
    }

    fn policy_max() -> Capabilities {
        Capabilities {
            fs: vec![path("src/**", true), path("docs/*.md", false)],
            net: vec![
                host("api.github.com", None),
                host("api.example.com", Some(443)),
            ],
            shell_allow: vec!["cargo".into(), "git".into()],
            shell_block: vec!["rm -rf".into()],
            scm_open_pr: true,
            scm_comment: true,
            scm_merge: false,
            merge_requires_approval: true,
            secret_refs: vec!["gh-token".into()],
            max_turns: 40,
            max_wall_ms: 1_800_000,
            spend_cap: Some(500),
            delegation: Default::default(),
        }
    }

    #[test]
    fn clamp_narrows_every_dimension() {
        let proposed = Capabilities {
            fs: vec![
                path("src/**", true),
                path("docs/*.md", true),
                path("/etc", true),
            ],
            net: vec![
                host("api.github.com", Some(443)),
                host("evil.example.net", Some(80)),
                host("api.example.com", None),
            ],
            shell_allow: vec!["cargo".into(), "curl".into()],
            shell_block: vec!["shutdown".into()],
            scm_open_pr: true,
            scm_comment: false,
            scm_merge: true,
            merge_requires_approval: false,
            secret_refs: vec!["gh-token".into(), "aws-root".into()],
            max_turns: 100,
            max_wall_ms: 3_600_000,
            spend_cap: Some(900),
            delegation: Default::default(),
        };
        let clamped = Capabilities::clamp(proposed, &policy_max());
        assert_eq!(
            clamped.fs,
            vec![path("src/**", true), path("docs/*.md", false)]
        );
        assert_eq!(clamped.net, vec![host("api.github.com", Some(443))]);
        assert_eq!(clamped.shell_allow, vec!["cargo"]);
        assert_eq!(clamped.shell_block, vec!["shutdown", "rm -rf"]);
        assert!(clamped.scm_open_pr);
        assert!(!clamped.scm_comment, "AND with policy false");
        assert!(!clamped.scm_merge, "AND with policy false");
        assert!(
            clamped.merge_requires_approval,
            "required by policy even if not proposed"
        );
        assert_eq!(clamped.secret_refs, vec!["gh-token"]);
        assert_eq!(clamped.max_turns, 40);
        assert_eq!(clamped.max_wall_ms, 1_800_000);
        assert_eq!(clamped.spend_cap, Some(500));
    }

    #[test]
    fn clamp_never_widens_the_proposal() {
        let proposed = Capabilities {
            fs: vec![path("src/lib/**", false)],
            net: vec![host("api.example.com", Some(443))],
            shell_allow: vec!["cargo".into()],
            shell_block: vec!["rm -rf".into()],
            scm_open_pr: false,
            scm_comment: true,
            scm_merge: false,
            merge_requires_approval: false,
            secret_refs: vec!["gh-token".into()],
            max_turns: 10,
            max_wall_ms: 60_000,
            spend_cap: None,
            delegation: Default::default(),
        };
        let clamped = Capabilities::clamp(proposed.clone(), &policy_max());
        assert_eq!(clamped.fs, vec![path("src/lib/**", false)]);
        assert_eq!(clamped.net, vec![host("api.example.com", Some(443))]);
        assert_eq!(clamped.shell_allow, vec!["cargo"]);
        assert!(clamped.shell_block.contains(&"rm -rf".to_string()));
        assert!(!clamped.scm_open_pr && !clamped.scm_merge);
        assert!(
            clamped.merge_requires_approval,
            "a policy-side approval requirement survives clamping even when the proposal did not ask for it"
        );
        assert_eq!(clamped.max_turns, 10);
        assert_eq!(clamped.max_wall_ms, 60_000);
        assert_eq!(
            clamped.spend_cap,
            Some(500),
            "an uncapped proposal is capped by the policy maximum"
        );
    }

    #[test]
    fn clamp_is_idempotent_and_a_fixed_point_at_the_maximum() {
        let max = policy_max();
        assert_eq!(
            Capabilities::clamp(max.clone(), &max),
            max,
            "the policy maximum clamps to itself"
        );
        let clamped = Capabilities::clamp(
            Capabilities {
                fs: vec![path("src/**", true)],
                net: vec![host("api.github.com", None)],
                max_turns: 5,
                ..Capabilities::default()
            },
            &max,
        );
        let reclamped = Capabilities::clamp(clamped.clone(), &max);
        assert_eq!(
            reclamped, clamped,
            "clamping an already-clamped set changes nothing"
        );
    }

    #[test]
    fn clamp_drops_paths_outside_every_policy_glob() {
        let max = Capabilities {
            fs: vec![path("src/**", true)],
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(
            Capabilities {
                fs: vec![
                    path("src/**", true),
                    path("src/lib.rs", false),
                    path("../escape", true),
                    path("Cargo.toml", false),
                ],
                ..Capabilities::default()
            },
            &max,
        );
        let globs: Vec<&str> = clamped.fs.iter().map(|p| p.glob.as_str()).collect();
        assert_eq!(
            globs,
            vec!["src/**", "src/lib.rs"],
            "escape and unrelated paths are dropped"
        );
    }

    #[test]
    fn clamp_write_narrows_to_the_policy_right() {
        let max = Capabilities {
            fs: vec![path("src/**", false)],
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(
            Capabilities {
                fs: vec![path("src/lib.rs", true)],
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(clamped.fs, vec![path("src/lib.rs", false)]);
    }

    #[test]
    fn clamp_net_is_deny_by_default_and_port_narrowing() {
        let max = policy_max();
        let clamped = Capabilities::clamp(
            Capabilities {
                net: vec![
                    host("api.github.com", None),
                    host("api.example.com", Some(8443)),
                    host("unlisted.example.com", None),
                ],
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(
            clamped.net,
            vec![host("api.github.com", None)],
            "any-port proposal under an any-port policy survives; a port-less \
             proposal against a pinned policy port is dropped"
        );
        let clamped = Capabilities::clamp(
            Capabilities {
                net: vec![host("api.github.com", None)],
                ..Capabilities::default()
            },
            &Capabilities::default(),
        );
        assert!(clamped.net.is_empty(), "deny-by-default");
    }

    #[test]
    fn clamp_budgets_take_the_minimum_and_caps_apply_in_both_directions() {
        let max = Capabilities {
            max_turns: 20,
            max_wall_ms: 100_000,
            spend_cap: Some(1_000),
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(
            Capabilities {
                max_turns: 50,
                max_wall_ms: 200_000,
                spend_cap: Some(2_000),
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(clamped.max_turns, 20);
        assert_eq!(clamped.max_wall_ms, 100_000);
        assert_eq!(clamped.spend_cap, Some(1_000));
        let clamped = Capabilities::clamp(
            Capabilities {
                max_turns: 5,
                max_wall_ms: 10_000,
                spend_cap: None,
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(clamped.max_turns, 5);
        assert_eq!(clamped.max_wall_ms, 10_000);
        assert_eq!(
            clamped.spend_cap,
            Some(1_000),
            "an uncapped proposal is capped by policy"
        );
    }

    #[test]
    fn clamp_blocklist_union_keeps_every_block() {
        let max = Capabilities {
            shell_block: vec!["mkfs".into()],
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(
            Capabilities {
                shell_block: vec!["shutdown".into()],
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(
            clamped.shell_block.len(),
            2,
            "a command blocked by either side stays blocked"
        );
        assert!(clamped.shell_block.contains(&"mkfs".to_string()));
        assert!(clamped.shell_block.contains(&"shutdown".to_string()));
    }

    #[test]
    fn serde_roundtrip_with_missing_fields() {
        let partial: Capabilities = serde_json::from_value(serde_json::json!({
            "fs": [{ "glob": "src/**" }]
        }))
        .expect("partial capabilities");
        assert_eq!(partial.fs, vec![path("src/**", false)]);
        assert!(partial.net.is_empty());
        assert!(!partial.scm_open_pr);
        assert!(!partial.scm_merge);
        assert!(!partial.merge_requires_approval);
        assert_eq!(partial.max_turns, 0);
        assert_eq!(partial.max_wall_ms, 0);
        assert_eq!(partial.spend_cap, None);

        let partial: Mandate = serde_json::from_value(serde_json::json!({
            "version": "policy-v7",
            "actor": "octocat"
        }))
        .expect("partial mandate");
        assert_eq!(partial.version, "policy-v7");
        assert_eq!(
            partial.strength,
            Strength::Inferred,
            "default is the least-privilege strength"
        );
        assert_eq!(partial.basis, Basis::default());
        assert!(partial.scope.is_empty());
        assert!(partial.rules.is_empty());
        assert_eq!(partial.actor, "octocat");
        assert_eq!(partial.capabilities, Capabilities::default());
    }

    #[test]
    fn serde_roundtrip_preserves_a_full_mandate() {
        let mandate = Mandate {
            version: "policy-v7".into(),
            strength: Strength::Explicit,
            basis: Basis::Admission {
                row: crate::gate::AdmissionRow::UnlistedAddressed,
            },
            scope: "phoenix repo, ticket #12 workdir".into(),
            rules: vec!["ci-fix".into()],
            actor: "octocat".into(),
            capabilities: policy_max(),
        };
        let json = serde_json::to_value(&mandate).unwrap();
        let back: Mandate = serde_json::from_value(json).unwrap();
        assert_eq!(back, mandate);
    }

    #[test]
    fn basis_is_shared_with_the_gate() {
        let basis: Basis = crate::gate::Basis::FollowUp;
        assert_eq!(basis, Basis::FollowUp);
    }

    #[test]
    fn single_star_ceiling_cannot_be_widened_to_descendants() {
        let max = Capabilities {
            fs: vec![path("src/*", true)],
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(
            Capabilities {
                fs: vec![
                    path("src/nested/file.rs", true),
                    path("src/**", true),
                    path("src/lib.rs", true),
                ],
                ..Capabilities::default()
            },
            &max,
        );
        assert_eq!(clamped.fs, vec![path("src/lib.rs", true)]);
    }

    #[test]
    fn unset_budget_proposal_does_not_remove_a_finite_policy_ceiling() {
        let max = Capabilities {
            max_turns: 10,
            max_wall_ms: 5000,
            ..Capabilities::default()
        };
        let clamped = Capabilities::clamp(Capabilities::default(), &max);
        assert_eq!(clamped.max_turns, 10);
        assert_eq!(clamped.max_wall_ms, 5000);
        assert_eq!(
            Capabilities::clamp(max.clone(), &Capabilities::default()).max_turns,
            10
        );
    }

    #[test]
    fn even_an_all_paths_ceiling_does_not_accept_escape_patterns() {
        let max = Capabilities {
            fs: vec![path("**", true)],
            ..Capabilities::default()
        };
        let proposal = Capabilities {
            fs: vec![
                path("../secret", true),
                path("src/../secret", true),
                path("C:/secret", true),
            ],
            ..Capabilities::default()
        };
        assert!(Capabilities::clamp(proposal, &max).fs.is_empty());
    }
}
