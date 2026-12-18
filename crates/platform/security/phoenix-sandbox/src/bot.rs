use std::collections::BTreeMap;

use crate::policy::{SandboxAction, SandboxPolicy, SandboxRefusalReason};

/// A typed refusal to perform an action for one bot.
///
/// The refusal names the bot, the requested action and the policy reason, so
/// callers never have to parse an error string.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("bot `{bot}` may not {action}: {reason}")]
pub struct SandboxRefusal {
    pub bot: String,
    pub action: SandboxAction,
    pub reason: SandboxRefusalReason,
}

/// The sandbox policies owned by bots, keyed by bot id.
///
/// Lookups are exact: an unregistered bot never receives another bot's
/// policy. [`authorize`](Self::authorize) refuses instead, and
/// [`policy_or_conservative`](Self::policy_or_conservative) falls back to a
/// read-only, shell-less, offline default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotSandboxPolicies {
    entries: BTreeMap<String, SandboxPolicy>,
}

impl BotSandboxPolicies {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `policy` for `bot`, replacing any previous policy, and
    /// returns the previous one.
    pub fn register(
        &mut self,
        bot: impl Into<String>,
        policy: SandboxPolicy,
    ) -> Option<SandboxPolicy> {
        self.entries.insert(bot.into(), policy)
    }

    /// Removes and returns the policy registered for `bot`.
    pub fn remove(&mut self, bot: &str) -> Option<SandboxPolicy> {
        self.entries.remove(bot)
    }

