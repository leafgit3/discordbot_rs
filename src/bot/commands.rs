use crate::agent::Agent;
use poise::serenity_prelude::{ChannelId, UserId};
use rig::completion::Message;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;

const HISTORY_WINDOW: usize = 10;

/// DMs key by user, guild channels key by channel — so the bot participates
/// in a shared thread in servers but keeps private memory in DMs.
#[derive(Hash, Eq, PartialEq, Clone, Copy)]
pub enum ContextId {
    User(UserId),
    Channel(ChannelId),
}

pub type History = Arc<RwLock<HashMap<ContextId, VecDeque<(String, String)>>>>;
pub type Cooldowns = Arc<RwLock<HashMap<UserId, Instant>>>;

pub struct Data {
    pub agent: Agent,
    pub history: History,
    pub cooldowns: Cooldowns,
    pub cooldown_duration: Duration,
}

impl Data {
    pub async fn get_history(&self, ctx: ContextId) -> Vec<Message> {
        let map = self.history.read().await;
        map.get(&ctx)
            .map(|turns| {
                turns.iter().flat_map(|(user, assistant)| {
                    [Message::user(user), Message::assistant(assistant)]
                }).collect()
            })
            .unwrap_or_default()
    }

    pub async fn push_history(&self, ctx: ContextId, user_msg: String, assistant_msg: String) {
        let mut map = self.history.write().await;
        let turns = map.entry(ctx).or_default();
        turns.push_back((user_msg, assistant_msg));
        if turns.len() > HISTORY_WINDOW {
            turns.pop_front();
        }
    }

    pub async fn clear_history(&self, ctx: ContextId) {
        self.history.write().await.remove(&ctx);
    }

    pub async fn check_cooldown(&self, user_id: UserId) -> Option<Duration> {
        let map = self.cooldowns.read().await;
        map.get(&user_id).and_then(|last| {
            let elapsed = last.elapsed();
            if elapsed < self.cooldown_duration {
                Some(self.cooldown_duration - elapsed)
            } else {
                None
            }
        })
    }

    pub async fn record_request(&self, user_id: UserId) {
        self.cooldowns.write().await.insert(user_id, Instant::now());
    }
}

pub type Error = anyhow::Error;
pub type Context<'a> = poise::Context<'a, Data, Error>;

/// Check if the bot is alive
#[poise::command(slash_command)]
pub async fn ping(ctx: Context<'_>) -> Result<(), Error> {
    ctx.say("Pong!").await?;
    Ok(())
}

/// Ask the knowledge base a question
#[poise::command(slash_command)]
pub async fn ask(
    ctx: Context<'_>,
    #[description = "Your question"] question: String,
) -> Result<(), Error> {
    let user_id = ctx.author().id;

    if let Some(remaining) = ctx.data().check_cooldown(user_id).await {
        ctx.send(
            poise::CreateReply::default()
                .content(format!("Cooling down — try again in {:.1}s.", remaining.as_secs_f32()))
                .ephemeral(true),
        ).await?;
        return Ok(());
    }

    ctx.defer().await?;
    ctx.data().record_request(user_id).await;

    let context_id = match ctx.guild_id() {
        Some(_) => ContextId::Channel(ctx.channel_id()),
        None => ContextId::User(user_id),
    };

    let start = Instant::now();
    let history = ctx.data().get_history(context_id).await;
    let response = ctx.data().agent.ask(&question, history).await?;
    let elapsed_ms = start.elapsed().as_millis();

    ctx.data().push_history(context_id, question.clone(), response.clone()).await;

    let reply = poise::CreateReply::default()
        .content(format!(
            "**Q:** {}\n\n{}\n\n-# {} • {}ms",
            question, response, ctx.data().agent.model_id, elapsed_ms
        ))
        .reply(true);

    ctx.send(reply).await?;
    Ok(())
}

/// Clear your conversation history with the bot
#[poise::command(slash_command)]
pub async fn clear(ctx: Context<'_>) -> Result<(), Error> {
    let context_id = match ctx.guild_id() {
        Some(_) => ContextId::Channel(ctx.channel_id()),
        None => ContextId::User(ctx.author().id),
    };

    ctx.data().clear_history(context_id).await;

    ctx.send(
        poise::CreateReply::default()
            .content("Memory cleared — starting fresh.")
            .ephemeral(true),
    ).await?;
    Ok(())
}

pub fn all() -> Vec<poise::Command<Data, Error>> {
    vec![ping(), ask(), clear()]
}
