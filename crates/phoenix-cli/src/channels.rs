//! `phoenix channels` — the messaging-channel surface.

use anyhow::{bail, Result};
use phoenix_config::Config;

use crate::cli::{ChannelArgs, ChannelSubcommand};

pub async fn run(args: ChannelArgs) -> Result<()> {
    let config = Config::load().unwrap_or_default();
    let (store, _) = crate::exec::open_store(&config, false)?;
    let manager = phoenix_api::build_channel_manager(store.clone(), &config);
    let manager = manager.read().await;
    match args.command {
        ChannelSubcommand::List { json } => {
            let health = manager.health().await;
            if json {
                println!("{}", serde_json::to_string_pretty(&health)?);
                return Ok(());
            }
            if health.is_empty() {
                println!("No channels are configured.");
                return Ok(());
            }
            for (id, status) in health {
                let config = manager.config(&id);
                println!(
                    "{:<12} {:<12} {:<10} allowed: {}",
                    id,
                    status.as_str(),
                    config.map(|c| c.enabled).unwrap_or(false),
                    config.map(|c| c.allowed_users.len()).unwrap_or(0)
                );
            }
        }
        ChannelSubcommand::Health => {
            for (id, status) in manager.health().await {
                println!("{id:<12} {}", status.as_str());
            }
        }
        ChannelSubcommand::Bindings => {
            let bindings = store.list_channel_bindings().await?;
            if bindings.is_empty() {
                println!("No channel is bound to a thread.");
                return Ok(());
            }
            for binding in bindings {
                println!(
                    "{:<12} {:<24} {}  {}",
                    binding.channel,
                    binding.chat_id,
                    binding.thread_id,
                    if binding.active { "active" } else { "inactive" }
                );
            }
        }
        ChannelSubcommand::Send {
            channel,
            chat_id,
            text,
            markdown,
        } => {
            let target = phoenix_channels::ChannelTarget::new(channel.clone(), chat_id.clone());
            let message = if markdown {
                phoenix_channels::OutboundMessage::Markdown { text }
            } else {
                phoenix_channels::OutboundMessage::Text { text }
            };
            match manager.deliver(&target, &message).await {
                Ok(receipt) => println!(
                    "Delivered to {channel}:{chat_id} ({})",
                    receipt.message_id.unwrap_or_else(|| "-".into())
                ),
                Err(error) => bail!("the message was not delivered: {error}"),
            }
        }
        ChannelSubcommand::Messages {
            channel,
            chat_id,
        } => {
            let messages = store.list_channel_messages(&channel, &chat_id, 100).await?;
            if messages.is_empty() {
                println!("No messages in {channel}:{chat_id}.");
                return Ok(());
            }
            for message in messages {
                println!(
                    "{:<38} {:<10} {:<10} {}",
                    message.id,
                    message.direction,
                    message.status,
                    message.body.unwrap_or_default()
                );
            }
        }
    }
    Ok(())
}
