use std::time::Duration;

use laravel::ai::{self, Attachment, ProviderOptions};
use laravel::time::ExactDuration;
use serde_json::json;

use crate::config::gmw::GmwConfig;

pub const TEXT_PROVIDER: &str = "gmw-text";
pub const VISION_PROVIDER: &str = "gmw-vision";

#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub text: String,
    pub prompt_tokens: Option<i32>,
}

/// Configuration handle for the Laravel AI SDK providers registered in `app::configure`.
#[derive(Clone)]
pub struct AiClient {
    text_model: String,
    vision_model: String,
    configured: bool,
    disable_thinking: bool,
}

impl AiClient {
    pub fn from_config(cfg: &GmwConfig) -> Self {
        Self {
            text_model: cfg.ai_llm_model.clone(),
            vision_model: cfg.ai_llm_vision_model.clone(),
            configured: cfg.ai_llm_api_key.is_some(),
            disable_thinking: cfg.ai_llm_disable_thinking,
        }
    }

    pub fn is_configured(&self) -> bool {
        self.configured
    }

    pub fn text_model(&self) -> &str {
        &self.text_model
    }

    pub fn provider_options(&self, provider: &'static str) -> ProviderOptions {
        if !self.disable_thinking {
            return ProviderOptions::new();
        }

        ProviderOptions::new()
            .set(provider, "reasoning_effort", json!("none"))
            .set(provider, "chat_template_kwargs", json!({ "enable_thinking": false }))
    }

    pub async fn complete_text(
        &self,
        system: &str,
        user: &str,
        max_tokens: u32,
        timeout: Duration,
    ) -> laravel::Result<LlmResponse> {
        let response = ai::agent(system)
            .prompt(user)
            .provider(TEXT_PROVIDER)
            .model(self.text_model.as_str())
            .max_tokens(max_tokens)
            .temperature(0.1)
            .timeout(ExactDuration::from(timeout))
            .provider_options(self.provider_options(TEXT_PROVIDER))
            .await?;

        Ok(LlmResponse {
            text: response.output,
            prompt_tokens: (response.usage.input_tokens > 0)
                .then(|| response.usage.input_tokens.min(i32::MAX as u64) as i32),
        })
    }

    pub async fn complete_vision(
        &self,
        system: &str,
        text_prompt: &str,
        image_urls: &[String],
        timeout: Duration,
    ) -> laravel::Result<String> {
        let mut prompt = ai::agent(system).prompt(text_prompt);
        for url in image_urls {
            prompt = prompt.attach(Attachment::from_url(url.clone(), "image/jpeg"));
        }

        let response = prompt
            .provider(VISION_PROVIDER)
            .model(self.vision_model.as_str())
            .max_tokens(600)
            .temperature(0.1)
            .timeout(ExactDuration::from(timeout))
            .provider_options(self.provider_options(VISION_PROVIDER))
            .await?;

        Ok(response.output)
    }
}
