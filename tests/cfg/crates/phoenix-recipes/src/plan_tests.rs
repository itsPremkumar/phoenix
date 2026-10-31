// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-recipes\src\plan.rs
// original inline module name: tests

    use super::*;

    fn recipe(body: &str) -> Recipe {
        Recipe::from_content(&format!("title: T\ndescription: D\n{body}")).expect("parses")
    }

    #[test]
    fn explicit_steps_are_used() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: collect\n    title: Collect\n    prompt: gather\n  - id: write\n    title: Write\n    prompt: write it\n    depends_on: [collect]\n",
        ))
        .expect("compiles");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[1].depends_on, vec!["collect".to_string()]);
    }

    #[test]
    fn instructions_are_split_on_step_headings() {
        let plan = RecipePlan::from_recipe(&recipe(
            "instructions: |\n  ## Step 1: Collect\n  gather the data\n  ## Step 2: Write\n  write the report\n",
        ))
        .expect("compiles");
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(plan.steps[0].title, "Collect");
        assert_eq!(plan.steps[1].depends_on, vec!["step1".to_string()]);
    }

    #[test]
    fn the_preamble_is_kept_with_the_first_step() {
        let plan = RecipePlan::from_recipe(&recipe(
            "instructions: |\n  Shared context here.\n  ## Step 1: Collect\n  gather the data\n",
        ))
        .expect("compiles");
        assert!(plan.steps[0].description.contains("Shared context here."));
    }

    #[test]
    fn a_recipe_without_steps_becomes_one_step() {
        let plan = RecipePlan::from_recipe(&recipe("prompt: do the thing\n")).expect("compiles");
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(plan.steps[0].description, "do the thing");
    }

    #[test]
    fn a_duplicate_step_id_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: a\n    prompt: y\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("duplicate step id"));
    }

    #[test]
    fn an_unresolvable_dependency_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n    depends_on: [missing]\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("not a step of this plan"));
    }

    #[test]
    fn a_cycle_is_refused() {
        let error = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n    depends_on: [b]\n  - id: b\n    prompt: y\n    depends_on: [a]\n",
        ))
        .expect_err("refused");
        assert!(error.to_string().contains("cycle"));
    }

    #[test]
    fn parallel_steps_share_a_layer() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: b\n    prompt: y\n  - id: c\n    prompt: z\n    depends_on: [a, b]\n",
        ))
        .expect("compiles");
        assert_eq!(
            plan.layer_summary(),
            vec![
                vec!["a".to_string(), "b".to_string()],
                vec!["c".to_string()]
            ]
        );
    }

    #[test]
    fn the_plan_json_matches_phoenixs_plan_shape() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    title: A\n    prompt: does a\n",
        ))
        .expect("compiles");
        let json = plan.to_plan_json();
        let tasks = json["tasks"].as_array().expect("tasks");
        assert_eq!(tasks[0]["key"], "a");
        assert_eq!(tasks[0]["title"], "A");
        assert_eq!(tasks[0]["description"], "does a");
    }

    #[test]
    fn the_graph_json_lists_nodes_and_edges() {
        let plan = RecipePlan::from_recipe(&recipe(
            "prompt: go\nsteps:\n  - id: a\n    prompt: x\n  - id: b\n    prompt: y\n    depends_on: [a]\n",
        ))
        .expect("compiles");
        let graph = plan.to_graph_json();
        assert_eq!(graph["nodes"].as_object().expect("nodes").len(), 2);
        assert_eq!(graph["edges"].as_array().expect("edges").len(), 1);
    }
