use anyhow::Result;
use axum::{Router, routing::get};
use std::env;

async fn health() -> &'static str {
    "ok"
}

pub async fn start() -> Result<()> {
    let port: u16 = env::var("API_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);

    let app = Router::new().route("/health", get(health));
    let addr = format!("0.0.0.0:{}", port);

    tracing::info!("API listening on {}", addr);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}
