// Fragment of the compat Store facade (split from store.rs; public API unchanged).
// `super::*` re-exposes the parent's items: Store, parse_key, unavailable,
// and the core_records/memory_types re-exports that the original file relied on.
use super::*;
use crate::*;
use phoenix_core::PhoenixError;

impl Store {

    #[allow(unused_variables)]
    pub async fn insert_group(&self, group: &crate::groups::GroupRow) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group(group).await
    }

    #[allow(unused_variables)]
    pub async fn get_group(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        if let Ok(Some(row)) = self
            .repositories
            .group_graph
            .get_group_by_name_for_owner(id, &self.owner_id)
            .await
        {
            return Ok(Some(row));
        }
        let list = self
            .repositories
            .group_graph
            .list_groups_for_owner(&self.owner_id, 500)
            .await?;
        Ok(list
            .into_iter()
            .filter(|g| g.parent_id.is_none())
            .find(|g| g.id == id || g.name == id))
    }

    #[allow(unused_variables)]
    pub async fn get_group_by_name(
        &self,
        name: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .get_group_by_name_for_owner(name, &self.owner_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_groups(
        &self,
        parent_id: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        // The unscoped `list_groups(parent_id, limit)` applied a root/child
        // filter in the query. Reproduce it over the owner-scoped surface.
        let fetch = limit.saturating_mul(4).clamp(1, 10_000);
        let groups = self
            .repositories
            .group_graph
            .list_groups_for_owner(&self.owner_id, fetch)
            .await?;
        Ok(groups
            .into_iter()
            .filter(|group| match parent_id {
                Some(parent) => group.parent_id.as_deref() == Some(parent),
                None => group.parent_id.is_none(),
            })
            .take(limit)
            .collect())
    }

    #[allow(unused_variables)]
    pub async fn update_group(
        &self,
        id: &str,
        name: Option<&str>,
        description: Option<&str>,
        policy: Option<&str>,
        state: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group(id, name, description, policy, state)
            .await
    }

    #[allow(unused_variables)]
    pub async fn move_group(
        &self,
        id: &str,
        parent_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .move_group(id, parent_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_group(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group(id).await
    }

    #[allow(unused_variables)]
    pub async fn is_descendant(
        &self,
        candidate: &str,
        ancestor: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_descendant(candidate, ancestor)
            .await
    }

    #[allow(unused_variables)]
    pub async fn group_ancestors(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_ancestors(id).await
    }

    #[allow(unused_variables)]
    pub async fn group_descendants(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_descendants(id).await
    }

    #[allow(unused_variables)]
    pub async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .add_group_member(group_id, bot_name, role)
            .await
    }

    #[allow(unused_variables)]
    pub async fn remove_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_member(group_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn exclude_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .exclude_group_member(group_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_members(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMemberRow>> {
        self.repositories
            .group_graph
            .list_group_members(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn is_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_group_member(group_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_group_message(
        &self,
        message: &crate::groups::GroupMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_message(message)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .list_group_messages(group_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn get_group_message(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .get_group_message_for_owner(id, &self.owner_id, None)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_group_message(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_for_owner(id, status, pinned, read_at, &self.owner_id, None)
            .await
    }

    #[allow(unused_variables)]
    pub async fn update_group_message_content(
        &self,
        id: &str,
        content: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_content_for_owner(id, content, &self.owner_id, None)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_group_message(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .delete_group_message_for_owner(id, &self.owner_id, None)
            .await
    }

    /// Owner-scoped group-message operations (S-08). `bot_name`, when given,
    /// must be an active member of the message's group.
    pub async fn get_group_message_for_owner(
        &self,
        id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .get_group_message_for_owner(id, &self.owner_id, bot_name)
            .await
    }

    pub async fn update_group_message_content_for_owner(
        &self,
        id: &str,
        content: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_content_for_owner(id, content, &self.owner_id, bot_name)
            .await
    }

    pub async fn update_group_message_for_owner(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_for_owner(id, status, pinned, read_at, &self.owner_id, bot_name)
            .await
    }

    pub async fn delete_group_message_for_owner(
        &self,
        id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .delete_group_message_for_owner(id, &self.owner_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn count_group_unread(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .group_graph
            .count_group_unread(group_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .react_to_group_message(message_id, bot_name, reaction)
            .await
    }

    #[allow(unused_variables)]
    pub async fn group_message_reactions(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .group_graph
            .group_message_reactions(message_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn mark_group_message_read(
        &self,
        message_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .mark_group_message_read(message_id, bot_name)
            .await
    }

    #[allow(unused_variables)]
    pub async fn group_message_readers(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .group_message_readers(message_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .set_group_presence(group_id, bot_name, status, note)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_presence(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupPresenceRow>> {
        self.repositories
            .group_graph
            .list_group_presence(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_group_activity(
        &self,
        activity: &crate::groups::GroupActivityRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_activity(activity)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupActivityRow>> {
        self.repositories
            .group_graph
            .list_group_activity(group_id, bot_name, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn claim_group_resource(
        &self,
        id: &str,
        group_id: &str,
        bot_name: &str,
        resource: &str,
        detail: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .claim_group_resource(id, group_id, bot_name, resource, detail)
            .await
    }

    #[allow(unused_variables)]
    pub async fn release_group_claim(
        &self,
        group_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .release_group_claim(group_id, resource)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_claims(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupClaimRow>> {
        self.repositories
            .group_graph
            .list_group_claims(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn insert_group_rule(
        &self,
        rule: &crate::groups::GroupRuleRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_rule(rule).await
    }

    #[allow(unused_variables)]
    pub async fn list_group_rules(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRuleRow>> {
        self.repositories
            .group_graph
            .list_group_rules(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_group_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_rule(id).await
    }

    #[allow(unused_variables)]
    pub async fn insert_group_link(
        &self,
        link: &crate::groups::GroupLinkRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_link(link).await
    }

    #[allow(unused_variables)]
    pub async fn list_group_links(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .list_group_links(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .reorder_group_links(group_id, ordered_ids)
            .await
    }

    #[allow(unused_variables)]
    pub async fn delete_group_link(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_link(id).await
    }

    #[allow(unused_variables)]
    pub async fn append_group_event(
        &self,
        event: &crate::groups::GroupEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .group_graph
            .append_group_event(event)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_events(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupEventRow>> {
        self.repositories
            .group_graph
            .list_group_events(group_id, limit)
            .await
    }

    #[allow(unused_variables)]
    pub async fn add_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .add_group_parent(group_id, parent_id, kind)
            .await
    }

    #[allow(unused_variables)]
    pub async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_parent(group_id, parent_id, kind)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_parents(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupParentRow>> {
        self.repositories
            .group_graph
            .list_group_parents(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn authority_parent(&self, group_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .group_graph
            .authority_parent(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn visibility_parents(&self, group_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .visibility_parents(group_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn list_group_relays(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupRelayRow>> {
        self.repositories
            .group_graph
            .list_group_relays(message_id)
            .await
    }

    #[allow(unused_variables)]
    pub async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> phoenix_core::Result<crate::nested::GroupRelayRow> {
        self.repositories
            .group_graph
            .relay_group_message(message_id, from_group_id, to_group_id, max_hops)
            .await
    }

}

#[async_trait::async_trait]
impl crate::GroupGraphRepository for Store {
    async fn get_group_by_name_for_owner(
        &self,
        name: &str,
        owner_id: &str,
    ) -> phoenix_core::Result<Option<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .get_group_by_name_for_owner(name, owner_id)
            .await
    }
    async fn list_groups_for_owner(
        &self,
        owner_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
            .list_groups_for_owner(owner_id, limit)
            .await
    }
    async fn insert_group(&self, group: &crate::groups::GroupRow) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group(group).await
    }
    async fn list_groups_by_project(
        &self,
        project_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories
            .group_graph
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
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group(id, name, description, policy, state)
            .await
    }
    async fn set_group_project(
        &self,
        id: &str,
        project_id: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .set_group_project(id, project_id)
            .await
    }
    async fn move_group(&self, id: &str, parent_id: Option<&str>) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .move_group(id, parent_id)
            .await
    }
    async fn delete_group(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group(id).await
    }
    async fn is_descendant(&self, candidate: &str, ancestor: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_descendant(candidate, ancestor)
            .await
    }
    async fn group_ancestors(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_ancestors(id).await
    }
    async fn group_descendants(
        &self,
        id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRow>> {
        self.repositories.group_graph.group_descendants(id).await
    }
    async fn add_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
        role: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .add_group_member(group_id, bot_name, role)
            .await
    }
    async fn remove_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_member(group_id, bot_name)
            .await
    }
    async fn exclude_group_member(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .exclude_group_member(group_id, bot_name)
            .await
    }
    async fn list_group_members(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMemberRow>> {
        self.repositories
            .group_graph
            .list_group_members(group_id)
            .await
    }
    async fn is_group_member(&self, group_id: &str, bot_name: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .is_group_member(group_id, bot_name)
            .await
    }
    async fn insert_group_message(
        &self,
        message: &crate::groups::GroupMessageRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_message(message)
            .await
    }
    async fn list_group_messages(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .list_group_messages(group_id, limit)
            .await
    }
    async fn get_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<Option<crate::groups::GroupMessageRow>> {
        self.repositories
            .group_graph
            .get_group_message_for_owner(id, owner_id, bot_name)
            .await
    }
    async fn update_group_message_content_for_owner(
        &self,
        id: &str,
        content: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_content_for_owner(id, content, owner_id, bot_name)
            .await
    }
    async fn update_group_message_for_owner(
        &self,
        id: &str,
        status: Option<&str>,
        pinned: Option<bool>,
        read_at: Option<Option<String>>,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_message_for_owner(id, status, pinned, read_at, owner_id, bot_name)
            .await
    }
    async fn delete_group_message_for_owner(
        &self,
        id: &str,
        owner_id: &str,
        bot_name: Option<&str>,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .delete_group_message_for_owner(id, owner_id, bot_name)
            .await
    }
    async fn count_group_unread(
        &self,
        group_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<usize> {
        self.repositories
            .group_graph
            .count_group_unread(group_id, bot_name)
            .await
    }
    async fn react_to_group_message(
        &self,
        message_id: &str,
        bot_name: &str,
        reaction: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .react_to_group_message(message_id, bot_name, reaction)
            .await
    }
    async fn group_message_reactions(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<(String, String)>> {
        self.repositories
            .group_graph
            .group_message_reactions(message_id)
            .await
    }
    async fn mark_group_message_read(
        &self,
        message_id: &str,
        bot_name: &str,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .mark_group_message_read(message_id, bot_name)
            .await
    }
    async fn group_message_readers(&self, message_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .group_message_readers(message_id)
            .await
    }
    async fn set_group_presence(
        &self,
        group_id: &str,
        bot_name: &str,
        status: &str,
        note: Option<&str>,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .set_group_presence(group_id, bot_name, status, note)
            .await
    }
    async fn list_group_presence(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupPresenceRow>> {
        self.repositories
            .group_graph
            .list_group_presence(group_id)
            .await
    }
    async fn insert_group_activity(
        &self,
        activity: &crate::groups::GroupActivityRow,
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .insert_group_activity(activity)
            .await
    }
    async fn list_group_activity(
        &self,
        group_id: &str,
        bot_name: Option<&str>,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupActivityRow>> {
        self.repositories
            .group_graph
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
    ) -> phoenix_core::Result<()> {
        self.repositories
            .group_graph
            .claim_group_resource(id, group_id, bot_name, resource, detail)
            .await
    }
    async fn release_group_claim(
        &self,
        group_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .release_group_claim(group_id, resource)
            .await
    }
    async fn list_group_claims(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupClaimRow>> {
        self.repositories
            .group_graph
            .list_group_claims(group_id)
            .await
    }
    async fn claim_resource(
        &self,
        group_id: &str,
        claim_id: &str,
        resource: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .claim_resource(group_id, claim_id, resource)
            .await
    }
    async fn insert_group_rule(
        &self,
        rule: &crate::groups::GroupRuleRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_rule(rule).await
    }
    async fn list_group_rules(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupRuleRow>> {
        self.repositories
            .group_graph
            .list_group_rules(group_id)
            .await
    }
    async fn delete_group_rule(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_rule(id).await
    }
    async fn insert_group_link(
        &self,
        link: &crate::groups::GroupLinkRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_link(link).await
    }
    async fn list_group_links(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .list_group_links(group_id)
            .await
    }
    async fn reorder_group_links(
        &self,
        group_id: &str,
        ordered_ids: &[String],
    ) -> phoenix_core::Result<Vec<crate::groups::GroupLinkRow>> {
        self.repositories
            .group_graph
            .reorder_group_links(group_id, ordered_ids)
            .await
    }
    async fn delete_group_link(&self, id: &str) -> phoenix_core::Result<bool> {
        self.repositories.group_graph.delete_group_link(id).await
    }
    async fn insert_group_goal(
        &self,
        goal: &crate::groups::GroupGoalRow,
    ) -> phoenix_core::Result<()> {
        self.repositories.group_graph.insert_group_goal(goal).await
    }
    async fn list_group_goals(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupGoalRow>> {
        self.repositories
            .group_graph
            .list_group_goals(group_id)
            .await
    }
    async fn update_group_goal_state(&self, id: &str, state: &str) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .update_group_goal_state(id, state)
            .await
    }
    async fn append_group_event(
        &self,
        event: &crate::groups::GroupEventRow,
    ) -> phoenix_core::Result<i64> {
        self.repositories
            .group_graph
            .append_group_event(event)
            .await
    }
    async fn list_group_events(
        &self,
        group_id: &str,
        limit: usize,
    ) -> phoenix_core::Result<Vec<crate::groups::GroupEventRow>> {
        self.repositories
            .group_graph
            .list_group_events(group_id, limit)
            .await
    }
    async fn add_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .add_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn remove_group_parent(
        &self,
        group_id: &str,
        parent_id: &str,
        kind: &str,
    ) -> phoenix_core::Result<bool> {
        self.repositories
            .group_graph
            .remove_group_parent(group_id, parent_id, kind)
            .await
    }
    async fn list_group_parents(
        &self,
        group_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupParentRow>> {
        self.repositories
            .group_graph
            .list_group_parents(group_id)
            .await
    }
    async fn authority_parent(&self, group_id: &str) -> phoenix_core::Result<Option<String>> {
        self.repositories
            .group_graph
            .authority_parent(group_id)
            .await
    }
    async fn visibility_parents(&self, group_id: &str) -> phoenix_core::Result<Vec<String>> {
        self.repositories
            .group_graph
            .visibility_parents(group_id)
            .await
    }
    async fn list_group_relays(
        &self,
        message_id: &str,
    ) -> phoenix_core::Result<Vec<crate::nested::GroupRelayRow>> {
        self.repositories
            .group_graph
            .list_group_relays(message_id)
            .await
    }
    async fn relay_group_message(
        &self,
        message_id: &str,
        from_group_id: &str,
        to_group_id: &str,
        max_hops: usize,
    ) -> phoenix_core::Result<crate::nested::GroupRelayRow> {
        self.repositories
            .group_graph
            .relay_group_message(message_id, from_group_id, to_group_id, max_hops)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::SurrealRepositories;

    fn group_row(id: &str, name: &str, owner: &str, parent: Option<&str>) -> crate::groups::GroupRow {
        crate::groups::GroupRow {
            id: id.into(),
            name: name.into(),
            parent_id: parent.map(str::to_string),
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some(owner.into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    fn group_message(id: &str, group_id: &str, content: &str) -> crate::groups::GroupMessageRow {
        crate::groups::GroupMessageRow {
            id: id.into(),
            group_id: group_id.into(),
            from_bot: "operator".into(),
            to_bot: None,
            kind: "note".into(),
            content: content.into(),
            payload: "{}".into(),
            correlation_id: None,
            reply_to: None,
            status: "unread".into(),
            pinned: false,
            read_at: None,
            acked_at: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    /// A `Store` handed to one principal resolves every compat group method
    /// through `self.owner_id`, so it cannot read, edit or delete another
    /// owner's room or message even though the signatures are unchanged.
    #[tokio::test]
    async fn store_from_one_owner_cannot_cross_owners() {
        let repositories = SurrealRepositories::open_in_memory("owner-a")
            .await
            .expect("in-memory repositories open");
        let store_a = repositories.store_for_owner("owner-a");
        let store_b = repositories.store_for_owner("owner-b");

        store_a
            .insert_group(&group_row("grp-a", "shared", "owner-a", None))
            .await
            .expect("owner-a inserts its room");

        assert!(store_a
            .get_group_by_name("shared")
            .await
            .expect("owner-a lookup works")
            .is_some());
        assert!(store_b
            .get_group_by_name("shared")
            .await
            .expect("owner-b lookup works")
            .is_none());
        assert!(store_b
            .get_group("grp-a")
            .await
            .expect("owner-b id lookup works")
            .is_none());
        assert!(store_b
            .list_groups(None, 100)
            .await
            .expect("owner-b listing works")
            .is_empty());

        store_a
            .insert_group_message(&group_message("msg-a", "grp-a", "secret"))
            .await
            .expect("owner-a inserts a message");
        assert_eq!(
            store_a
                .get_group_message("msg-a")
                .await
                .expect("owner-a reads its message")
                .map(|row| row.content),
            Some("secret".to_string())
        );
        assert!(store_b
            .get_group_message("msg-a")
            .await
            .expect("owner-b message lookup works")
            .is_none());
        assert!(!store_b
            .update_group_message_content("msg-a", "hijacked")
            .await
            .expect("owner-b edit returns a boolean"));
        assert!(!store_b
            .update_group_message("msg-a", Some("read"), None, None)
            .await
            .expect("owner-b status edit returns a boolean"));
        assert!(!store_b
            .delete_group_message("msg-a")
            .await
            .expect("owner-b delete returns a boolean"));
        assert_eq!(
            store_a
                .get_group_message("msg-a")
                .await
                .expect("owner-a still reads its message")
                .map(|row| row.content),
            Some("secret".to_string())
        );
    }

    /// The compat `list_groups(parent_id, limit)` keeps the root/child filter
    /// that the removed unscoped method applied inside its query.
    #[tokio::test]
    async fn list_groups_keeps_root_and_child_filters_within_one_owner() {
        let repositories = SurrealRepositories::open_in_memory("owner-a")
            .await
            .expect("in-memory repositories open");
        let store = repositories.store_for_owner("owner-a");
        store
            .insert_group(&group_row("grp-root", "root", "owner-a", None))
            .await
            .expect("root room inserted");
        store
            .insert_group(&group_row(
                "grp-child",
                "child",
                "owner-a",
                Some("grp-root"),
            ))
            .await
            .expect("child room inserted");

        let roots = store.list_groups(None, 100).await.expect("root listing");
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].id, "grp-root");
        let children = store
            .list_groups(Some("grp-root"), 100)
            .await
            .expect("child listing");
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].id, "grp-child");
    }
}
