//! The one room-key resolver shared by the `/api/groups/{name}` route families.
//!
//! `{name}` is not only a display name. The group payload publishes the
//! immutable row id as both `id` and `room_id`, and clients (the web UI
//! included) open a room with whichever key they hold. Resolving only the
//! display name made a room that `GET /api/groups` had just returned
//! unreadable through its own API. Every lookup here is owner-scoped: a key
//! resolves only inside the caller's own rooms.

use phoenix_api_kernel::AppState;
use phoenix_storage_surrealdb::GroupRow;

/// The owner-scoped listing cap the room endpoints already use elsewhere.
const ROOM_LOOKUP_LIMIT: usize = 10_000;

/// Resolve `key` (a display name or the immutable room id) to one of `owner`'s
/// rooms.
pub(crate) async fn find_group(
    state: &AppState,
    key: &str,
    owner: &str,
) -> phoenix_core::Result<Option<GroupRow>> {
    if let Some(group) = state
        .groups()
        .get_group_by_name_for_owner(key, owner)
        .await?
    {
        return Ok(Some(group));
    }
    let groups = state
        .groups()
        .list_groups_for_owner(owner, ROOM_LOOKUP_LIMIT)
        .await?;
    Ok(select_room(&groups, key))
}

/// Pick the room `key` names: the display name wins, then the immutable id.
///
/// The two are different namespaces that can collide (a room can be named like
/// another room's id), so the order is fixed rather than "whichever row the
/// listing happens to return first".
fn select_room(groups: &[GroupRow], key: &str) -> Option<GroupRow> {
    groups
        .iter()
        .find(|group| group.name == key)
        .or_else(|| groups.iter().find(|group| group.id == key))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::select_room;
    use phoenix_storage_surrealdb::GroupRow;

    fn room(id: &str, name: &str) -> GroupRow {
        GroupRow {
            id: id.to_owned(),
            name: name.to_owned(),
            parent_id: None,
            project_id: None,
            description: None,
            state: "active".into(),
            policy: "{}".into(),
            owner_id: Some("owner-a".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: None,
            archived_at: None,
        }
    }

    #[test]
    fn a_room_resolves_by_the_id_the_api_publishes_as_room_id() {
        let groups = vec![room("grp_01", "UI Loop Room"), room("grp_02", "Other")];
        assert_eq!(
            select_room(&groups, "grp_01").map(|group| group.name),
            Some("UI Loop Room".to_owned())
        );
    }

    #[test]
    fn a_room_still_resolves_by_its_display_name() {
        let groups = vec![room("grp_01", "UI Loop Room")];
        assert_eq!(
            select_room(&groups, "UI Loop Room").map(|group| group.id),
            Some("grp_01".to_owned())
        );
    }

    #[test]
    fn the_display_name_wins_when_it_collides_with_another_rooms_id() {
        let groups = vec![room("grp_01", "target"), room("target", "named-like-an-id")];
        assert_eq!(
            select_room(&groups, "target").map(|group| group.id),
            Some("grp_01".to_owned())
        );
    }

    #[test]
    fn an_unknown_key_resolves_to_nothing() {
        let groups = vec![room("grp_01", "UI Loop Room")];
        assert_eq!(select_room(&groups, "grp_missing"), None);
    }
}
