//! One question, asked with no session and no tools: a system prompt and a
//! prompt in, the reply's text out. It's one request to the model, within a
//! time limit the caller sets.
//!
//! Nothing is kept. There's no session, no log, no worktree and no tool, and
//! no file is written, so a question leaves nothing in the state folder. It
//! goes through the same client layer as a session ([`crate::client`]): the
//! same provider and the same key handling, without the loop.

use std::time::Duration;

use anyhow::{Result, anyhow};
use oi_kit_provider_types::base::{Provider, collect_stream};
use oi_kit_provider_types::conversation::message::Message;
use waxwing_wire::{Question, Secret};

use crate::client::{ANTHROPIC_URL, Client};
use crate::models::ModelInfo;

/// The most the reply may run to, in tokens. A question's answer is short;
/// this is a bound, and the time limit is the real one.
const MOST_TOKENS: i32 = 4096;

/// The reply's text, from one request that has to end within `limit`.
///
/// The error says what went wrong, and never holds the key: the provider's
/// own error text has it taken out, should it echo it back.
pub async fn answer(question: &Question, limit: Duration) -> Result<String> {
    let model = ModelInfo::of(&question.model);
    let base = question.base_url.as_deref().unwrap_or(ANTHROPIC_URL);
    let client = Client::new(base, &question.key, &model, question.effort)
        .map_err(|e| anyhow!(redacted(format!("{e:#}"), &question.key)))?;
    let config = client.model_config().with_max_tokens(Some(MOST_TOKENS));
    let messages = [Message::user().with_text(&question.prompt)];
    // Dropped at the limit, which ends the request.
    let reply = tokio::time::timeout(limit, async {
        let stream = client
            .stream(&config, &question.system, &messages, &[])
            .await?;
        collect_stream(stream).await
    })
    .await;
    let (message, _usage) = match reply {
        Err(_) => return Err(anyhow!("it didn't answer within {limit:?}")),
        Ok(Err(e)) => return Err(anyhow!(redacted(e.to_string(), &question.key))),
        Ok(Ok(reply)) => reply,
    };
    Ok(message
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .collect())
}

/// `text` with the key taken out, for an error that might carry it.
fn redacted(text: String, key: &Secret) -> String {
    if key.is_empty() {
        text
    } else {
        text.replace(key.expose(), "[key]")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_taken_out_of_an_error() {
        let key = Secret::new("sk-not-a-real-key".into());
        assert_eq!(
            redacted("bad key sk-not-a-real-key here".into(), &key),
            "bad key [key] here"
        );
        let none = Secret::new(String::new());
        assert_eq!(redacted("nothing".into(), &none), "nothing");
    }
}
