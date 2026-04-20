# discord-agent-bot

A Discord RAG chatbot built in Rust. Connects a knowledge base (MongoDB Atlas vector search) to a Discord bot with per-user conversation history. Uses Poise/Serenity for Discord, Rig for the LLM layer, VoyageAI for embeddings, and Groq for inference — all on free tiers.

Designed as a template: swap the persona, corpus, and inference provider without touching the architecture.

---

## Features

- **RAG pipeline** — embeds queries via VoyageAI, retrieves top-K chunks from MongoDB Atlas `$vectorSearch`, injects as plain-text context
- **Context-aware history** — per-channel memory in servers (shared thread), per-user memory in DMs (private thread), rolling 10-turn window
- **Slash commands + @mention** — `/ask`, `/clear`, `/ping` and direct @mention both supported
- **Per-user rate limiting** — configurable cooldown, ephemeral warning on `/ask`, ⏳ reaction on @mention
- **Response footer** — model name + response time on every reply
- **Swappable inference** — any OpenAI-compatible endpoint via env vars (Groq, Ollama, etc.)
- **Corpus ingestion script** — walks a directory of markdown files, embeds, and upserts to Atlas
- **Health endpoint** — `GET /health` via Axum for uptime monitoring

---

## Stack

| Layer | Crate / Service | Notes |
|---|---|---|
| Discord | `serenity` + `poise` | Slash commands + @mention handler |
| Agent | `rig-core` 0.35 | System prompt, manual RAG context injection, conversation history |
| Vector store | `rig-mongodb` + MongoDB Atlas | `$vectorSearch` on corpus embeddings |
| Embeddings | VoyageAI `voyage-4-lite` | 1024-dim, via rig's native VoyageAI provider |
| Inference | Any OpenAI-compatible endpoint | Groq `llama-3.3-70b-versatile` by default |
| HTTP API | `axum` | `/health` endpoint |
| Secrets | Doppler or `.env` | Dev / staging / prod configs |

All services have free tiers sufficient to run this bot.

---

## Project Structure

```
discord-agent-bot/
├── src/
│   ├── main.rs          — tokio entry point, connects MongoDB, starts bot + API
│   ├── agent/
│   │   └── mod.rs       — Rig agent: VoyageAI embeddings, Atlas vector search, chat history
│   ├── bot/
│   │   ├── mod.rs       — Poise framework setup, command registration
│   │   ├── commands.rs  — /ask, /clear, /ping — AppState with history + rate limiting
│   │   └── events.rs    — @mention handler
│   ├── api/
│   │   └── mod.rs       — Axum /health route
│   └── db/
│       └── mongo.rs     — MongoDB connect + ping
├── scripts/
│   └── ingest.rs        — corpus ingestion binary
├── .env.example
├── Cargo.toml
└── README.md
```

---

## Setup

### 1. Prerequisites

- Rust stable (`rustup update stable`)
- MongoDB Atlas cluster (M0 free tier works)
- VoyageAI API key — free at voyageai.com (`pa-` prefix)
- Groq API key — free at console.groq.com
- Discord bot token — discord.com/developers

### 2. Secrets

