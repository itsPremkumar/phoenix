//! DB-backed tests for the war room repository.
//!
//! Runs against an isolated database on the external SurrealDB test service
//! (see `powershell/tests/Run-IsolatedDbTests.ps1`); it never opens an embedded
//! datastore.

use phoenix_core::PhoenixError;
use phoenix_storage_surrealdb::contracts::war_rooms::{WarContribution, WarRoom};
use phoenix_storage_surrealdb::{SurrealEngine, SurrealWarRoomRepository, WarRoomRepository};

#[tokio::test]
async fn war_rooms_round_trip_contributions_and_quorum_closes_the_room() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealWarRoomRepository::new(engine);

    let room = repository
        .create_war_room("  Ship the change?  ", "any")
        .await
        .expect("war room created");
    assert_eq!(room.question, "Ship the change?", "the question is trimmed");
    assert_eq!(room.state, "open");
    assert_eq!(room.rounds, 0);
    assert!(room.closed_at.is_none());

    assert_eq!(
        repository
            .get_war_room(&room.id)
            .await
            .expect("war room read")
            .expect("war room exists"),
        room
    );
    assert_eq!(
        repository
            .list_war_rooms(Some("open"), 10)
            .await
            .expect("open rooms listed")
            .len(),
        1
    );

    let (contribution, updated, agreed) = repository
        .add_war_contribution(&room.id, "alice", "supports", "looks good")
        .await
        .expect("contribution added");
    assert!(agreed, "the `any` policy agrees on one supporting stance");
    let updated = updated.expect("the room row is returned");
    assert_eq!(updated.state, "closed");
    assert!(updated.closed_at.is_some());
    assert_eq!(updated.rounds, contribution.round);

    assert_eq!(
        repository
            .list_war_contributions(&room.id, 10)
            .await
            .expect("contributions listed"),
        vec![contribution]
    );
    assert!(repository
        .list_war_rooms(Some("open"), 10)
        .await
        .expect("open rooms listed")
        .is_empty());

    let second = repository
        .create_war_room("Keep the change?", "all")
        .await
        .expect("second war room created");
    let closed = repository
        .close_war_room(&second.id)
        .await
        .expect("war room closed");
    assert_eq!(closed.state, "closed");
    assert_eq!(
        repository
            .close_war_room(&second.id)
            .await
            .expect("closing a closed room is idempotent")
            .state,
        "closed"
    );

    assert!(repository
        .delete_war_room(&room.id)
        .await
        .expect("war room deleted"));
    assert!(!repository
        .delete_war_room(&room.id)
        .await
        .expect("second delete reports nothing"));
    assert!(repository
        .get_war_room(&room.id)
        .await
        .expect("deleted war room read")
        .is_none());
    assert!(repository
        .list_war_contributions(&room.id, 10)
        .await
        .expect("contributions after delete")
        .is_empty());
}

#[tokio::test]
async fn invalid_war_room_operations_are_rejected_and_foreign_rows_are_invisible() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealWarRoomRepository::new(engine.clone());

    // Validation errors never reach the store.
    assert!(matches!(
        repository.create_war_room("   ", "any").await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .create_war_room("A question", "bogus-policy")
            .await,
        Err(PhoenixError::Invalid(_))
    ));

    let room = repository
        .create_war_room("A question", "all")
        .await
        .expect("war room created");
    assert!(matches!(
        repository
            .add_war_contribution(&room.id, "alice", "bogus-stance", "body")
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .add_war_contribution(&room.id, "  ", "supports", "body")
            .await,
        Err(PhoenixError::Invalid(_))
    ));
    assert!(matches!(
        repository
            .add_war_contribution(&room.id, "alice", "supports", "  ")
            .await,
        Err(PhoenixError::Invalid(_))
    ));

    // A contribution to a room that does not exist is an error. The
    // transaction wrapper flattens the typed not-found into a storage error,
    // so the test documents the current variant instead of inventing one.
    assert!(matches!(
        repository
            .add_war_contribution("missing-room", "alice", "supports", "body")
            .await,
        Err(PhoenixError::Storage(_))
    ));
    assert!(matches!(
        repository.close_war_room("missing-room").await,
        Err(PhoenixError::NotFound { .. })
    ));

    // The repository is bound to its own owner; a row written for another
    // owner is neither readable nor listable. The fixture writes the row the
    // way another tenant's repository would.
    engine
        .execute(
            "CREATE type::record('war_room', 'foreign-room') SET \
             record_id = 'foreign-room', owner_id = 'owner-b', \
             question = 'foreign question', policy = 'any', state = 'open', \
             rounds = 0, created_at = type::string(time::now()), closed_at = NONE;",
        )
        .await
        .expect("foreign owner war room fixture");
    assert!(repository
        .get_war_room("foreign-room")
        .await
        .expect("foreign war room read")
        .is_none());
    assert!(repository
        .list_war_rooms(None, 100)
        .await
        .expect("all rooms listed")
        .iter()
        .all(|listed| listed.id != "foreign-room"));
}

#[tokio::test]
async fn import_legacy_is_idempotent_and_rejects_conflicts() {
    let engine = SurrealEngine::open_isolated()
        .await
        .expect("isolated engine opens");
    let repository = SurrealWarRoomRepository::new(engine);

    let legacy_room = WarRoom {
        id: "legacy-room".into(),
        question: "legacy question".into(),
        policy: "majority".into(),
        state: "open".into(),
        rounds: 0,
        created_at: "2026-01-01T00:00:00Z".into(),
        closed_at: None,
    };
    let legacy_contribution = WarContribution {
        id: "legacy-contribution".into(),
        room_id: legacy_room.id.clone(),
        round: 1,
        author: "alice".into(),
        stance: "supports".into(),
        body: "legacy body".into(),
        created_at: "2026-01-01T00:00:01Z".into(),
    };
    assert_eq!(
        repository
            .import_legacy(
                std::slice::from_ref(&legacy_room),
                std::slice::from_ref(&legacy_contribution)
            )
            .await
            .expect("legacy rows imported"),
        2
    );
    assert_eq!(
        repository
            .import_legacy(
                std::slice::from_ref(&legacy_room),
                std::slice::from_ref(&legacy_contribution)
            )
            .await
            .expect("identical import retried"),
        0
    );

    // A legacy row whose id already exists with different content is refused
    // instead of overwriting the stored row.
    let mut conflicting_room = legacy_room.clone();
    conflicting_room.question = "different question".into();
    assert!(matches!(
        repository
            .import_legacy(std::slice::from_ref(&conflicting_room), &[])
            .await,
        Err(PhoenixError::Storage(_))
    ));

    // A contribution that refers to no imported or stored room is refused.
    let orphan = WarContribution {
        id: "orphan-contribution".into(),
        room_id: "missing-room".into(),
        ..legacy_contribution
    };
    assert!(matches!(
        repository
            .import_legacy(&[], std::slice::from_ref(&orphan))
            .await,
        Err(PhoenixError::Storage(_))
    ));
}
