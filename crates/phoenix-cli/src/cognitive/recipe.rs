//! `phoenix recipe` — the recipe library from the terminal.
//!
//! A recipe is a declarative, parameterized description of a repeatable agent job. This
//! command group lists them, validates them, renders them with values, compiles them into a
//! plan, and runs them.

use crate::cli::{RecipeArgs, RecipeSubcommand};
use anyhow::{bail, Result};
use phoenix_recipes::{
    list_recipes, load_recipe_verbatim, read_recipe_file, Recipe, ValidationReport,
};
pub use phoenix_recipes::RecipePlan;

/// Run `phoenix recipe`.
pub async fn run(args: RecipeArgs) -> Result<()> {
    match args.command {
        RecipeSubcommand::List { json } => list(json),
        RecipeSubcommand::Show { name, json } => show(&name, json),
        RecipeSubcommand::Validate { name } => validate(&name),
        RecipeSubcommand::Render { name, params, json } => render(&name, &params, json),
        RecipeSubcommand::Plan { name, params, json } => plan(&name, &params, json),
        RecipeSubcommand::Run {
            name,
            params,
            json,
            thread,
        } => crate::recipe_run::run(&name, &params, json, thread.as_deref()).await,
        RecipeSubcommand::Resume { run_id, json } => crate::recipe_run::resume(&run_id, json).await,
        RecipeSubcommand::Runs { thread, json } => {
            crate::recipe_run::runs(thread.as_deref(), json).await
        }
        RecipeSubcommand::Create {
            title,
            description,
            directory,
        } => create(&title, description.as_deref(), directory.as_deref()),
    }
}

/// List the recipes the search path finds.
fn list(json: bool) -> Result<()> {
    let recipes = list_recipes();
    if json {
        println!("{}", serde_json::to_string_pretty(&recipes)?);
        return Ok(());
    }
    if recipes.is_empty() {
        println!("no recipes were found.");
        println!("Searched: {}", search_summary());
        return Ok(());
    }
    println!("{:<28} {:<10} {}", "NAME", "STATE", "TITLE");
    for recipe in &recipes {
        let state = if recipe.valid { "ok" } else { "broken" };
        println!(
            "{:<28} {:<10} {}",
            recipe.name,
            state,
            recipe.title.as_deref().unwrap_or("-")
        );
        if let Some(error) = &recipe.error {
            println!("    {}", error.replace('\n', "\n    "));
        }
    }
    Ok(())
}

/// Show one recipe.
fn show(name: &str, json: bool) -> Result<()> {
    let (recipe, file) = load_recipe_verbatim(name).map_err(|error| anyhow::anyhow!("{error}"))?;
    let report = phoenix_recipes::validate_recipe(&recipe);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "path": file.file_path,
                "recipe": recipe,
                "valid": report.is_valid(),
                "errors": report.errors,
                "warnings": report.warnings,
            }))?
        );
        return Ok(());
    }
    println!("title:       {}", recipe.title);
    println!("description: {}", recipe.description);
    println!("path:        {}", file.file_path.display());
    if let Some(provider) = recipe.provider() {
        println!("provider:    {provider}");
    }
    if let Some(model) = recipe.model() {
        println!("model:       {model}");
    }
    if !recipe.parameter_keys().is_empty() {
        println!("parameters:");
        for parameter in recipe.parameter_list() {
            println!(
                "  {} ({}, {}) — {}",
                parameter.key,
                parameter.input_type.as_str(),
                parameter.requirement.as_str(),
                parameter.description
            );
        }
    }
    if !recipe
        .sub_recipes
        .as_ref()
        .unwrap_or(&Vec::new())
        .is_empty()
    {
        println!("sub-recipes:");
        for sub in recipe.sub_recipes.as_ref().expect("checked") {
            println!("  {} -> {}", sub.name, sub.path);
        }
    }
    print_report(&report);
    Ok(())
}

/// Validate one recipe.
fn validate(name: &str) -> Result<()> {
    let path =
        phoenix_recipes::find_recipe_file(name).map_err(|error| anyhow::anyhow!("{error}"))?;
    let file = read_recipe_file(&path).map_err(|error| anyhow::anyhow!("{error}"))?;
    let report = phoenix_recipes::validate_recipe_text(&file.content);
    print_report(&report);
    if !report.is_valid() {
        std::process::exit(1);
    }
    Ok(())
}

/// Render a recipe with its parameters resolved.
fn render(name: &str, params: &[String], json: bool) -> Result<()> {
    let recipe = resolve(name, params)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&recipe)?);
        return Ok(());
    }
    print!("{}", recipe.to_yaml()?);
    Ok(())
}

/// Compile a recipe into its plan.
fn plan(name: &str, params: &[String], json: bool) -> Result<()> {
    let values = parse_params(params)?;
    let plan = phoenix_recipes::loader::load_recipe_plan(name, &values)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&plan.to_plan_json())?);
        return Ok(());
    }
    println!("summary: {}", plan.summary);
    println!("steps:   {}", plan.steps.len());
    for (index, layer) in plan.layer_summary().iter().enumerate() {
        println!("  layer {index}: {}", layer.join(", "));
    }
    println!("{}", serde_json::to_string_pretty(&plan.to_graph_json())?);
    Ok(())
}

/// Create a new recipe file.
fn create(title: &str, description: Option<&str>, directory: Option<&str>) -> Result<()> {
    let directory = match directory {
        Some(directory) => std::path::PathBuf::from(directory),
        None => std::path::PathBuf::from(".phoenix/recipes"),
    };
    let recipe = Recipe::from_content(&format!(
        "title: {title}\ndescription: {}\nprompt: |\n  Describe what the recipe does.\n",
        description.unwrap_or("Describe what this recipe does.")
    ))?;
    let path = phoenix_recipes::save_recipe(&recipe, &directory)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    println!("{}", path.display());
    Ok(())
}

/// Load a recipe and resolve its parameters.
fn resolve(name: &str, params: &[String]) -> Result<Recipe> {
    let values = parse_params(params)?;
    let recipe = phoenix_recipes::load_recipe(name, &values, None)
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    Ok(recipe)
}

/// Parse `key=value` parameter arguments.
pub fn parse_params(params: &[String]) -> Result<Vec<(String, String)>> {
    let mut values = Vec::new();
    for param in params {
        let Some((key, value)) = param.split_once('=') else {
            bail!("`{param}` is not a `key=value` pair");
        };
        if key.trim().is_empty() {
            bail!("`{param}` has an empty key");
        }
        values.push((key.trim().to_string(), value.to_string()));
    }
    Ok(values)
}

/// Print a validation report.
fn print_report(report: &ValidationReport) {
    for error in &report.errors {
        eprintln!("error: {error}");
    }
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    if report.is_valid() && report.warnings.is_empty() {
        println!("ok");
    }
}

/// The directories that were searched.
fn search_summary() -> String {
    phoenix_recipes::search_directories()
        .iter()
        .map(|directory| directory.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}
