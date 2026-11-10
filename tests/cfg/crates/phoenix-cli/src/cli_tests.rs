// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-cli\src\cli.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn plugins_verify_parses_optional_catalog_and_root_paths() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "plugins",
            "verify",
            "my-plugin",
            "--root",
            "C:/phoenix/plugins",
            "--catalog",
            "C:/phoenix/plugins/catalog.toml",
        ])
        .unwrap();
        let Some(Command::Plugins(args)) = cli.command else {
            panic!("expected plugins command");
        };
        let Some(PluginsSubcommand::Verify { id, root, catalog }) = args.command else {
            panic!("expected plugins verify");
        };
        assert_eq!(id, "my-plugin");
        assert_eq!(root, Some(PathBuf::from("C:/phoenix/plugins")));
        assert_eq!(
            catalog,
            Some(PathBuf::from("C:/phoenix/plugins/catalog.toml"))
        );
    }

    #[test]
    fn the_service_command_parses_its_verbs() {
        let cli = Cli::try_parse_from(["phoenix", "service", "install", "--system"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Install {
            system,
            no_start,
            print_only,
            with_tray,
        } = args.command
        else {
            panic!("expected service install");
        };
        assert!(system, "the machine-wide registration was asked for");
        assert!(!no_start);
        assert!(!print_only);
        assert!(!with_tray);

        let cli = Cli::try_parse_from(["phoenix", "svc", "status", "--json"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Status { json } = args.command else {
            panic!("expected service status");
        };
        assert!(json);

        let cli = Cli::try_parse_from(["phoenix", "service", "run", "--no-restart"]).unwrap();
        let Some(Command::Service(args)) = cli.command else {
            panic!("expected service");
        };
        let ServiceSubcommand::Run { no_restart } = args.command else {
            panic!("expected service run");
        };
        assert!(no_restart);
    }

    #[test]
    fn apply_parses_a_task_id_and_working_directory() {
        let cli = Cli::try_parse_from(["phoenix", "apply", "task-123", "-C", "."]).unwrap();
        let Some(Command::Apply(args)) = cli.command else {
            panic!("expected apply");
        };
        assert_eq!(args.task_id, "task-123");
        assert_eq!(args.cd, Some(PathBuf::from(".")));
        assert!(!args.ignore_user_config);
        assert!(!args.strict_config);
    }

    #[test]
    fn kanban_parses_its_board_verbs() {
        let cli = Cli::try_parse_from(["phoenix", "kanban", "list", "--goal", "goal-1", "--json"])
            .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::List(list) = args.command else {
            panic!("expected kanban list");
        };
        assert_eq!(list.goal.as_deref(), Some("goal-1"));
        assert!(list.json);

        let cli = Cli::try_parse_from([
            "phoenix",
            "kanban",
            "add",
            "Write the report",
            "--goal-title",
            "Docs",
            "--priority",
            "3",
        ])
        .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Add(add) = args.command else {
            panic!("expected kanban add");
        };
        assert_eq!(add.title, "Write the report");
        assert_eq!(add.goal_title.as_deref(), Some("Docs"));
        assert_eq!(add.priority, 3);
        assert_eq!(add.state, "pending");

        let cli = Cli::try_parse_from(["phoenix", "kanban", "move", "task-1", "ready"]).unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Move(moved) = args.command else {
            panic!("expected kanban move");
        };
        assert_eq!(moved.task, "task-1");
        assert_eq!(moved.state, "ready");

        let cli =
            Cli::try_parse_from(["phoenix", "kanban", "assign", "task-1", "--owner", "bot-a"])
                .unwrap();
        let Some(Command::Kanban(args)) = cli.command else {
            panic!("expected kanban");
        };
        let KanbanSubcommand::Assign(assign) = args.command else {
            panic!("expected kanban assign");
        };
        assert_eq!(assign.owner.as_deref(), Some("bot-a"));
        assert!(!assign.clear);
    }

    #[test]
    fn exec_accepts_the_codex_compatibility_flags() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "exec",
            "fix the failing test",
            "--json",
            "--color",
            "never",
            "--sandbox",
            "read-only",
            "--skip-git-repo-check",
            "--strict-config",
            "--ignore-rules",
            "-m",
            "coder",
            "-C",
            ".",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.prompt.as_deref(), Some("fix the failing test"));
        assert!(args.json);
        assert_eq!(args.color, ColorChoice::Never);
        assert_eq!(args.sandbox, Some(SandboxMode::ReadOnly));
        assert!(args.skip_git_repo_check);
        assert!(args.strict_config);
        assert!(args.ignore_rules);
        assert_eq!(args.model.as_deref(), Some("coder"));
    }

    #[test]
    fn exec_alias_and_dangerous_alias_resolve() {
        let cli = Cli::try_parse_from(["phoenix", "e", "hi", "--yolo"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.bypass_approvals_and_sandbox);
    }

    #[test]
    fn approve_for_me_conflicts_with_sandbox_and_bypass_flags() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--approve-for-me"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.approve_for_me);

        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--not-so-yolo"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.approve_for_me);

        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "--approve-for-me",
            "-s",
            "read-only"
        ])
        .is_err());
        assert!(Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "--approve-for-me",
            "--dangerously-bypass-approvals-and-sandbox"
        ])
        .is_err());
    }

    #[test]
    fn experimental_json_alias_is_accepted() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "--experimental-json"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert!(args.json);
    }

    #[test]
    fn sandbox_modes_use_kebab_case_values() {
        let cli = Cli::try_parse_from(["phoenix", "exec", "hi", "-s", "workspace-write"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.sandbox, Some(SandboxMode::WorkspaceWrite));
        assert!(Cli::try_parse_from(["phoenix", "exec", "hi", "-s", "workspace_write"]).is_err());
    }

    #[test]
    fn no_subcommand_means_server_default() {
        let cli = Cli::try_parse_from(["phoenix"]).unwrap();
        assert!(cli.command.is_none());
    }

    #[test]
    fn interop_and_config_flags_parse() {
        let cli = Cli::try_parse_from([
            "phoenix",
            "exec",
            "hi",
            "-c",
            "security.read_only=true",
            "--add-dir",
            ".",
            "-p",
            "fast",
            "--oss",
        ])
        .unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.config_overrides, vec!["security.read_only=true"]);
        assert_eq!(args.add_dirs, vec![PathBuf::from(".")]);
        assert_eq!(args.profile.as_deref(), Some("fast"));
        assert!(args.oss);

        let cli =
            Cli::try_parse_from(["phoenix", "exec", "hi", "--local-provider", "lmstudio"]).unwrap();
        let Some(Command::Exec(args)) = cli.command else {
            panic!("expected exec");
        };
        assert_eq!(args.local_provider, Some(LocalProvider::Lmstudio));

        let cli = Cli::try_parse_from(["phoenix", "mcp", "list", "--json"]).unwrap();
        let Some(Command::Mcp(args)) = cli.command else {
            panic!("expected mcp");
        };
        let McpSubcommand::List(list) = args.command else {
            panic!("expected list");
        };
        assert!(list.json);

        assert!(matches!(
            Cli::try_parse_from(["phoenix", "app-server"])
                .unwrap()
                .command,
            Some(Command::AppServer(_))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "app-server", "--print-startup-config"])
                .unwrap()
                .command,
            Some(Command::AppServer(AppServerArgs {
                print_startup_config: true,
                client: false,
                contracts: false,
                daemon: None
            }))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "login", "--provider", "openai"])
                .unwrap()
                .command,
            Some(Command::Login(_))
        ));
    }

    #[test]
    fn sandbox_subcommands_parse() {
        let cli = Cli::try_parse_from(["phoenix", "sandbox", "status", "--json"]).unwrap();
        let Some(Command::Sandbox(args)) = cli.command else {
            panic!("expected sandbox");
        };
        let SandboxSubcommand::Status(status) = args.command else {
            panic!("expected status");
        };
        assert!(status.json);

        assert!(matches!(
            Cli::try_parse_from(["phoenix", "sandbox", "setup"])
                .unwrap()
                .command,
            Some(Command::Sandbox(SandboxArgs {
                command: SandboxSubcommand::Setup(SandboxSetupArgs { elevated: false })
            }))
        ));
        assert!(matches!(
            Cli::try_parse_from(["phoenix", "sandbox", "setup", "--elevated"])
                .unwrap()
                .command,
            Some(Command::Sandbox(SandboxArgs {
                command: SandboxSubcommand::Setup(SandboxSetupArgs { elevated: true })
            }))
        ));

        let cli = Cli::try_parse_from([
            "phoenix",
            "sandbox",
            "run",
            "--sandbox",
            "read-only",
            "-C",
            ".",
            "--",
            "cargo",
            "--offline",
            "build",
        ])
        .unwrap();
        let Some(Command::Sandbox(args)) = cli.command else {
            panic!("expected sandbox");
        };
        let SandboxSubcommand::Run(run) = args.command else {
            panic!("expected run");
        };
        assert_eq!(run.scope, Some(SandboxMode::ReadOnly));
        assert_eq!(run.cd.as_deref(), Some(std::path::Path::new(".")));
        assert_eq!(run.command, vec!["cargo", "--offline", "build"]);

        assert!(Cli::try_parse_from(["phoenix", "sandbox", "run"]).is_err());
