use anyhow::{bail, Result};
use phoenix_config::Config;
use phoenix_memory::MemoryService;

use crate::cli::{MemoryArgs, MemorySubcommand};

pub async fn run(args: MemoryArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let memory = MemoryService::new(std::sync::Arc::new(store))
        .with_retention_days(config.memory.retention_days);
    match args.command {
        MemorySubcommand::Pending => {
            println!(
                "{}",
                serde_json::to_string_pretty(&memory.pending_proposals().await?)?
            );
        }
        MemorySubcommand::Approve(args) => match memory.approve_proposal(&args.id).await? {
            Some(id) => println!("Approved memory proposal {}; saved memory {}", args.id, id),
            None => bail!("pending memory proposal `{}` was not found", args.id),
        },
        MemorySubcommand::Reject(args) => {
            if !memory.reject_proposal(&args.id).await? {
                bail!("pending memory proposal `{}` was not found", args.id);
            }
            println!("Rejected memory proposal {}", args.id);
        }
    }
    Ok(())
}
