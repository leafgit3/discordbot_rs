use anyhow::{Context, Result};
use gray_matter::{Matter, engine::YAML};
use mongodb::bson::doc;
use rig::client::{EmbeddingsClient, ProviderClient};
use rig::embeddings::EmbeddingModel;
use rig::providers::voyageai;
use serde::Deserialize;
use std::env;
use std::path::Path;
use uuid::Uuid;
use walkdir::WalkDir;

#[derive(Debug, Deserialize)]
struct Frontmatter {
    source: Option<String>,
    #[serde(rename = "emotionCategory")]
    emotion_category: Option<String>,
    #[serde(rename = "semanticSummary")]
    semantic_summary: Option<String>,
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt().init();

    let data_dir = env::args().nth(1).unwrap_or_else(|| "data".to_string());
    let data_path = Path::new(&data_dir);
    anyhow::ensure!(data_path.exists(), "data directory '{}' not found — create it and copy your files in", data_dir);

    let mongo_uri = env::var("MONGODB_URI").context("MONGODB_URI not set")?;
    let db_name = env::var("MONGODB_DATABASE").unwrap_or_else(|_| "agent_bot".to_string());
    let coll_name = env::var("MONGODB_COLLECTION").unwrap_or_else(|_| "corpus".to_string());
    let voyage_key = env::var("EMBEDDING_API_KEY").context("EMBEDDING_API_KEY not set")?;

    let mongo = mongodb::Client::with_uri_str(&mongo_uri).await?;
    let collection = mongo
        .database(&db_name)
        .collection::<mongodb::bson::Document>(&coll_name);

    let voyage = voyageai::Client::new(&voyage_key).context("Failed to build VoyageAI client")?;
    let model = voyage.embedding_model("voyage-4-lite");

    let matter = Matter::<YAML>::new();

    // Collect all .md files
    let files: Vec<_> = WalkDir::new(data_path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "md").unwrap_or(false))
        .collect();

    tracing::info!("Found {} markdown files in '{}'", files.len(), data_dir);

    let mut ingested = 0;
    let mut skipped = 0;

    for entry in &files {
        let path = entry.path();
        let raw = std::fs::read_to_string(path)?;

        let parsed = matter.parse(&raw);

        let fm: Frontmatter = match parsed.data {
            Some(data) => data.deserialize().unwrap_or(Frontmatter {
                source: None,
                emotion_category: None,
                semantic_summary: None,
            }),
            None => Frontmatter {
                source: None,
                emotion_category: None,
                semantic_summary: None,
            },
        };

        // Body is everything after the frontmatter
        let body = parsed.content.trim().to_string();
        if body.is_empty() {
            skipped += 1;
            continue;
        }

        // What gets embedded: semantic summary (if present) + body
        let embed_text = match &fm.semantic_summary {
            Some(summary) => format!("{}\n\n{}", summary, body),
            None => body.clone(),
        };

        let source = fm.source.unwrap_or_else(|| {
            path.strip_prefix(data_path)
                .unwrap_or(path)
                .to_string_lossy()
                .to_string()
        });

        let category = fm.emotion_category.unwrap_or_else(|| "general".to_string());

        // Embed
        let embedding = model
            .embed_text(&embed_text)
            .await
            .context("Embedding failed")?;

        let vec = embedding.vec;

        let embedding_bson: Vec<_> = vec.iter().map(|&v| mongodb::bson::Bson::Double(v)).collect();

        // Upsert by source path so re-runs are safe
        let filter = doc! { "source": &source };
        let update = doc! {
            "$set": {
                "source": &source,
                "category": &category,
                "text": &body,
                "embedding": embedding_bson,
            },
            "$setOnInsert": {
                "_id": Uuid::new_v4().to_string(),
            }
        };

        collection
            .update_one(filter, update)
            .upsert(true)
            .await
            .context("MongoDB upsert failed")?;

        ingested += 1;
        if ingested % 25 == 0 {
            tracing::info!("Progress: {}/{}", ingested, files.len());
        }
    }

    tracing::info!(
        "Done. {} ingested, {} skipped (empty body). Collection: {}.{}",
        ingested, skipped, db_name, coll_name
    );

    Ok(())
}
