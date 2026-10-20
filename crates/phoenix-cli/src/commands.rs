//! `phoenix commands` — the slash-command catalog.

use anyhow::Result;
use phoenix_config::Config;

use crate::cli::{CommandsArgs, CommandsSubcommand};

pub fn run(args: CommandsArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (catalog, error) = crate::brain::command_catalog(&config);
    match args.command {
        CommandsSubcommand::List { json } => {
            if json {
                println!("{}", serde_json::to_string_pretty(&catalog.commands)?);
                return Ok(());
            }
            if let Some(message) = error {
                eprintln!("warning: {message}");
            }
            println!("catalog: {}", phoenix_brain::resolve_root(&config.commands.path).display());
            for command in &catalog.commands {
                let source = if command.built_in { "built-in" } else { "user" };
                let gate = if command.review_gate { " [review gate]" } else { "" };
                println!(
                    "/{:<20} {:<10} {}{}",
                    command.name,
                    source,
                    command.description,
                    gate
                );
            }
            println!("\n{} command(s).", catalog.len());
        }
        CommandsSubcommand::Show { name } => {
            let Some(command) = catalog.find(&name) else {
                anyhow::bail!("no command named {name:?}");
            };
            println!("name:        /{}", command.name);
            println!("description: {}", command.description);
            println!("action:      {}", command.action.as_str());
            println!("review gate: {}", command.review_gate);
            if !command.aliases.is_empty() {
                println!("aliases:     {}", command.aliases.join(", "));
            }
            if !command.prompt.is_empty() {
                println!("\nprompt:\n{}", command.prompt);
            }
        }
    }
    Ok(())
}
