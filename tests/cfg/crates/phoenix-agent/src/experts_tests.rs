// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-agent\src\experts.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn a_task_is_routed_to_the_expert_that_matches_it() {
        let panel = default_panel();
        let routings = panel.route("audit the sql pipeline for vulnerabilities");
        assert!(!routings.is_empty());
        assert_eq!(routings[0].expert_id, "security");
        assert!(routings[0].matched.contains(&"security".to_string()));
    }

    #[test]
    fn a_task_that_matches_nobody_is_routed_to_nobody() {
        let panel = default_panel();
        assert!(panel.route("zzz").is_empty());
    }

    #[test]
    fn a_disabled_expert_is_not_routed_to() {
        let mut panel = default_panel();
        assert!(panel.set_enabled("security", false));
        let routings = panel.route("audit the security of the compiler");
        assert!(routings
            .iter()
            .all(|routing| routing.expert_id != "security"));
    }

    #[test]
    fn an_expert_that_is_added_twice_replaces_the_first() {
        let mut panel = ExpertPanel::new();
        panel.add(Expert::new("a", "A", "one", vec![])).unwrap();
        panel
            .add(Expert::new("a", "A again", "two", vec![]))
            .unwrap();
        assert_eq!(panel.experts.len(), 1);
        assert_eq!(panel.expert("a").unwrap().domain, "two");
    }

    #[test]
    fn an_expert_without_a_name_is_refused() {
        let mut panel = ExpertPanel::new();
        assert!(panel.add(Expert::new("a", "  ", "one", vec![])).is_err());
    }

    #[test]
    fn the_routing_does_not_depend_on_the_order_the_experts_were_added() {
        let mut panel = default_panel();
        panel.experts.reverse();
        let routings = panel.route("audit the sql pipeline");
        let ids: Vec<&str> = routings.iter().map(|r| r.expert_id.as_str()).collect();
        assert_eq!(ids[0], "security");
    }

    #[tokio::test]
    async fn the_managed_catalog_shares_mutations_across_service_clones() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(phoenix_storage::Store::new(&directory.path().join("experts.db")).unwrap());
        let service = ExpertPanelService::new(store);
        service.initialize(default_panel()).await.unwrap();
        let clone = service.clone();
        clone
            .add(Expert::new("surreal", "SurrealDB Specialist", "surrealdb", vec!["database".into()]))
            .await
            .unwrap();
        let panel = service.snapshot().await;
        assert!(panel.expert("surreal").is_some());
        assert!(service.route("review the surrealdb database schema").await.unwrap().iter().any(|route| route.expert_id == "surreal"));
        assert!(service.remove("surreal").await.unwrap().is_some());
        assert!(clone.snapshot().await.unwrap().expert("surreal").is_none());
    }

    #[tokio::test]
    async fn initializing_an_existing_catalog_never_overwrites_operator_edits() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("expert-restart.db");
        let store = Arc::new(phoenix_storage::Store::new(&database).unwrap());
        let first_process = ExpertPanelService::new(store.clone());
        first_process.initialize(default_panel()).await.unwrap();
        first_process
            .add(Expert::new("custom", "Custom Expert", "custom", vec!["specialty".into()]))
            .await
            .unwrap();

        let next_process = ExpertPanelService::new(store);
        next_process.initialize(default_panel()).await.unwrap();
        let restored = next_process.snapshot().await.unwrap();
        assert!(restored.expert("custom").is_some());
        assert_eq!(restored.expert("security").unwrap().priority, 100);
    }

    #[tokio::test]
    async fn an_operator_can_remove_every_expert_without_startup_reseeding_them() {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(phoenix_storage::Store::new(&directory.path().join("empty.db")).unwrap());
        let service = ExpertPanelService::new(store.clone());
        service.initialize(default_panel()).await.unwrap();
        for expert in service.snapshot().await.unwrap().experts {
            service.remove(&expert.id).await.unwrap();
        }

        let restarted = ExpertPanelService::new(store);
        restarted.initialize(default_panel()).await.unwrap();
        assert!(restarted.snapshot().await.unwrap().experts.is_empty());
    }
