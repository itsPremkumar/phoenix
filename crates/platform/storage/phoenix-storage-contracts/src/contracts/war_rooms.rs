use phoenix_core::Result;

#[async_trait::async_trait]
pub trait WarRoomRepository: Send + Sync {
    async fn create_war_room(&self, question: &str, policy: &str) -> Result<WarRoom>;
    async fn get_war_room(&self, id: &str) -> Result<Option<WarRoom>>;
    async fn list_war_rooms(
        &self,
        state_filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WarRoom>>;
    async fn list_war_contributions(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<Vec<WarContribution>>;
    async fn add_war_contribution(
        &self,
        room_id: &str,
        author: &str,
        stance: &str,
        body: &str,
    ) -> Result<(WarContribution, Option<WarRoom>, bool)>;
    async fn close_war_room(&self, id: &str) -> Result<WarRoom>;
    /// Remove one room and every contribution recorded in it.
    ///
    /// Returns `false` when no room with this id exists for the owner, so the
    /// route can answer a typed 404 instead of inventing a successful delete.
    async fn delete_war_room(&self, id: &str) -> Result<bool>;
    async fn import_legacy(
        &self,
        rooms: &[WarRoom],
        contributions: &[WarContribution],
    ) -> Result<usize>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarRoom {
    pub id: String,
    pub question: String,
    pub policy: String,
    pub state: String,
    pub rounds: i64,
    pub created_at: String,
    pub closed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WarContribution {
    pub id: String,
    pub room_id: String,
    pub round: i64,
    pub author: String,
    pub stance: String,
    pub body: String,
    pub created_at: String,
}

pub fn quorum_met(policy: &str, current_round: &[&WarContribution], new_stance: &str) -> bool {
    let supporting = current_round
        .iter()
        .filter(|contribution| contribution.stance == "supports")
        .count()
        + usize::from(new_stance == "supports");
    let total = current_round.len() + 1;
    match policy {
        "any" => supporting > 0,
        "majority" => supporting * 2 > total,
        "supermajority" => supporting * 3 >= total * 2,
        "all" => supporting == total,
        _ => false,
    }
}
