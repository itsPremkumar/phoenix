    use super::*;
    use tempfile::tempdir;

    async fn svc() -> MemoryService {
        let dir = tempdir().unwrap();
        let store = Arc::new(Store::new(&dir.path().join("m.db")).unwrap());
        MemoryService::new(store)
    }

    #[tokio::test]
    async fn rejects_invalid_memory_values_before_persistence() {
        let service = svc().await;
        let error = service
            .add(
                "semantic",
                "workspace",
                "bad",
                None::<String>,
                &[],
                2.0,
                0.5,
            )
            .await
            .unwrap_err();
        assert!(matches!(error, phoenix_core::PhoenixError::Invalid(_)));
        assert!(service.list("workspace", 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn configured_retention_assigns_expiry_to_new_records() {
        let service = svc().await.with_retention_days(30);
        let id = service
            .add(
                "semantic",
                "workspace",
                "expires according to local policy",
                None::<String>,
                &[],
                0.5,
                0.5,
            )
            .await
            .unwrap();
        let item = service.get(&id).await.unwrap().unwrap();
        let remaining = chrono::DateTime::parse_from_rfc3339(item.expires_at.as_deref().unwrap())
            .unwrap()
            .with_timezone(&chrono::Utc)
            - chrono::Utc::now();
        assert!(remaining.num_days() >= 29);
        assert!(remaining.num_days() <= 30);
    }

    #[tokio::test]
    async fn the_tree_groups_by_scope_kind_and_tag() {
        let s = svc().await;
        s.add(
            "semantic",
            "workspace",
            "a note about the router",
            None::<String>,
            &["router"],
            0.5,
            0.5,
        )
        .await
        .unwrap();
        s.add(
            "episodic",
            "workspace",
            "a second note about the router",
            None::<String>,
            &["router"],
            0.5,
            0.5,
        )
        .await
        .unwrap();
        s.add(
            "semantic",
            "private",
            "a note elsewhere",
            None::<String>,
            &[],
            0.5,
            0.5,
        )
        .await
        .unwrap();

        let tree = s.tree(None, 3, 100).await.unwrap();
        assert_eq!(tree.count, 3);
        let scopes: Vec<&str> = tree
            .children
            .iter()
            .map(|node| node.label.as_str())
            .collect();
        assert!(scopes.contains(&"workspace"));
        assert!(scopes.contains(&"private"));

        let workspace = tree
            .children
            .iter()
            .find(|node| node.label == "workspace")
            .unwrap();
        assert_eq!(workspace.count, 2);
        assert_eq!(workspace.children.len(), 2, "one node per kind");

        let rendered = render_tree(&tree, 3);
        assert!(rendered.contains("workspace (2)"));
        assert!(rendered.contains("semantic (1)"));
        assert!(rendered.contains("router (1)"));
        // Depth 3 stops before the items.
        assert!(!rendered.contains("untagged") || !rendered.contains("item"));
    }

    #[tokio::test]
    async fn the_tree_is_bounded_by_depth() {
        let s = svc().await;
        s.add("semantic", "workspace", "x", None::<String>, &[], 0.5, 0.5)
            .await
            .unwrap();
        let tree = s.tree(None, 1, 10).await.unwrap();
        // At depth one the scope nodes exist but have no children.
        assert!(tree.children.iter().all(|node| node.children.is_empty()));
    }

    #[test]
    fn cosine_rejects_non_finite_or_oversized_vectors() {
        assert_eq!(service::cosine(&[1.0, f32::NAN], &[1.0, 2.0]), 0.0);
        assert_eq!(service::cosine(&vec![1.0; 8193], &vec![1.0; 8193]), 0.0);
        assert!((service::cosine(&[1.0, 1.0], &[1.0, 1.0]) - 1.0).abs() < 1e-12);
    }

    #[tokio::test]
    async fn context_for_assembles_prompt() {
        let s = svc().await;
        s.add(
            "semantic",
            "workspace",
            "Detail A about the project",
            None::<String>,
            &["a"],
            0.5,
            1.0,
        )
        .await
        .unwrap();
        s.add(
            "semantic",
            "workspace",
            "Detail B about the project",
            None::<String>,
            &["b"],
            0.8,
            1.0,
        )
        .await
        .unwrap();
        let ctx = s.context_for("project", 5).await.unwrap();
        assert!(ctx.contains("Detail A"));
        assert!(ctx.contains("Detail B"));
    }

    #[tokio::test]
    async fn forget_removes_item() {
        let s = svc().await;
        let id = s
            .add(
                "semantic",
                "workspace",
                "ephemeral",
                None::<String>,
                &[],
                0.5,
                1.0,
            )
            .await
            .unwrap();
        s.forget(&id).await.unwrap();
        let hits = s.search("ephemeral", None, 5).await.unwrap();
        assert!(hits.is_empty());
    }
}
