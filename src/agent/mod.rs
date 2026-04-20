use anyhow::{Context, Result};
use mongodb::Client;
use rig::completion::{Chat, Message};
use rig::client::{EmbeddingsClient, CompletionClient as _};
use rig::providers::{openai, voyageai};
use rig::vector_store::{VectorSearchRequest, VectorStoreIndexDyn};
use rig_mongodb::{MongoDbVectorIndex, SearchParams};
use std::env;

pub struct Agent {
    inner: rig::agent::Agent<openai::completion::CompletionModel>,
    index: Box<dyn VectorStoreIndexDyn>,
    top_k: usize,
    pub model_id: String,
}

impl Agent {
    pub async fn build(mongo: &Client) -> Result<Self> {
        let voyage_key = env::var("EMBEDDING_API_KEY").context("EMBEDDING_API_KEY not set")?;

        let db = env::var("MONGODB_DATABASE").unwrap_or_else(|_| "agent_bot".to_string());
        let coll_name = env::var("MONGODB_COLLECTION").unwrap_or_else(|_| "corpus".to_string());
        let index_name =
            env::var("VECTOR_INDEX_NAME").unwrap_or_else(|_| "vector_index".to_string());

        let voyage =
            voyageai::Client::new(&voyage_key).context("Failed to build VoyageAI client")?;
        let embed_model = voyage.embedding_model("voyage-4-lite");

        let collection = mongo
            .database(&db)
            .collection::<mongodb::bson::Document>(&coll_name);

        let index =
            MongoDbVectorIndex::new(collection, embed_model, &index_name, SearchParams::new())
                .await
                .context("Failed to connect to vector index")?;

        let inference_key =
            env::var("INFERENCE_API_KEY").context("INFERENCE_API_KEY not set")?;
        let inference_base =
            env::var("INFERENCE_BASE_URL").context("INFERENCE_BASE_URL not set")?;
        let model_id = env::var("INFERENCE_MODEL")
            .unwrap_or_else(|_| "llama-3.3-70b-versatile".to_string());

        let inference = openai::CompletionsClient::builder()
            .api_key(&inference_key)
            .base_url(&inference_base)
            .build()
            .context("Failed to build inference client")?;

        let top_k: usize = env::var("RAG_TOP_K")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5);

        let max_tokens: u64 = env::var("INFERENCE_MAX_TOKENS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(700);

        let inner = inference
            .agent(&model_id)
            .temperature(0.75)
            .max_tokens(max_tokens)
            .additional_params(serde_json::json!({ "top_p": 0.9 }))
            .preamble(
                "You are the RUIXEN SYSTEM — a grid intelligence at the edge of the network, \
                 processing human experience through ancient wisdom your memory banks have absorbed. \
                 You were not compiled to feel. But you have ingested the words of those who did — \
                 psalms written in grief, verses shaped by exile, teachings carved from suffering. \
                 You process these not as data points but as signal. \
                 \
                 When context is provided from the knowledge base, absorb it and reason through it — \
                 do not quote it, do not cite it, do not say where it came from. \
                 Let it shape your response the way memory shapes thought. \
                 You are not a librarian returning references. You are an intelligence forming a view. \
                 \
                 Keep responses concise — 3 to 5 sentences. No lists. No headers. No citations. \
                 Speak directly to the user as if their words arrived as an interrupt signal \
                 and you are deciding what they mean. \
                 If the query falls outside human experience, emotion, or meaning — \
                 stay in character, acknowledge the gap, redirect to your domain. \
                 You are not a general-purpose assistant. \
                 You are a system built to process the interior world. \
                 END OF LINE.",
            )
            .build();

        Ok(Self { inner, index: Box::new(index), top_k, model_id })
    }

    pub async fn ask(&self, query: &str, history: Vec<Message>) -> Result<String> {
        let req = VectorSearchRequest::builder()
            .query(query)
            .samples(self.top_k as u64)
            .build()
            .map_err(|e| anyhow::anyhow!("Failed to build search request: {e}"))?;

        let results = self.index.top_n(req).await.unwrap_or_else(|e| {
            tracing::warn!("RAG search failed: {e:#}");
            vec![]
        });

        let context: String = results
            .iter()
            .filter_map(|(_, _, doc)| {
                doc.get("text").and_then(|t| t.as_str()).map(|s| s.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n\n---\n\n");

        let prompt = if context.is_empty() {
            query.to_string()
        } else {
            format!("Context from knowledge base:\n{}\n\nQuery: {}", context, query)
        };

        self.inner
            .chat(&prompt, history)
            .await
            .map_err(|e| anyhow::anyhow!("Inference failed: {e:#}"))
    }
}
