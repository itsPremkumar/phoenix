use crate::{
    groups::{
        GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
        GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
    },
    nested::{GroupParentRow, GroupRelayRow},
};
use async_trait::async_trait;
use phoenix_core::Result;

#[async_trait]
pub trait GroupGraphRepository: Send + Sync {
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
    async fn list_groups_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<GroupRow>> {
        Ok(self
            .list_groups(None, limit)
            .await?
            .into_iter()
            .filter(|group| group.owner_id.as_deref() == Some(owner_id))
            .collect())
    }
    async fn insert_group(&self, group: &GroupRow) -> Result<()>;
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>>;
    async fn list_groups(&self, parent_id: Option<&str>, limit: usize) -> Result<Vec<GroupRow>>;
    async fn list_groups_by_project(&self, project_id: &str) -> Result<Vec<GroupRow>>;
    async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> Result<bool>;
    async fn set_group_project(&self, id: &str, project_id: Option<&str>) -> Result<bool>;
    async fn move_group(&self, id: &str, parent_id: Option<&str>) -> Result<bool>;
    async fn delete_group(&self, id: &str) -> Result<bool>;
    async fn is_descendant(&self, candidate: &str, ancestor: &str) -> Result<bool>;
    async fn group_ancestors(&self, id: &str) -> Result<Vec<GroupRow>>;
    async fn group_descendants(&self, id: &str) -> Result<Vec<GroupRow>>;
    async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> Result<()>;
    async fn remove_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool>;
    async fn exclude_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool>;
    async fn list_group_members(&self, group_id: &str) -> Result<Vec<GroupMemberRow>>;
    async fn is_group_member(&self, group_id: &str, bot_name: &str) -> Result<bool>;
    async fn insert_group_message(&self, message: &GroupMessageRow) -> Result<()>;
    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupMessageRow>>;
    async fn get_group_message(&self, id: &str) -> Result<Option<GroupMessageRow>>;
    async fn update_group_message_content(&self, id: &str, content: &str) -> Result<bool>;
    async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool>;
    async fn delete_group_message(&self, id: &str) -> Result<bool>;

    /// Owner-scoped message operations. The default shims forward to the
    /// unscoped methods for compatibility with callers that have not been
    /// migrated yet; typed repositories enforce owner and group membership.
    async fn get_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<Option<GroupMessageRow>> {
        let _ = (owner_id, bot_name);
        self.get_group_message(id).await
    }
    async fn update_group_message_content_for_owner(
        &self,
        id: &str,
        content: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        let _ = (owner_id, bot_name);
        self.update_group_message_content(id, content).await
    }
    async fn update_group_message_for_owner(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        let _ = (owner_id, bot_name);
        self.update_group_message(id, status, pinned, read_at).await
    }
    async fn delete_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool> {
        let _ = (owner_id, bot_name);
        self.delete_group_message(id).await
    }

    async fn count_group_unread(&self, group_id: &str, bot_name: &str) -> Result<usize>;
    async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> Result<()>;
    async fn group_message_reactions(&self, message_id: &str) -> Result<Vec<(String, String)>>;
    async fn mark_group_message_read(&self, message_id: &str, bot_name: &str) -> Result<()>;
    async fn group_message_readers(&self, message_id: &str) -> Result<Vec<String>>;
    async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<()>;
    async fn list_group_presence(&self, group_id: &str) -> Result<Vec<GroupPresenceRow>>;
    async fn insert_group_activity(&self, activity: &GroupActivityRow) -> Result<()>;
    async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> Result<Vec<GroupActivityRow>>;
    async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> Result<()>;
    async fn release_group_claim(&self, group_id: &str, resource: &str) -> Result<bool>;
    async fn list_group_claims(&self, group_id: &str) -> Result<Vec<GroupClaimRow>>;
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
    async fn insert_group_rule(&self, rule: &GroupRuleRow) -> Result<()>;
    async fn list_group_rules(&self, group_id: &str) -> Result<Vec<GroupRuleRow>>;
    async fn delete_group_rule(&self, id: &str) -> Result<bool>;
    async fn insert_group_link(&self, link: &GroupLinkRow) -> Result<()>;
    async fn list_group_links(&self, group_id: &str) -> Result<Vec<GroupLinkRow>>;
    async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> Result<Vec<GroupLinkRow>>;
    async fn delete_group_link(&self, id: &str) -> Result<bool>;
    async fn insert_group_goal(&self, goal: &GroupGoalRow) -> Result<()>;
    async fn list_group_goals(&self, group_id: &str) -> Result<Vec<GroupGoalRow>>;
    async fn update_group_goal_state(&self, id: &str, state: &str) -> Result<bool>;
    async fn append_group_event(&self, event: &GroupEventRow) -> Result<i64>;
    async fn list_group_events(&self, group_id: &str, limit: usize) -> Result<Vec<GroupEventRow>>;
    async fn add_group_parent(&self, group_id: &str, parent_id: &str, kind: &str) -> Result<bool>;
    async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> Result<bool>;
    async fn list_group_parents(&self, group_id: &str) -> Result<Vec<GroupParentRow>>;
    async fn authority_parent(&self, group_id: &str) -> Result<Option<String>>;
    async fn visibility_parents(&self, group_id: &str) -> Result<Vec<String>>;
    async fn list_group_relays(&self, message_id: &str) -> Result<Vec<GroupRelayRow>>;
    async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> Result<GroupRelayRow>;
}
