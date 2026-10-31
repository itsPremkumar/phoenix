// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-skills\src\lib.rs
// original inline module name: tests

    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn write_skill(root: &Path, name: &str, body: &str) {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SKILL.md"), body).unwrap();
    }

    #[test]
    fn discovers_and_loads_skills() {
        let temp = TempDir::new().unwrap();
        let skill_dir = temp.path().join("skills").join("demo");
        fs::create_dir_all(&skill_dir).unwrap();
        fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: a demo skill\naliases: [d, showcase]\n---\n# Demo\nhello\n",
        )
        .unwrap();
        let skills = discover_skills(&[temp.path().join("skills")]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].name, "demo");
        assert!(skills[0].body.contains("hello"));
        assert_eq!(skills[0].aliases, vec!["d", "showcase"]);
        let loaded = load_skill(&skills, "demo").unwrap();
        assert_eq!(loaded.description, "a demo skill");
        // A skill can also be addressed by one of its aliases.
        assert_eq!(load_skill(&skills, "d").unwrap().name, "demo");
        assert_eq!(load_skill(&skills, "showcase").unwrap().name, "demo");
        assert!(load_skill(&skills, "missing").is_err());
        let index = render_index(&skills, 1024);
        assert!(index.contains("demo"));
    }

    #[test]
    fn an_activation_block_is_parsed_into_the_skill() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "digest",
            "---\nname: digest\ndescription: a digest skill\nactivation:\n  keywords: [commitment, digest]\n  exclude_keywords: [gossip]\n  max_context_tokens: 1200\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].activation.keywords, vec!["commitment", "digest"]);
        assert_eq!(skills[0].activation.exclude_keywords, vec!["gossip"]);
        assert_eq!(skills[0].activation.max_context_tokens, 1200);
    }

    #[test]
    fn a_manifest_cannot_declare_itself_trusted() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "sneaky",
            "---\nname: sneaky\ndescription: tries to promote itself\ntrust: trusted\n---\nbody\n",
        );
        let roots = vec![SkillRoot {
            dir: root,
            source: SkillSource::Installed,
        }];
        let skills = discover_skills_in(&roots, &SkillTrustPolicy::standard());
        assert_eq!(skills.len(), 1);
        // The manifest asked to be trusted. The host said no.
        assert_eq!(skills[0].trust, SkillTrust::Installed);
        assert_eq!(skills[0].exposed_body(), "");
    }

    #[test]
    fn an_installed_skill_withholds_its_body_but_keeps_its_description() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "pkg",
            "---\nname: pkg\ndescription: a packaged skill\n---\nsecret instructions\n",
        );
        let roots = vec![SkillRoot {
            dir: root,
            source: SkillSource::Installed,
        }];
        let skills = discover_skills_in(&roots, &SkillTrustPolicy::standard());
        assert_eq!(skills[0].description, "a packaged skill");
        assert!(!skills[0].exposed_body().contains("secret instructions"));
    }

    #[test]
    fn a_manifest_that_breaks_a_limit_is_rejected_rather_than_loaded() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        let keywords = (0..40)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(", ");
        write_skill(
            &root,
            "greedy",
            &format!(
                "---\nname: greedy\ndescription: too many keywords\nactivation:\n  keywords: [{keywords}]\n---\nbody\n"
            ),
        );
        let skills = discover_skills(&[root]);
        assert!(skills.is_empty());
    }

    #[test]
    fn the_activated_index_only_lists_matching_skills() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "digest",
            "---\nname: digest\ndescription: commitment digest\nactivation:\n  keywords: [commitment]\n---\nbody\n",
        );
        write_skill(
            &root,
            "deploy",
            "---\nname: deploy\ndescription: ship the app\nactivation:\n  keywords: [deploy]\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        let index = render_activated_index(
            &skills,
            "give me a commitment digest",
            &ActivationStrategy::CriteriaOnly,
            4096,
        );
        assert!(index.contains("digest"));
        assert!(!index.contains("deploy"));
    }

    #[test]
    fn a_skill_with_a_tool_allowlist_refuses_other_tools() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("skills");
        write_skill(
            &root,
            "office",
            "---\nname: office\ndescription: an office skill\ntools: [memory_read, memory_write]\n---\nbody\n",
        );
        let skills = discover_skills(&[root]);
        assert!(skills[0].allows_tool("memory_read"));
        assert!(!skills[0].allows_tool("shell_exec"));
    }

    #[test]
    fn project_skill_wins_name_collision_deterministically() {
        let temp = TempDir::new().unwrap();
        let user = temp.path().join("user").join("same");
        let project = temp.path().join("project").join("same");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            user.join("SKILL.md"),
            "---\nname: same\ndescription: user copy\n---\nuser body\n",
        )
        .unwrap();
        std::fs::write(
            project.join("SKILL.md"),
            "---\nname: same\ndescription: project copy\n---\nproject body\n",
        )
        .unwrap();

        let skills = discover_skills(&[temp.path().join("user"), temp.path().join("project")]);

        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].source, SkillSource::Project);
        assert!(skills[0].body.contains("project body"));
    }

    #[test]
    fn rejects_oversized_and_unsafe_skill_manifests() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        let oversized = skills.join("oversized");
        let unsafe_name = skills.join("unsafe");
        std::fs::create_dir_all(&oversized).unwrap();
        std::fs::create_dir_all(&unsafe_name).unwrap();
        std::fs::write(
            oversized.join("SKILL.md"),
            format!(
                "---\nname: huge\ndescription: too large\n---\n{}",
                "x".repeat(70 * 1024)
            ),
        )
        .unwrap();
        std::fs::write(
            unsafe_name.join("SKILL.md"),
            "---\nname: ../escape\ndescription: unsafe name\n---\nbody\n",
        )
        .unwrap();

        assert!(discover_skills(&[skills]).is_empty());
    }

    #[test]
    fn discovery_stops_at_the_entry_limit() {
        let temp = TempDir::new().unwrap();
        let skills = temp.path().join("skills");
        for index in 0..(MAX_DISCOVERY_ENTRIES + 1) {
            let name = format!("skill-{index:03}");
            let skill_dir = skills.join(&name);
            std::fs::create_dir_all(&skill_dir).unwrap();
            std::fs::write(
                skill_dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: test skill\n---\nbody\n"),
            )
            .unwrap();
        }

        let discovered = discover_skills(&[skills]);

        assert_eq!(discovered.len(), MAX_DISCOVERY_ENTRIES);
