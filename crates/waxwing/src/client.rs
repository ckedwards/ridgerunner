//! The client layer: every request to the model goes through [`Client`], a
//! provider of Waxwing's own around the library's Anthropic provider.
//!
//! Today it passes the stream through, and gives the library what it can't
//! know of a model: its output limit, and thinking and effort settings for a
//! model newer than the library's catalog. It's here so that streaming a tool
//! call's input as it's written (decision 19) can be added in this one place
//! later: a wrapper over the HTTP stream that passes each piece of input on a
//! side channel while the library's decoder still builds the finished call,
//! as the spike's `tee.rs` did. Nothing above it would change.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use oi_kit_provider_types::base::{MessageStream, ModelInfo as LibModelInfo, Provider};
use oi_kit_provider_types::conversation::message::Message;
use oi_kit_provider_types::errors::ProviderError;
use oi_kit_provider_types::model::ModelConfig;
use oi_kit_providers::anthropic::{
    ANTHROPIC_API_VERSION, AnthropicProvider, AnthropicProviderBuilder,
};
use oi_kit_providers::api_client::{ApiClient, AuthMethod};
use rmcp::model::Tool;
use serde_json::json;
use waxwing_wire::{Effort, Secret};

use crate::models::ModelInfo;

/// Anthropic's API.
pub const ANTHROPIC_URL: &str = "https://api.anthropic.com";

/// How long a request to the model may take, whole. It covers the request,
/// not a tool.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(600);

pub struct Client {
    inner: AnthropicProvider,
    config: ModelConfig,
}

impl Client {
    /// A client for `model` at `effort`, with `key` held in memory.
    pub fn new(base_url: &str, key: &Secret, model: &ModelInfo, effort: Effort) -> Result<Self> {
        let api = ApiClient::with_timeout_and_tls(
            base_url.trim_end_matches('/').to_string(),
            AuthMethod::ApiKey {
                header_name: "x-api-key".into(),
                key: key.expose().to_string(),
            },
            REQUEST_TIMEOUT,
            None,
        )?
        .with_header("anthropic-version", ANTHROPIC_API_VERSION)?;
        // Thinking and effort, merged into each request for this model: every
        // Claude model Waxwing runs thinks adaptively, and the catalog the
        // library would read them from may not know the model.
        let mut declared = LibModelInfo::new(&model.id);
        declared.context_limit = Some(model.context as usize);
        declared.request_params = Some(HashMap::from([
            (
                "thinking".to_string(),
                json!({"type": "adaptive", "display": "summarized"}),
            ),
            (
                "output_config".to_string(),
                json!({"effort": effort.as_str()}),
            ),
        ]));
        let inner = AnthropicProviderBuilder::new(api)
            .custom_models(Some(vec![declared]))
            .build();
        Ok(Client {
            inner,
            config: model_config(model),
        })
    }

    /// The model's settings, as the loop passes them back on each request.
    pub fn model_config(&self) -> ModelConfig {
        self.config.clone()
    }
}

/// The library's settings for a model. `reasoning` is left unset so the
/// library adds no thinking settings of its own: [`Client::new`] declares
/// them. Thinking blocks are still sent back with the conversation, as the
/// API requires within a turn of tool calls.
fn model_config(model: &ModelInfo) -> ModelConfig {
    let mut config = ModelConfig::new(&model.id)
        .with_context_limit(Some(model.context as usize))
        .with_max_tokens(Some(model.max_output.min(i32::MAX as u64) as i32));
    config.reasoning = None;
    config
}

#[async_trait]
impl Provider for Client {
    fn get_name(&self) -> &str {
        self.inner.get_name()
    }

    async fn stream(
        &self,
        model_config: &ModelConfig,
        system: &str,
        messages: &[Message],
        tools: &[Tool],
    ) -> Result<MessageStream, ProviderError> {
        self.inner
            .stream(model_config, system, messages, tools)
            .await
    }

    /// Answered here, with no request: the loop asks before every inference,
    /// and the library's default looks in its catalog.
    async fn fetch_model_info(&self, model_name: &str) -> Result<LibModelInfo, ProviderError> {
        Ok(LibModelInfo::new(model_name))
    }
}
