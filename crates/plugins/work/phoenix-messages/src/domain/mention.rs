//! Mention resolution for room messages.
//!
//! A mention fans out only to real room members: `@ghost` in a room where
//! ghost is not a member resolves to nothing, the sender is never targeted,
//! and each member is targeted once. `@all` / `@everyone` targets the whole
//! room and `@role:<role>` targets the members holding that role.
//!
//! This is the messages-plugin mirror of the room dispatch rule in
//! `phoenix-groupchat`'s `bot_turns`; the two crates cannot share code, so the
//! share-all handle set is pinned by tests on both sides.

use std::collections::BTreeMap;

use serde::Serialize;

use super::share::{mentioned_handles, share_all_requested, share_all_targets, SHARE_ALL_HANDLES};

/// Prefix of a role mention: `@role:reviewer`.
pub const ROLE_MENTION_PREFIX: &str = "role:";

/// Resolution of one message's mentions, also usable as a preview.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MentionPlan {
    /// Whether `@all`/`@everyone` asked for the whole room.
    pub share_all: bool,
    /// Members that should answer, in first-mention order, deduplicated and
    /// capped.
    pub targets: Vec<String>,
    /// Requested role -> members holding it (empty when nobody does).
    pub roles: BTreeMap<String, Vec<String>>,
    /// Handles that named no member.
    pub unresolved: Vec<String>,
    /// Handles that named the sender itself.
    pub self_mentions: Vec<String>,
    /// True when the cap dropped a resolved target.
    pub capped: bool,
}

impl MentionPlan {
    /// Resolve `content` against one room's members and their roles.
    pub fn resolve(
        members: &[String],
        roles: &BTreeMap<String, String>,
        sender: &str,
        content: &str,
        cap: usize,
    ) -> Self {
        let cap = cap.clamp(1, super::share::MAX_SHARE_ALL_TARGETS);
        let sender = sender.trim();
        let mut plan = Self {
            share_all: share_all_requested(content),
            ..Self::default()
        };
        let mut requested: Vec<String> = Vec::new();
        for handle in mentioned_handles(content) {
            let lower = handle.to_ascii_lowercase();
            if SHARE_ALL_HANDLES.iter().any(|token| lower == *token) {
                continue;
            }
            if let Some(role) = lower.strip_prefix(ROLE_MENTION_PREFIX) {
                let holders: Vec<String> = members
                    .iter()
                    .map(|member| member.trim())
                    .filter(|member| !member.is_empty())
                    .filter(|member| !member.eq_ignore_ascii_case(sender))
                    .filter(|member| {
                        roles
                            .get(*member)
                            .is_some_and(|held| held.trim().eq_ignore_ascii_case(role))
                    })
                    .map(str::to_owned)
                    .collect();
                for holder in &holders {
                    push_unique(&mut requested, holder);
                }
                plan.roles
                    .entry(role.to_owned())
                    .or_insert_with(|| dedup_names(holders));
                continue;
            }
            let Some(member) = members
                .iter()
                .map(|member| member.trim())
                .find(|member| member.eq_ignore_ascii_case(&handle))
            else {
                push_unique(&mut plan.unresolved, &handle);
                continue;
            };
            if member.eq_ignore_ascii_case(sender) {
                push_unique(&mut plan.self_mentions, member);
                continue;
            }
            push_unique(&mut requested, member);
        }
        let candidates = if plan.share_all {
            plan.capped = eligible_member_count(members, sender) > cap;
            share_all_targets(members, sender, cap)
        } else {
            plan.capped = requested.len() > cap;
            requested
        };
        let mut targets = candidates;
        targets.truncate(cap);
        plan.targets = targets;
        plan
    }
}

fn eligible_member_count(members: &[String], sender: &str) -> usize {
    let mut eligible: Vec<&str> = Vec::new();
    for member in members {
        let name = member.trim();
        if name.is_empty() || name.eq_ignore_ascii_case(sender) {
            continue;
        }
        if !eligible.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
            eligible.push(name);
        }
    }
    eligible.len()
}