    /// The policy `bot` registered, if any.
    #[must_use]
    pub fn lookup(&self, bot: &str) -> Option<&SandboxPolicy> {
        self.entries.get(bot)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The most restrictive usable policy: read-only filesystem, no shell
    /// programs and no network.
    #[must_use]
    pub fn conservative_default() -> SandboxPolicy {
        let mut policy = SandboxPolicy::read_only().with_shell_allowlist(Vec::new());
        policy.network_access = false;
        policy
    }

    /// `bot`'s own policy, or [`conservative_default`](Self::conservative_default)
    /// when none is registered.
    #[must_use]
    pub fn policy_or_conservative(&self, bot: &str) -> SandboxPolicy {
        self.entries
            .get(bot)
            .cloned()
            .unwrap_or_else(Self::conservative_default)
    }

    /// Authorizes `action` for `bot` against that bot's own policy.
    ///
    /// # Errors
    ///
    /// Returns a [`SandboxRefusal`] naming the bot, the action and the reason
    /// when the bot has no policy or the policy forbids the action.
    pub fn authorize(
        &self,
        bot: &str,
        action: &SandboxAction,
    ) -> Result<&SandboxPolicy, SandboxRefusal> {
        let Some(policy) = self.entries.get(bot) else {
            return Err(SandboxRefusal {
                bot: bot.to_string(),
                action: action.clone(),
                reason: SandboxRefusalReason::NoPolicy,
            });
        };
        policy.check(action).map_err(|reason| SandboxRefusal {
            bot: bot.to_string(),
            action: action.clone(),
            reason,
        })?;
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::{
        BotSandboxPolicies, SandboxAction, SandboxPolicy, SandboxRefusal, SandboxRefusalReason,
        SandboxScope,
    };

    fn workspace() -> PathBuf {
        std::env::temp_dir().join("phoenix-bot-policy-workspace")
    }

    fn private() -> PathBuf {
        std::env::temp_dir().join("phoenix-bot-policy-private")
    }

    fn elsewhere() -> PathBuf {
        std::env::temp_dir().join("phoenix-bot-policy-elsewhere")
    }

    fn alpha_policy() -> SandboxPolicy {
        SandboxPolicy::workspace_write(vec![workspace()])
            .with_shell_allowlist(vec!["cargo".to_string()])
    }

    fn beta_policy() -> SandboxPolicy {
        let mut policy = SandboxPolicy::read_only().with_shell_allowlist(Vec::new());
        policy.deny_read.push(private());
        policy.network_access = false;
        policy
    }

    fn registry() -> BotSandboxPolicies {
        let mut policies = BotSandboxPolicies::new();
        assert_eq!(policies.register("alpha", alpha_policy()), None);
        assert_eq!(policies.register("beta", beta_policy()), None);
        policies
    }

    fn refusal(bot: &str, action: SandboxAction, reason: SandboxRefusalReason) -> SandboxRefusal {
        SandboxRefusal {
            bot: bot.to_string(),
            action,
            reason,
        }
    }

    #[test]
    fn bot_b_cannot_escape_its_own_policy() {
        let policies = registry();
        let write_inside_alpha = SandboxAction::Write {
            path: workspace().join("src").join("main.rs"),
        };
        // Alpha's writable root is not beta's: beta is read-only.
        assert_eq!(
            policies
                .authorize("beta", &write_inside_alpha)
                .map(|policy| policy.scope),
            Err(refusal(
                "beta",
                write_inside_alpha.clone(),
                SandboxRefusalReason::WriteDenied {
                    scope: SandboxScope::ReadOnly,
                },
            ))
        );
        let write_outside = SandboxAction::Write {
            path: elsewhere().join("escape.txt"),
        };
        assert_eq!(
            policies
                .authorize("beta", &write_outside)
                .map(|policy| policy.scope),
            Err(refusal(
                "beta",
                write_outside.clone(),
                SandboxRefusalReason::WriteDenied {
                    scope: SandboxScope::ReadOnly,
                },
            ))
        );

        // Beta's deny-read list covers a path and its descendants.
        let read_private = SandboxAction::Read {
            path: private().join("key.pem"),
        };
        assert_eq!(
            policies.authorize("beta", &read_private).err(),
            Some(refusal(
                "beta",
                read_private.clone(),
                SandboxRefusalReason::ReadDenied {
                    path: private().join("key.pem"),
                },
            ))
        );
        assert!(policies
            .authorize(
                "beta",
                &SandboxAction::Read {
                    path: elsewhere().join("public.txt"),
                },
            )
            .is_ok());

        // Beta has no shell and no network.
        let shell = SandboxAction::Shell {
            program: "cargo".to_string(),
        };
        assert_eq!(
            policies.authorize("beta", &shell).err(),
            Some(refusal(
                "beta",
                shell.clone(),
                SandboxRefusalReason::ShellNotAllowed {
                    program: "cargo".to_string(),
                },
            ))
        );
        let network = SandboxAction::Network {
            host: "example.com".to_string(),
        };
        assert_eq!(
            policies.authorize("beta", &network).err(),
            Some(refusal(
                "beta",
                network.clone(),
                SandboxRefusalReason::NetworkDenied,
            ))
        );
    }

    #[test]
    fn policies_stay_with_their_owner() {
        let policies = registry();
        let inside_alpha = SandboxAction::Write {
            path: workspace().join("src").join("lib.rs"),
        };
        assert_eq!(
            policies
                .authorize("alpha", &inside_alpha)
                .map(|policy| policy.scope),
            Ok(SandboxScope::WorkspaceWrite)
        );
        assert!(policies.authorize("beta", &inside_alpha).is_err());

        assert!(policies
            .authorize(
                "alpha",
                &SandboxAction::Shell {
                    program: "cargo".to_string(),
                },
            )
            .is_ok());
        assert!(policies
            .authorize(
                "alpha",
                &SandboxAction::Shell {
                    program: "git".to_string(),
                },
            )
            .is_err());

        // Alpha did not inherit beta's deny-read list; beta did not inherit alpha's root.
        let read_private = SandboxAction::Read {
            path: private().join("key.pem"),
        };
        assert!(policies.authorize("alpha", &read_private).is_ok());
        assert!(policies.authorize("beta", &read_private).is_err());

        // Even alpha may not write outside its own root.
        let outside = SandboxAction::Write {
            path: elsewhere().join("escape.txt"),
        };
        assert_eq!(
            policies.authorize("alpha", &outside).err(),
            Some(refusal(
                "alpha",
                outside.clone(),
                SandboxRefusalReason::OutsideWritableRoots {
                    path: elsewhere().join("escape.txt"),
                },
            ))
        );
    }

    #[test]
    fn unregistered_bots_get_no_policy_never_another_bots() {
        let policies = registry();
        assert_eq!(policies.lookup("gamma"), None);

        let read = SandboxAction::Read {
            path: workspace().join("src").join("main.rs"),
        };
        // Gamma must not silently receive alpha's workspace-write policy.
        assert_eq!(
            policies.authorize("gamma", &read).err(),
            Some(refusal(
                "gamma",
                read.clone(),
                SandboxRefusalReason::NoPolicy
            ))
        );
        let message = refusal("gamma", read, SandboxRefusalReason::NoPolicy).to_string();
        assert!(message.contains("gamma"), "{message}");
        assert!(message.contains("no sandbox policy"), "{message}");

        // The conservative fallback is read-only, shell-less and offline.
        let fallback = policies.policy_or_conservative("gamma");
        assert_eq!(fallback, BotSandboxPolicies::conservative_default());
        assert_eq!(fallback.scope, SandboxScope::ReadOnly);
        assert!(!fallback.allows_write(&workspace().join("src").join("main.rs")));
        assert!(!fallback.allows_shell("cargo"));
        assert!(fallback
            .check(&SandboxAction::Network {
                host: "example.com".to_string(),
            })
            .is_err());
    }

    #[test]
    fn registration_replaces_only_the_named_bot() {
        let mut policies = registry();
        let replacement = SandboxPolicy::workspace_write(vec![elsewhere()]);
        assert_eq!(
            policies.register("beta", replacement.clone()),
            Some(beta_policy())
        );
        assert_eq!(policies.lookup("beta"), Some(&replacement));
        assert_eq!(policies.lookup("alpha"), Some(&alpha_policy()));
    }
}
