use anyhow::{Context, Result};
use mongodb::{Client, options::ClientOptions};
use std::env;

pub async fn connect() -> Result<Client> {
    let uri = env::var("MONGODB_URI")
        .context("MONGODB_URI not set")?;

    let options = ClientOptions::parse(&uri).await
        .context("Failed to parse MongoDB URI")?;

    let client = Client::with_options(options)
        .context("Failed to create MongoDB client")?;

    // Ping to verify connection
    client
        .database("admin")
        .run_command(mongodb::bson::doc! { "ping": 1 })
        .await
        .context("Failed to ping MongoDB")?;

    tracing::info!("Connected to MongoDB");
    Ok(client)
}

