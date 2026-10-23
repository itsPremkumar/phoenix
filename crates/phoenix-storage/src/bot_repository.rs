//! Backend-neutral persistence contract for workforce bots and swarms.

use async_trait::async_trait;
use phoenix_core::{PhoenixError, Result};
use std::sync::Arc;

use crate::{
    BotPatch, BotProfileRevisionRow, BotRow, BotUsageTotals, KillSwitchRow, Store, SwarmRow,
    SwarmTaskRow, WorkforceEventRow,
};

#[async_trait]
pub trait BotRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository>;

    async fn create_bot(&self, bot: &BotRow) -> Result<()>;
    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>>;
    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>>;
    async fn list_bots(&self, state: Option<&str>, limit: usize) -> Result<Vec<BotRow>>;
    async fn patch_bot(&self, id: &str, patch: &BotPatch, actor: &str) -> Result<()>;
    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<()>;
    async fn resume_bot(&self, id: &str, actor: &str) -> Result<()>;
    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>>;
    async fn bot_usage_totals(&self, bot_id: &str) -> Result<Option<BotUsageTotals>>;
    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64>;
    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>>;
    async fn get_kill_switch(&self) -> Result<Option<KillSwitchRow>>;
}

#[async_trait]
impl BotRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(ScopedSqliteBotRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_bot(&self, bot: &BotRow) -> Result<()> {
        Store::insert_bot(self, bot).await
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        Store::get_bot(self, id).await
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        Store::get_bot_by_name(self, name).await
    }

    async fn list_bots(&self, state: Option<&str>, limit: usize) -> Result<Vec<BotRow>> {
        Store::list_bots(self, state, None, limit).await
    }

    async fn patch_bot(&self, id: &str, patch: &BotPatch, actor: &str) -> Result<()> {
        Store::patch_bot(self, id, patch.clone(), actor)
            .await
            .map(|_| ())
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<()> {
        Store::pause_bot(self, id, reason, actor)
            .await
            .map(|_| ())
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<()> {
        Store::resume_bot(self, id, actor).await.map(|_| ())
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        Store::list_bot_profile_revisions(self, bot_id, limit).await
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<Option<BotUsageTotals>> {
        Store::bot_usage_totals(self, bot_id).await.map(Some)
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        Store::bot_inbox_unread_count(self, bot_id)
            .await
            .map(|count| count.max(0) as u64)
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        Store::bot_events(self, bot_id, limit).await
    }

    async fn get_kill_switch(&self) -> Result<Option<KillSwitchRow>> {
        Store::get_kill_switch(self).await.map(Some)
    }
}

struct ScopedSqliteBotRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteBotRepository {
    async fn ensure_owned(&self, id: &str) -> Result<()> {
        match self.store.resource_owner(crate::OwnedResource::Bots, id).await? {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "bot",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl BotRepository for ScopedSqliteBotRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn BotRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_bot(&self, bot: &BotRow) -> Result<()> {
        self.store.insert_bot(bot).await?;
        if !self
            .store
            .set_resource_owner(crate::OwnedResource::Bots, &bot.id, &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "bot",
                id: bot.id.clone(),
            });
        }
        Ok(())
    }

    async fn get_bot(&self, id: &str) -> Result<Option<BotRow>> {
        match self.store.resource_owner(crate::OwnedResource::Bots, id).await? {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_bot(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn get_bot_by_name(&self, name: &str) -> Result<Option<BotRow>> {
        let bot = self.store.get_bot_by_name(name).await?;
        if let Some(ref bot) = bot {
            match self.store.resource_owner(crate::OwnedResource::Bots, &bot.id).await? {
                Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                    Ok(Some(bot.clone()))
                }
                _ => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    async fn list_bots(&self, state: Option<&str>, limit: usize) -> Result<Vec<BotRow>> {
        let ids = self
            .store
            .list_owned_ids(crate::OwnedResource::Bots, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_bots(state, None, limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn patch_bot(&self, id: &str, patch: &BotPatch, actor: &str) -> Result<()> {
        self.ensure_owned(id).await?;
        self.store.patch_bot(id, patch.clone(), actor).await.map(|_| ())
    }

    async fn pause_bot(&self, id: &str, reason: &str, actor: &str) -> Result<()> {
        self.ensure_owned(id).await?;
        self.store.pause_bot(id, reason, actor).await.map(|_| ())
    }

    async fn resume_bot(&self, id: &str, actor: &str) -> Result<()> {
        self.ensure_owned(id).await?;
        self.store.resume_bot(id, actor).await.map(|_| ())
    }

    async fn list_bot_profile_revisions(
        &self,
        bot_id: &str,
        limit: usize,
    ) -> Result<Vec<BotProfileRevisionRow>> {
        self.ensure_owned(bot_id).await?;
        self.store.list_bot_profile_revisions(bot_id, limit).await
    }

    async fn bot_usage_totals(&self, bot_id: &str) -> Result<Option<BotUsageTotals>> {
        self.ensure_owned(bot_id).await?;
        self.store.bot_usage_totals(bot_id).await.map(Some)
    }

    async fn bot_inbox_unread_count(&self, bot_id: &str) -> Result<u64> {
        self.ensure_owned(bot_id).await?;
        self.store
            .bot_inbox_unread_count(bot_id)
            .await
            .map(|count| count.max(0) as u64)
    }

    async fn bot_events(&self, bot_id: &str, limit: usize) -> Result<Vec<WorkforceEventRow>> {
        self.ensure_owned(bot_id).await?;
        self.store.bot_events(bot_id, limit).await
    }

    async fn get_kill_switch(&self) -> Result<Option<KillSwitchRow>> {
        self.store.get_kill_switch().await.map(Some)
    }
}

#[async_trait]
pub trait SwarmRepository: Send + Sync {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository>;

    async fn create_swarm(&self, swarm: &SwarmRow) -> Result<()>;
    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>>;
    async fn list_swarms(&self, limit: usize) -> Result<Vec<SwarmRow>>;
    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<crate::SwarmMemberRow>>;
    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>>;
    async fn start_swarm(&self, id: &str, actor: &str) -> Result<()>;
    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()>;
    async fn settle_swarms_for_goal(&self, goal_id: &str) -> Result<()>;
}

#[async_trait]
impl SwarmRepository for Store {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(ScopedSqliteSwarmRepository {
            store: self.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_swarm(&self, swarm: &SwarmRow) -> Result<()> {
        Store::insert_swarm(self, swarm).await
    }

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        Store::get_swarm(self, id).await
    }

    async fn list_swarms(&self, limit: usize) -> Result<Vec<SwarmRow>> {
        Store::list_swarms(self, None, None, limit).await
    }

    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<crate::SwarmMemberRow>> {
        Store::list_swarm_members(self, swarm_id).await
    }

    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        Store::list_swarm_tasks(self, swarm_id).await
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<()> {
        Store::start_swarm(self, id, actor).await.map(|_| ())
    }

    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        Store::remove_swarm_member(self, swarm_id, bot_id).await
    }

    async fn settle_swarms_for_goal(&self, goal_id: &str) -> Result<()> {
        let goal: phoenix_core::GoalId = goal_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        Store::settle_swarms_for_goal(self, goal).await.map(|_| ())
    }
}

struct ScopedSqliteSwarmRepository {
    store: Store,
    owner_id: String,
}

impl ScopedSqliteSwarmRepository {
    async fn ensure_swarm_owned(&self, id: &str) -> Result<()> {
        match self.store.resource_owner(crate::OwnedResource::Swarms, id).await? {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => Ok(()),
            Some(_) | None => Err(PhoenixError::NotFound {
                entity: "swarm",
                id: id.to_string(),
            }),
        }
    }
}

#[async_trait]
impl SwarmRepository for ScopedSqliteSwarmRepository {
    fn scoped_to(&self, owner_id: &str) -> Arc<dyn SwarmRepository> {
        Arc::new(Self {
            store: self.store.clone(),
            owner_id: owner_id.to_string(),
        })
    }

    async fn create_swarm(&self, swarm: &SwarmRow) -> Result<()> {
        self.store.insert_swarm(swarm).await?;
        if !self
            .store
            .set_resource_owner(crate::OwnedResource::Swarms, &swarm.id, &self.owner_id)
            .await?
        {
            return Err(PhoenixError::NotFound {
                entity: "swarm",
                id: swarm.id.clone(),
            });
        }
        Ok(())
    }

    async fn get_swarm(&self, id: &str) -> Result<Option<SwarmRow>> {
        match self.store.resource_owner(crate::OwnedResource::Swarms, id).await? {
            Some(owner) if owner == crate::LEGACY_OWNER || owner == self.owner_id => {
                self.store.get_swarm(id).await
            }
            Some(_) | None => Ok(None),
        }
    }

    async fn list_swarms(&self, limit: usize) -> Result<Vec<SwarmRow>> {
        let ids = self
            .store
            .list_owned_ids(crate::OwnedResource::Swarms, &self.owner_id, limit)
            .await?;
        let allowed = ids.into_iter().collect::<std::collections::HashSet<_>>();
        Ok(self
            .store
            .list_swarms(None, None, limit)
            .await?
            .into_iter()
            .filter(|row| allowed.contains(&row.id))
            .collect())
    }

    async fn list_swarm_members(&self, swarm_id: &str) -> Result<Vec<crate::SwarmMemberRow>> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.list_swarm_members(swarm_id).await
    }

    async fn list_swarm_tasks(&self, swarm_id: &str) -> Result<Vec<SwarmTaskRow>> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.list_swarm_tasks(swarm_id).await
    }

    async fn start_swarm(&self, id: &str, actor: &str) -> Result<()> {
        self.ensure_swarm_owned(id).await?;
        self.store.start_swarm(id, actor).await.map(|_| ())
    }

    async fn remove_swarm_member(&self, swarm_id: &str, bot_id: &str) -> Result<()> {
        self.ensure_swarm_owned(swarm_id).await?;
        self.store.remove_swarm_member(swarm_id, bot_id).await
    }

    async fn settle_swarms_for_goal(&self, goal_id: &str) -> Result<()> {
        let goal: phoenix_core::GoalId = goal_id
            .parse()
            .map_err(|error: phoenix_core::ids::IdParseError| {
                PhoenixError::Invalid(error.to_string())
            })?;
        self.store.settle_swarms_for_goal(goal).await.map(|_| ())
    }
}
