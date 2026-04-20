pub mod commands;
pub mod events;

use anyhow::{Context, Result};
use commands::Data;
use poise::serenity_prelude as serenity;
use std::collections::HashMap;
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;

pub async fn start(agent: crate::agent::Agent) -> Result<()> {
    let token = env::var("DISCORD_TOKEN").context("DISCORD_TOKEN not set")?;
    let guild_id: Option<u64> = env::var("DISCORD_GUILD_ID").ok().and_then(|s| s.parse().ok());
    let cooldown_secs: u64 = env::var("RATE_LIMIT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: commands::all(),
            event_handler: |ctx, event, framework, data| {
                Box::pin(events::handle(ctx, event, framework, data))
            },
            ..Default::default()
        })
        .setup(move |ctx, _ready, framework| {
            Box::pin(async move {
                match guild_id {
                    Some(id) => {
                        poise::builtins::register_in_guild(
                            ctx,
                            &framework.options().commands,
                            serenity::GuildId::new(id),
                        )
                        .await?
                    }
                    None => {
                        poise::builtins::register_globally(ctx, &framework.options().commands)
                            .await?
                    }
                }
                tracing::info!("Bot ready, commands registered");
                Ok(Data {
                    agent,
                    history: Arc::new(RwLock::new(HashMap::new())),
                    cooldowns: Arc::new(RwLock::new(HashMap::new())),
                    cooldown_duration: Duration::from_secs(cooldown_secs),
                })
            })
        })
        .build();

    let intents = serenity::GatewayIntents::GUILDS
        | serenity::GatewayIntents::GUILD_MESSAGES
        | serenity::GatewayIntents::DIRECT_MESSAGES
        | serenity::GatewayIntents::MESSAGE_CONTENT;

    serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await
        .context("Failed to build serenity client")?
        .start()
        .await
        .context("Bot client error")?;

    Ok(())
}
