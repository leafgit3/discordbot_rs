mod agent;
mod api;
mod bot;
mod db;

use anyhow::Result;
use dotenvy::dotenv;
use tracing::info;

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    info!("Starting discord-agent-bot");

    let mongo = db::mongo::connect().await?;
    let agent = agent::Agent::build(&mongo).await?;

    tokio::try_join!(bot::start(agent), api::start())?;

    Ok(())
}
