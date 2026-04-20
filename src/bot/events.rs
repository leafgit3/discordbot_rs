use poise::serenity_prelude as serenity;
use std::time::Instant;
use super::commands::{ContextId, Data, Error};

pub async fn handle(
    ctx: &serenity::Context,
    event: &serenity::FullEvent,
    _framework: poise::FrameworkContext<'_, Data, Error>,
    data: &Data,
) -> Result<(), Error> {
    if let serenity::FullEvent::Message { new_message } = event {
        let bot_id = ctx.cache.current_user().id;

        if new_message.mentions_user_id(bot_id) && !new_message.author.bot {
            let content = new_message
                .content
                .replace(&format!("<@{}>", bot_id), "")
                .replace(&format!("<@!{}>", bot_id), "")
                .trim()
                .to_string();

            if content.is_empty() {
                return Ok(());
            }

            let user_id = new_message.author.id;

            if data.check_cooldown(user_id).await.is_some() {
                new_message
                    .react(&ctx.http, serenity::ReactionType::Unicode("⏳".to_string()))
                    .await?;
                return Ok(());
            }

            data.record_request(user_id).await;

            let context_id = match new_message.guild_id {
                Some(_) => ContextId::Channel(new_message.channel_id),
                None => ContextId::User(user_id),
            };

            let history = data.get_history(context_id).await;
            let typing = new_message.channel_id.start_typing(&ctx.http);
            let start = Instant::now();
            let response = data.agent.ask(&content, history).await?;
            let elapsed_ms = start.elapsed().as_millis();
            drop(typing);

            data.push_history(context_id, content, response.clone()).await;

            new_message.reply(
                &ctx.http,
                format!("{}\n\n-# {} • {}ms", response, data.agent.model_id, elapsed_ms),
            ).await?;
        }
    }

    Ok(())
}
