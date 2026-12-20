use phoenix_storage_surrealdb::{NotificationRepository, NotificationRow};
use phoenix_storage_surrealdb::{SurrealCoreStore, SurrealEngine, SurrealNotificationRepository};

fn notification(id: &str, created_at: &str) -> NotificationRow {
    NotificationRow {
        id: id.into(),
        kind: "approval".into(),
        title: format!("Review {id}"),
        body: Some("A decision is waiting".into()),
        subject: "{\"task\":\"task-1\"}".into(),
        state: "unread".into(),
        read_at: None,
        created_at: created_at.into(),
    }
}

#[tokio::test]
async fn notification_repository_round_trips_and_isolates_owners() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealNotificationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    repository
        .insert_notification(&notification("notice-1", "2026-10-24T10:00:00Z"))
        .await
        .unwrap();
    repository
        .insert_notification(&notification("notice-2", "2026-10-24T11:00:00Z"))
        .await
        .unwrap();

    assert_eq!(repository.count_unread_notifications().await.unwrap(), 2);
    let recent = repository.list_notifications(None, 1).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].id, "notice-2");
    assert_eq!(
        repository
            .list_notifications(Some("unread"), 10)
            .await
            .unwrap()
            .len(),
        2
    );

    let other_owner = repository.scoped_to("owner-b");
    assert!(other_owner
        .list_notifications(None, 10)
        .await
        .unwrap()
        .is_empty());
    assert!(!other_owner.read_notification("notice-1").await.unwrap());
    assert_eq!(repository.count_unread_notifications().await.unwrap(), 2);

    assert!(repository.read_notification("notice-1").await.unwrap());
    assert!(!repository.read_notification("notice-1").await.unwrap());
    assert_eq!(repository.count_unread_notifications().await.unwrap(), 1);
    assert_eq!(repository.read_all_notifications().await.unwrap(), 1);
    assert_eq!(repository.count_unread_notifications().await.unwrap(), 0);
}

#[tokio::test]
async fn notification_preferences_are_owner_scoped_and_upserted() {
    let engine = SurrealEngine::open_isolated().await.unwrap();
    let repository = SurrealNotificationRepository::new(SurrealCoreStore::new(engine), "owner-a");
    repository
        .set_notification_preference("approval", false, "none")
        .await
        .unwrap();
    repository
        .set_notification_preference("approval", true, "inapp")
        .await
        .unwrap();
    repository
        .set_notification_preference("failure", true, "webhook")
        .await
        .unwrap();

    let preferences = repository.list_notification_preferences().await.unwrap();
    assert_eq!(preferences.len(), 2);
    let approval = preferences
        .iter()
        .find(|row| row.kind == "approval")
        .unwrap();
    assert!(approval.enabled);
    assert_eq!(approval.channel, "inapp");

    let other_owner = repository.scoped_to("owner-b");
    assert!(other_owner
        .list_notification_preferences()
        .await
        .unwrap()
        .is_empty());
}
