//! Explicit share-all requests in a room message.
//!
//! `@all` / `@everyone` asks a room to involve every member instead of only the
//! mentioned ones. Ordinary messages never fan out, and a handle must be the
//! exact token: `@allison` is a mention of `allison`, not of `all`.
//!
//! This is the messages-plugin mirror of the room dispatch rule in
//! `phoenix-groupchat`'s `bot_turns`; the two crates cannot share code, so the
//! handle set and the cap are pinned by tests on both sides.

/// Handles that request sharing with every member of a room.
pub const SHARE_ALL_HANDLES: &[&str] = &["all", "everyone"];

/// Hard ceiling on members dispatched for one share-all message.
pub const MAX_SHARE_ALL_TARGETS: usize = 8;

/// Mention handles in a message, in order and deduplicated case-insensitively.
pub fn mentioned_handles(content: &str) -> Vec<String> {
    let mut handles: Vec<String> = Vec::new();
    for word in content.split_whitespace() {
        let Some(candidate) = word.strip_prefix('@') else {
            continue;
        };
        let clean = candidate.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-');
        if clean.is_empty()
            || handles
                .iter()
                .any(|handle| handle.eq_ignore_ascii_case(clean))
        {
            continue;
        }
        handles.push(clean.to_string());
    }
    handles
}

/// Whether the message explicitly asks to share with every room member.
pub fn share_all_requested(content: &str) -> bool {
    mentioned_handles(content).iter().any(|handle| {
        SHARE_ALL_HANDLES
            .iter()
            .any(|token| handle.eq_ignore_ascii_case(token))
    })
}

/// The members one share-all message dispatches to.
///
/// The sender is skipped (a bot never answers itself), duplicates are folded
/// case-insensitively, member order is preserved, and the cap is clamped to
/// `1..=MAX_SHARE_ALL_TARGETS`.
pub fn share_all_targets(members: &[String], sender: &str, cap: usize) -> Vec<String> {
    let cap = cap.clamp(1, MAX_SHARE_ALL_TARGETS);
    let mut targets: Vec<String> = Vec::new();
    for member in members {
        let name = member.trim();
        if name.is_empty() || name.eq_ignore_ascii_case(sender.trim()) {
            continue;
        }
        if targets
            .iter()
            .any(|target| target.eq_ignore_ascii_case(name))
        {
            continue;
        }
        targets.push(name.to_owned());
        if targets.len() == cap {
            break;
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn share_all_is_explicit_and_never_an_ordinary_word() {
        assert!(!share_all_requested("hello all"));
        assert!(!share_all_requested("@allison hi"));
        assert!(share_all_requested("@ALL hi"));
        assert!(share_all_requested("@everyone hi"));
    }

    #[test]
    fn share_all_targets_every_member_once_except_the_sender() {
        let room = members(&["alice", "bob", "Alice", "carol"]);
        assert_eq!(
            share_all_targets(&room, "alice", MAX_SHARE_ALL_TARGETS),
            vec!["bob", "carol"]
        );
    }

    #[test]
    fn the_cap_is_respected_and_clamped() {
        let room = members(&["a", "b", "c", "d"]);
        assert_eq!(share_all_targets(&room, "operator", 2), vec!["a", "b"]);
        assert_eq!(
            share_all_targets(&room, "operator", 999).len(),
            room.len().min(MAX_SHARE_ALL_TARGETS)
        );
        assert_eq!(share_all_targets(&room, "operator", 0), vec!["a"]);
    }
}
