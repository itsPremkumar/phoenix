// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cognition\src\plugins\plugin.rs
// original inline module name: tests

    use phoenix_plugins::{PluginActivation, PluginHost, PluginSet};

    use super::*;

    #[tokio::test]
    async fn mounts_the_cognition_service_without_opening_a_second_engine() {
        let engine = phoenix_storage_surrealdb::engine::SurrealEngine::open_in_memory()
            .await
            .unwrap();
        let service = CognitionService::new(
            engine.clone(),
            phoenix_config::CognitionConfig::default(),
            crate::OwnerScope {
                owner_id: "owner-a".into(),
                scope: "workspace".into(),
            },
            "agent-a",
        );
        let family = CognitionPlugin::builtin_plugins(service).unwrap();
        let mut plugins = PluginSet::new();
        for plugin in family {
            let id = plugin.manifest().id;
            plugins.register(plugin).unwrap();
            let mut activation = PluginActivation::default();
            activation.grants.insert("services.register".into());
            plugins.configure(&id, activation).unwrap();
        }

        let mut host = PluginHost::new();
        plugins.mount(&mut host).await.unwrap();
        let hosted = host
            .service::<CognitionService>(CognitionPlugin::SERVICE)
            .unwrap();
        assert!(hosted.config().enabled);
        assert_eq!(hosted.repo().engine().namespace(), engine.namespace());
        assert!(host
            .service::<CognitionContextCapability>(CognitionPlugin::CONTEXT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCaptureCapability>(CognitionPlugin::CAPTURE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionDreamCapability>(CognitionPlugin::DREAM_SERVICE)
            .is_ok());
        let working = host
            .service::<CognitionWorkingCapability>(CognitionPlugin::WORKING_SERVICE)
            .unwrap();
        working.push("plugin-test", "working memory capability is active", true).await;
        assert!(working.render(256).await.contains("working memory capability is active"));
        assert!(host
            .service::<CognitionSearchCapability>(CognitionPlugin::SEARCH_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionGraphCapability>(CognitionPlugin::GRAPH_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionProspectiveCapability>(CognitionPlugin::PROSPECTIVE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionBlackboardCapability>(CognitionPlugin::BLACKBOARD_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHandoffCapability>(CognitionPlugin::HANDOFF_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionProfileCapability>(CognitionPlugin::PROFILE_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionMetamemoryCapability>(CognitionPlugin::METAMEMORY_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionAffectCapability>(CognitionPlugin::AFFECT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionBanditCapability>(CognitionPlugin::BANDIT_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHippoCapability>(CognitionPlugin::HIPPO_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionCommunitiesCapability>(CognitionPlugin::COMMUNITIES_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionHierarchyCapability>(CognitionPlugin::HIERARCHY_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionReflectionCapability>(CognitionPlugin::REFLECTION_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionForgettingCapability>(CognitionPlugin::FORGETTING_SERVICE)
            .is_ok());
        assert!(host
            .service::<CognitionSkillsCapability>(CognitionPlugin::SKILLS_SERVICE)
            .is_ok());
        assert!(host.service::<CognitionMemoryOsCapability>(CognitionPlugin::MEMORY_OS_SERVICE).is_ok());
        assert!(host.service::<CognitionCausalityCapability>(CognitionPlugin::CAUSALITY_SERVICE).is_ok());
        assert!(host.service::<CognitionZettelCapability>(CognitionPlugin::ZETTEL_SERVICE).is_ok());
        assert!(host.service::<CognitionCompressionCapability>(CognitionPlugin::COMPRESSION_SERVICE).is_ok());
        assert!(host.service::<CognitionPortableCapability>(CognitionPlugin::PORTABLE_SERVICE).is_ok());
        assert!(host.service::<CognitionToolsCapability>(CognitionPlugin::TOOLS_SERVICE).is_ok());
        assert!(host.service::<CognitionToMindCapability>(CognitionPlugin::TOMIND_SERVICE).is_ok());
        host.shutdown().await.unwrap();
    }
