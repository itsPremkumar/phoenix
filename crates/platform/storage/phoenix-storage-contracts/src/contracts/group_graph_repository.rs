use crate::{
    groups::{
        GroupActivityRow, GroupClaimRow, GroupEventRow, GroupGoalRow, GroupLinkRow, GroupMemberRow,
        GroupMessageRow, GroupPresenceRow, GroupRow, GroupRuleRow,
    },
    nested::{GroupParentRow, GroupRelayRow},
};
use async_trait::async_trait;
use phoenix_core::Result;

/// Owner-scoped group graph surface bound to normal (plugin-facing) stores.
///
/// Installation-wide lookups and message mutations are deliberately *not* part
/// of this trait: they live in [`GroupGraphAdminRepository`], which is only
/// bound for callers holding the `storage.admin.unscoped` capability.
#[async_trait]
pub trait GroupGraphRepository: Send + Sync {
    /// Owner-scoped name lookup is REQUIRED, with no default implementation.
    /// A default that forwards to an installation-wide lookup and filters the
    /// result reintroduces cross-tenant reads for every implementor that
    /// forgets to override it (S-08). Typed repositories must filter by
    /// `owner_id` in the query itself.
    async fn get_group_by_name_for_owner(
        &self,
        name: &str,
        owner_id: &str,
    ) -> Result<Option<GroupRow>>;
    /// Owner-scoped listing is REQUIRED for the same reason: a forward-and-
    /// filter default cannot be used as a safe fallback on a request path.
    async fn list_groups_for_owner(&self, owner_id: &str, limit: usize) -> Result<Vec<GroupRow>>;
    async fn insert_group(&self, group: &GroupRow) -> Result<()>;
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
    /// The newest `limit` messages of a group, oldest first.
    ///
    /// A bounded read is a page of the *end* of the transcript, not the start:
    /// the last element is the newest message, so a read cursor or "read up to
    /// here" marker derived from the page points at the latest message. The
    /// returned rows stay in chronological order for transcripts.
    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> Result<Vec<GroupMessageRow>>;

    /// Total messages stored in a group, independent of any page limit.
    async fn count_group_messages(&self, group_id: &str) -> Result<usize>;

    /// Owner-scoped message operations are REQUIRED, with no default shim.
    /// A default that discards `owner_id`/`bot_name` and forwards to an
    /// unscoped method turns every message read/write into an IDOR for any
    /// implementor that forgets to override it. Typed repositories must
    /// enforce both the owner and (when supplied) group membership.
    async fn get_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<Option<GroupMessageRow>>;
    async fn update_group_message_content_for_owner(
        &self,
        id: &str,
        content: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool>;
    async fn update_group_message_for_owner(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool>;
    async fn delete_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> Result<bool>;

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

/// Installation-wide group/message operations extracted from
/// [`GroupGraphRepository`]. Every method here bypasses `owner_id`, so this
/// trait must only be bound for callers holding the `storage.admin.unscoped`
/// capability; normal plugin stores bind [`GroupGraphRepository`] instead and
/// therefore cannot reach any of these methods.
#[async_trait]
pub trait GroupGraphAdminRepository: Send + Sync {
    /// Installation-wide lookup; matches a name across every owner.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::get_group_by_name_for_owner on request paths"
    )]
    async fn get_group_by_name(&self, name: &str) -> Result<Option<GroupRow>>;
    /// Installation-wide listing; does not filter by owner.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::list_groups_for_owner on request paths"
    )]
    async fn list_groups(&self, parent_id: Option<&str>, limit: usize) -> Result<Vec<GroupRow>>;
    /// Installation-wide message read; no owner or membership check.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::get_group_message_for_owner on request paths"
    )]
    async fn get_group_message(&self, id: &str) -> Result<Option<GroupMessageRow>>;
    /// Installation-wide content edit; no owner or membership check.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::update_group_message_content_for_owner on request paths"
    )]
    async fn update_group_message_content(&self, id: &str, content: &str) -> Result<bool>;
    /// Installation-wide message update; no owner or membership check.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::update_group_message_for_owner on request paths"
    )]
    async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> Result<bool>;
    /// Installation-wide message delete; no owner or membership check.
    #[deprecated(
        note = "requires capability `storage.admin.unscoped`; use GroupGraphRepository::delete_group_message_for_owner on request paths"
    )]
    async fn delete_group_message(&self, id: &str) -> Result<bool>;
}
