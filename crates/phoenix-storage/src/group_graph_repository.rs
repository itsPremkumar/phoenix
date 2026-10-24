//! Backend-neutral persistence for nested group parent links and relays.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{
    groups::{
        GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow,
        GroupMemberRow, GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
    },
    nested::{GroupParentRow, GroupRelayRow},
};

macro_rules! sqlite_delegate {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $output:ty) => {
        async fn $name(&self, $($arg: $ty),*) -> Result<$output> {
            self.sqlite_store()
                .ok_or_else(|| PhoenixError::Storage("group operation is not implemented by this storage backend".into()))?
                .$name($($arg),*)
                .await
        }
    };
}

#[async_trait]
pub trait GroupGraphRepository: Send + Sync {
    fn sqlite_store(&self) -> Option<&crate::Store> { None }

    sqlite_delegate!(insert_group(group: &GroupRow) -> ());
    sqlite_delegate!(get_group_by_name(name: &str) -> Option<GroupRow>);
    sqlite_delegate!(list_groups(parent_id: Option<&str>, limit: usize) -> Vec<GroupRow>);
    sqlite_delegate!(list_groups_by_project(project_id: &str) -> Vec<GroupRow>);
    sqlite_delegate!(update_group(id: &str, name: Option<&str>, description: Option<&str>, policy: Option<&str>, state: Option<&str>) -> bool);
    sqlite_delegate!(set_group_project(id: &str, project_id: Option<&str>) -> bool);
    sqlite_delegate!(move_group(id: &str, parent_id: Option<&str>) -> bool);
    sqlite_delegate!(delete_group(id: &str) -> bool);
    sqlite_delegate!(is_descendant(candidate: &str, ancestor: &str) -> bool);
    sqlite_delegate!(group_ancestors(id: &str) -> Vec<GroupRow>);
    sqlite_delegate!(group_descendants(id: &str) -> Vec<GroupRow>);
    sqlite_delegate!(add_group_member(group_id: &str, bot_name: &str, role: Option<&str>) -> ());
    sqlite_delegate!(remove_group_member(group_id: &str, bot_name: &str) -> bool);
    sqlite_delegate!(exclude_group_member(group_id: &str, bot_name: &str) -> bool);
    sqlite_delegate!(list_group_members(group_id: &str) -> Vec<GroupMemberRow>);
    sqlite_delegate!(is_group_member(group_id: &str, bot_name: &str) -> bool);
    sqlite_delegate!(insert_group_message(message: &GroupMessageRow) -> ());
    sqlite_delegate!(list_group_messages(group_id: &str, limit: usize) -> Vec<GroupMessageRow>);
    sqlite_delegate!(get_group_message(id: &str) -> Option<GroupMessageRow>);
    sqlite_delegate!(update_group_message(id: &str, status: Option<&str>, pinned: Option<bool>, read_at: Option<Option<String>>) -> bool);
    sqlite_delegate!(delete_group_message(id: &str) -> bool);
    sqlite_delegate!(count_group_unread(group_id: &str, bot_name: &str) -> usize);
    sqlite_delegate!(react_to_group_message(message_id: &str, bot_name: &str, reaction: &str) -> ());
    sqlite_delegate!(group_message_reactions(message_id: &str) -> Vec<(String, String)>);
    sqlite_delegate!(mark_group_message_read(message_id: &str, bot_name: &str) -> ());
    sqlite_delegate!(group_message_readers(message_id: &str) -> Vec<String>);
    sqlite_delegate!(set_group_presence(group_id: &str, bot_name: &str, status: &str, note: Option<&str>) -> ());
    sqlite_delegate!(list_group_presence(group_id: &str) -> Vec<GroupPresenceRow>);
    sqlite_delegate!(insert_group_activity(activity: &GroupActivityRow) -> ());
    sqlite_delegate!(list_group_activity(group_id: &str, bot_name: Option<&str>, limit: usize) -> Vec<GroupActivityRow>);
    sqlite_delegate!(claim_group_resource(id: &str, group_id: &str, bot_name: &str, resource: &str, detail: Option<&str>) -> ());
    sqlite_delegate!(release_group_claim(group_id: &str, resource: &str) -> bool);
    sqlite_delegate!(list_group_claims(group_id: &str) -> Vec<GroupClaimRow>);
    sqlite_delegate!(insert_group_rule(rule: &GroupRuleRow) -> ());
    sqlite_delegate!(list_group_rules(group_id: &str) -> Vec<GroupRuleRow>);
    sqlite_delegate!(delete_group_rule(id: &str) -> bool);
    sqlite_delegate!(insert_group_link(link: &GroupLinkRow) -> ());
    sqlite_delegate!(list_group_links(group_id: &str) -> Vec<GroupLinkRow>);
    sqlite_delegate!(delete_group_link(id: &str) -> bool);
    sqlite_delegate!(insert_group_goal(goal: &GroupGoalRow) -> ());
    sqlite_delegate!(list_group_goals(group_id: &str) -> Vec<GroupGoalRow>);
    sqlite_delegate!(update_group_goal_state(id: &str, state: &str) -> bool);
    sqlite_delegate!(append_group_event(event: &GroupEventRow) -> i64);
    sqlite_delegate!(list_group_events(group_id: &str, limit: usize) -> Vec<GroupEventRow>);

    sqlite_delegate!(add_group_parent(group_id: &str, parent_id: &str, kind: &str) -> bool);
    sqlite_delegate!(remove_group_parent(group_id: &str, parent_id: &str, kind: &str) -> bool);
    sqlite_delegate!(list_group_parents(group_id: &str) -> Vec<GroupParentRow>);
    sqlite_delegate!(authority_parent(group_id: &str) -> Option<String>);
    sqlite_delegate!(visibility_parents(group_id: &str) -> Vec<String>);
    sqlite_delegate!(list_group_relays(message_id: &str) -> Vec<GroupRelayRow>);
    sqlite_delegate!(relay_group_message(message_id: &str, from_group_id: &str, to_group_id: &str, max_hops: usize) -> GroupRelayRow);
}

#[async_trait]
impl GroupGraphRepository for crate::Store {
    fn sqlite_store(&self) -> Option<&crate::Store> { Some(self) }
}

pub fn sqlite(store: crate::Store) -> Arc<dyn GroupGraphRepository> {
    Arc::new(store)
}