fn push_unique(names: &mut Vec<String>, name: &str) {
    let name = name.trim();
    if !name.is_empty() && !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
        names.push(name.to_owned());
    }
}

fn dedup_names(names: Vec<String>) -> Vec<String> {
    let mut deduped = Vec::new();
    for name in names {
        push_unique(&mut deduped, &name);
    }
    deduped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    fn roles(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(member, role)| ((*member).to_owned(), (*role).to_owned()))
            .collect()
    }

    #[test]
    fn a_mention_only_reaches_real_members_once() {
        let plan = MentionPlan::resolve(
            &members(&["alice", "bob"]),
            &BTreeMap::new(),
            "operator",
            "@Alice hi @alice again @ghost",
            8,
        );
        assert_eq!(plan.targets, vec!["alice"]);
        assert_eq!(plan.unresolved, vec!["ghost"]);
        assert_eq!(plan.self_mentions, Vec::<String>::new());
    }

    #[test]
    fn the_sender_never_targets_itself() {
        let plan = MentionPlan::resolve(
            &members(&["alice"]),
            &BTreeMap::new(),
            "alice",
            "@alice note to self",
            8,
        );
        assert!(plan.targets.is_empty());
        assert_eq!(plan.self_mentions, vec!["alice"]);
    }

    #[test]
    fn share_all_targets_the_room_and_is_capped() {
        let room = members(&["alice", "bob", "carol"]);
        let plan = MentionPlan::resolve(&room, &BTreeMap::new(), "alice", "@everyone sync", 2);
        assert!(plan.share_all);
        assert_eq!(plan.targets, vec!["bob", "carol"]);
        assert!(
            !plan.capped,
            "exactly the cap with nothing dropped is not capped"
        );
        let tight = MentionPlan::resolve(&room, &BTreeMap::new(), "alice", "@everyone sync", 1);
        assert_eq!(tight.targets, vec!["bob"]);
        assert!(tight.capped, "a dropped target must be reported");
        let uncapped = MentionPlan::resolve(
            &members(&["alice", "bob"]),
            &BTreeMap::new(),
            "alice",
            "@all sync",
            8,
        );
        assert_eq!(uncapped.targets, vec!["bob"]);
        assert!(!uncapped.capped);
    }

    #[test]
    fn a_role_mention_resolves_its_holders_and_previews_empty_roles() {
        let roles = roles(&[
            ("alice", "reviewer"),
            ("bob", "reviewer"),
            ("carol", "coder"),
        ]);
        let plan = MentionPlan::resolve(
            &members(&["alice", "bob", "carol"]),
            &roles,
            "operator",
            "@role:Reviewer please look @role:ops",
            8,
        );
        assert_eq!(plan.targets, vec!["alice", "bob"]);
        assert_eq!(plan.roles["reviewer"], vec!["alice", "bob"]);
        assert!(
            plan.roles["ops"].is_empty(),
            "an empty role must preview as empty, not vanish"
        );
    }

    #[test]
    fn a_role_mention_never_targets_the_sender() {
        let roles = roles(&[("alice", "reviewer"), ("bob", "reviewer")]);
        let plan = MentionPlan::resolve(
            &members(&["alice", "bob"]),
            &roles,
            "alice",
            "@role:reviewer",
            8,
        );
        assert_eq!(plan.targets, vec!["bob"]);
        assert_eq!(plan.roles["reviewer"], vec!["bob"]);
    }

    #[test]
    fn the_cap_is_reported_not_applied_silently() {
        let plan = MentionPlan::resolve(
            &members(&["a", "b", "c"]),
            &BTreeMap::new(),
            "operator",
            "@a @b @c",
            2,
        );
        assert_eq!(plan.targets, vec!["a", "b"]);
        assert!(plan.capped);
    }
}