Copy `.env.example` to `.env` and fill in values, or use [Doppler](https://docs.doppler.com/docs/install-cli):

```bash
doppler setup && doppler run -- cargo run --bin bot
```

Required:

| Key | Value |
|---|---|
| `DISCORD_TOKEN` | Bot token from Discord Developer Portal (Bot tab) |
| `DISCORD_APPLICATION_ID` | Application ID from General Information |
| `MONGODB_URI` | `mongodb+srv://user:pass@cluster.mongodb.net` |
| `MONGODB_DATABASE` | `agent_bot` |
| `MONGODB_COLLECTION` | `corpus` |
| `EMBEDDING_API_KEY` | VoyageAI `pa-` key |
| `INFERENCE_API_KEY` | API key for your inference provider |
| `INFERENCE_BASE_URL` | Base URL for OpenAI-compatible endpoint |
| `INFERENCE_MODEL` | Model ID (e.g. `llama-3.3-70b-versatile`) |

Optional:

| Key | Default | Notes |
|---|---|---|
| `VECTOR_INDEX_NAME` | `vector_index` | Atlas index name |
| `RAG_TOP_K` | `5` | Number of chunks retrieved per query |
| `INFERENCE_MAX_TOKENS` | `700` | Max tokens in response |
| `RATE_LIMIT_SECS` | `5` | Per-user cooldown between requests |
| `API_PORT` | `3000` | Health endpoint port |

Tested inference providers:

| Provider | `INFERENCE_BASE_URL` | Notes |
|---|---|---|
| Groq | `https://api.groq.com/openai/v1` | Recommended — fully spec-compliant, free tier |
| Ollama | `http://localhost:11434/v1` | Local inference |
| DigitalOcean GenAI | — | Incompatible — rejects structured content arrays |

### 3. MongoDB Atlas vector index

Create a vector search index named `vector_index` on your corpus collection:

```json
{
  "fields": [
    {
      "type": "vector",
      "path": "embedding",
      "numDimensions": 1024,
      "similarity": "cosine"
    }
  ]
}
```

Via Atlas UI: your cluster → **Atlas Search** → **Create Search Index** → **JSON Editor**.

### 4. Ingest your corpus

Put markdown files in a `data/` directory (git-ignored). Each file supports optional YAML frontmatter:

```markdown
---
source: my-dataset
emotionCategory: emotions/grief
semanticSummary: A reflection on loss and impermanence
---

Your content here...
```

Then run:

```bash
cargo run --bin ingest -- data/
```

The ingest script walks the directory, embeds each file via VoyageAI, and upserts into Atlas by source path — safe to re-run.

### 5. Run

```bash
cargo run --bin bot

# or after building
cargo build --release
./target/release/bot
```

---

## Discord Commands

| Command | Description |
|---|---|
| `/ask <question>` | Ask the agent — RAG context + conversation history |
| `/clear` | Reset the conversation thread for your current context |
| `/ping` | Health check |

The bot also responds to direct @mentions. Both `/ask` and @mentions share the same context-aware history.

---

## How It Works

### RAG Pipeline

```
User message
    │
    ▼
VoyageAI embed query        ← voyage-4-lite (1024-dim)
    │
    ▼
Atlas $vectorSearch          ← top-K chunks from corpus collection
    │
    ▼
Context injected as text     ← prepended to user message as plain string
    │
    ▼
Inference provider           ← full context + conversation history
    │
    ▼
Discord reply                ← model name + response time in footer
```

Context is injected as plain text (not structured content blocks) for broad provider compatibility.

### Conversation History

History is context-aware:
- **DMs** — keyed by `UserId`, private per-user thread
- **Server channels** — keyed by `ChannelId`, shared thread for the whole channel

Rolling 10-turn window per context. `/clear` resets the current thread. History lives in memory and resets on bot restart.

### Rate Limiting

Per-user cooldown (default 5s). On `/ask` the warning is ephemeral — only you see it. On @mentions the bot reacts with ⏳ instead of cluttering the channel.

---

## Corpus / Knowledge Base

The corpus collection stores document chunks:

```json
{
  "_id": "uuid",
  "category": "emotions/sad",
  "source": "dataset-v1",
  "text": "...",
  "embedding": [0.012, -0.034, ...]
}
```

`text` is what gets embedded and retrieved at query time.

---

## Multiple Bots / Collections

Same Atlas cluster, same VoyageAI key — just point each bot at a different collection:

- Fork the repo, change the persona in `src/agent/mod.rs`
- Set `MONGODB_COLLECTION` to a new collection name
- Create a new vector index on that collection in Atlas
- Ingest different data with `cargo run --bin ingest -- data/`

M0 free tier supports up to 3 vector search indexes per cluster.

---

## Persona

The default persona is **RUIXEN SYSTEM** — a grid intelligence in the style of Tron's MCP. Modify the `.preamble()` call in `src/agent/mod.rs` to swap it out.

---

## Production (systemd)

```ini
# /etc/systemd/system/discord-agent-bot.service
[Unit]
Description=Discord RAG Agent Bot
After=network.target

[Service]
Type=simple
User=dev
WorkingDirectory=/home/dev/Projects/discord_rsbot
ExecStart=/usr/bin/doppler run -- /home/dev/Projects/discord_rsbot/target/release/bot
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now discord-agent-bot
journalctl -u discord-agent-bot -f
```

---

## License

MIT
