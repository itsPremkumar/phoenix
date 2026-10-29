//! Backend-neutral persistence for nested group parent links and relays.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{
    groups::{
        GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
        GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
    },
    nested::{GroupParentRow, GroupRelayRow},
};

#[async_trait]
pub trait GroupGraphRepository: Send + Sync {
    fn sqlite_store(&self) -> Option<&crate::Store> {
        None
    }

    /// Look up a group only when it belongs to the authenticated owner. Groups
    /// created before owner scoping remain available to existing HTTP routes,
    /// but are deliberately not exposed to owner-scoped agent tools.
    async fn get_group_by_name_for_owner(
        &self,
        name: &str,
        owner_id: &str,
    ) -> Result<Option<GroupRow>> {
        let Some(group) = self.get_group_by_name(name).await? else {
            return Ok(None);
        };
        Ok((group.owner_id.as_deref() == Some(owner_id)).then_some(group))
    }

    /// List only groups belonging to the authenticated owner.
    async fn list_groups_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<GroupRow>> {
        Ok(self
            .list_groups(None, limit)
            .await?
            .into_iter()
            .filter(|group| group.owner_id.as_deref() == Some(owner_id))
            .collect())
    }

    async fn insert_group(&self, group: &GroupRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group(group)
            .await
    }
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .get_group_by_name(name)
            .await
    }
    async fn list_groups(&self, parent_id: Option<&str>, limit: usize) -> Result<Vec<GroupRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_groups(parent_id, limit)
            .await
    }
    async fn list_groups_by_project(&self, project_id: &str) -> Result<Vec<GroupRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_groups_by_project(project_id)
            .await
    }
    async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .update_group(id, name, description, policy, state)
            .await
    }
    async fn set_group_project(&self, id: &str, project_id: Option<&str>) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .set_group_project(id, project_id)
            .await
    }
    async fn move_group(&self, id: &str, parent_id: Option<&str>) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .move_group(id, parent_id)
            .await
    }
    async fn delete_group(&self, id: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .delete_group(id)
            .await
    }
    async fn is_descendant(&self, candidate: &str, ancestor: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .is_descendant(candidate, ancestor)
            .await
    }
    async fn group_ancestors(&self, id: &str) -> Result<Vec<GroupRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .group_ancestors(id)
            .await
    }
    async fn group_descendants(&self, id: &str) -> Result<Vec<GroupRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .group_descendants(id)
            .await
    }
    async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .add_group_member(group_id, bot_name, role)
            .await
    }
    async fn remove_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .remove_group_member(group_id, bot_name)
            .await
    }
    async fn exclude_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .exclude_group_member(group_id, bot_name)
            .await
    }
    async fn list_group_members(&self, group_id: &str) -> Result<Vec<GroupMemberRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_members(group_id)
            .await
    }
    async fn is_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .is_group_member(group_id, bot_name)
            .await
    }
    async fn insert_group_message(&self, message: &GroupMessageRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group_message(message)
            .await
    }
    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupMessageRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_messages(group_id, limit)
            .await
    }
    async fn get_group_message(&self, id: &str) -> Result<Option<GroupMessageRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .get_group_message(id)
            .await
    }
    async fn update_group_message_content(&self, id: &str, content: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group message editing is not implemented by this storage backend".into(),
                )
            })?
            .update_group_message_content(id, content)
            .await
    }
    async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .update_group_message(id, status, pinned, read_at)
            .await
    }
    async fn delete_group_message(&self, id: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .delete_group_message(id)
            .await
    }
    async fn count_group_unread(&self, group_id: &str, bot_name: &str) -> Result<usize> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .count_group_unread(group_id, bot_name)
            .await
    }
    async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .react_to_group_message(message_id, bot_name, reaction)
            .await
    }
    async fn group_message_reactions(&self, message_id: &str) -> Result<Vec<(String, String)>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .group_message_reactions(message_id)
            .await
    }
    async fn mark_group_message_read(&self, message_id: &str, bot_name: &str) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .mark_group_message_read(message_id, bot_name)
            .await
    }
    async fn group_message_readers(&self, message_id: &str) -> Result<Vec<String>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .group_message_readers(message_id)
            .await
    }
    async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .set_group_presence(group_id, bot_name, status, note)
            .await
    }
    async fn list_group_presence(&self, group_id: &str) -> Result<Vec<GroupPresenceRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_presence(group_id)
            .await
    }
    async fn insert_group_activity(&self, activity: &GroupActivityRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group_activity(activity)
            .await
    }
    async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupActivityRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_activity(group_id, bot_name, limit)
            .await
    }
    async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .claim_group_resource(id, group_id, bot_name, resource, detail)
            .await
    }
    async fn release_group_claim(&self, group_id: &str, resource: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .release_group_claim(group_id, resource)
            .await
    }
    async fn list_group_claims(&self, group_id: &str) -> Result<Vec<GroupClaimRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_claims(group_id)
            .await
    }
    /// Reopen a released resource claim by its stable claim id. A missing or
    /// already-held claim is reported as `false`; claim records are never
    /// synthesized by a reclaim request.
    async fn claim_resource(&self, group_id: &str, claim_id: &str, resource: &str) -> Result<bool> {
        let Some(claim) = self
            .list_group_claims(group_id)
            .await?
            .into_iter()
            .find(|claim| claim.id == claim_id && claim.resource == resource)
        else {
            return Ok(false);
        };
        if claim.state != "released" {
            return Ok(false);
        }
        self.claim_group_resource(
            claim_id,
            group_id,
            &claim.bot_name,
            resource,
            claim.detail.as_deref(),
        )
        .await?;
        Ok(true)
    }

    /// Record a requested group reconciliation as an append-only group event.
    /// This is an audit record; it does not silently mutate claims or membership.
    async fn initiate_reconcile(&self, group_id: &str, resolution: &str) -> Result<()> {
        let event = GroupEventRow {
            id: phoenix_core::EventId::new().to_string(),
            group_id: group_id.to_owned(),
            seq: 0,
            kind: "reconciliation.requested".to_owned(),
            actor: Some("operator".to_owned()),
            message: Some(resolution.to_owned()),
            payload: serde_json::json!({"resolution": resolution}).to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
        };
        self.append_group_event(&event).await?;
        Ok(())
    }
    async fn insert_group_rule(&self, rule: &GroupRuleRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group_rule(rule)
            .await
    }
    async fn list_group_rules(&self, group_id: &str) -> Result<Vec<GroupRuleRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_rules(group_id)
            .await
    }
    async fn delete_group_rule(&self, id: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .delete_group_rule(id)
            .await
    }
    async fn insert_group_link(&self, link: &GroupLinkRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group_link(link)
            .await
    }
    async fn list_group_links(&self, group_id: &str) -> Result<Vec<GroupLinkRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_links(group_id)
            .await
    }
    async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> Result<Vec<GroupLinkRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group link ordering is not implemented by this storage backend".into(),
                )
            })?
            .reorder_group_links(group_id, ordered_ids)
            .await
    }
    async fn delete_group_link(&self, id: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .delete_group_link(id)
            .await
    }
    async fn insert_group_goal(&self, goal: &GroupGoalRow) -> Result<()> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .insert_group_goal(goal)
            .await
    }
    async fn list_group_goals(&self, group_id: &str) -> Result<Vec<GroupGoalRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_goals(group_id)
            .await
    }
    async fn update_group_goal_state(&self, id: &str, state: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .update_group_goal_state(id, state)
            .await
    }
    async fn append_group_event(&self, event: &GroupEventRow) -> Result<i64> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .append_group_event(event)
            .await
    }
    async fn list_group_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_events(group_id, limit)
            .await
    }

    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .add_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> Result<bool> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .remove_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_parents(group_id)
            .await
    }
    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .authority_parent(group_id)
            .await
    }
    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .visibility_parents(group_id)
            .await
    }
    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .list_group_relays(message_id)
            .await
    }
    async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> Result<GroupRelayRow> {
        self.sqlite_store()
            .ok_or_else(|| {
                PhoenixError::Storage(
                    "group operation is not implemented by this storage backend".into(),
                )
            })?
            .relay_group_message(message_id, from_group_id, to_group_id, max_hops)
            .await
    }
}

#[async_trait]
impl GroupGraphRepository for crate::Store {
    fn sqlite_store(&self) -> Option<&crate::Store> {
        Some(self)
    }
}

pub fn sqlite(store: crate::Store) -> Arc<dyn GroupGraphRepository> {
    Arc::new(store)
}
