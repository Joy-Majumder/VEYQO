//! Model provider interface and OpenAI-compatible HTTP client.
//!
//! A model generates text. A model provider is not an agent: it has no tools
//! and no execution loop. API keys come from environment variables and are
//! never written to configuration or logs.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use veyqo_core::{HarnessError, ProviderConfig};

/// Default plan text returned by the fake model provider.
const FAKE_PLAN_JSON: &str = r#"{
  "summary": "Fake model plan",
  "tasks": [
    {
      "key": "work",
      "title": "Do the work",
      "description": "Complete the objective.",
      "acceptance_criteria": ["The objective is addressed"],
      "required_capabilities": [],
      "depends_on": [],
      "priority": 1,
      "requires_approval": false
    }
  ]
}"#;

/// A request to generate a model response.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRequest {
    /// Model name, such as `gpt-4o-mini`.
    pub model: String,
    /// Optional system instruction.
    pub system: Option<String>,
    /// User prompt text.
    pub prompt: String,
    /// Sampling temperature, if supported by the provider.
    pub temperature: Option<f32>,
    /// Output token limit, if supported by the provider.
    pub max_tokens: Option<u32>,
    /// Ask the provider to return a JSON object.
    pub json_response: bool,
}

/// Token usage reported by a provider.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModelUsage {
    /// Input tokens, if reported.
    pub prompt_tokens: Option<u64>,
    /// Output tokens, if reported.
    pub completion_tokens: Option<u64>,
    /// Total tokens, if reported.
    pub total_tokens: Option<u64>,
}

/// One generated model response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelResponse {
    /// Generated text.
    pub text: String,
    /// Model name reported by the provider.
    pub model: String,
    /// Token usage, if the provider reports it.
    pub usage: Option<ModelUsage>,
}

/// A source of model responses.
#[async_trait]
pub trait ModelProvider: Send + Sync {
    /// Provider name used in errors and logs.
    fn name(&self) -> &str;

    /// Generate one response.
    async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError>;
}

/// Deterministic provider for tests and offline runs.
#[derive(Debug, Clone)]
pub struct FakeModelProvider {
    reply: String,
}

impl FakeModelProvider {
    /// Create a fake provider that always returns `reply`.
    pub fn new(reply: impl Into<String>) -> Self {
        Self {
            reply: reply.into(),
        }
    }
}

impl Default for FakeModelProvider {
    fn default() -> Self {
        Self::new(FAKE_PLAN_JSON)
    }
}

#[async_trait]
impl ModelProvider for FakeModelProvider {
    fn name(&self) -> &str {
        "fake"
    }

    async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError> {
        Ok(ModelResponse {
            text: self.reply.clone(),
            model: request.model,
            usage: None,
        })
    }
}

/// Client for any OpenAI-compatible chat completions API.
#[derive(Debug, Clone)]
pub struct OpenAiProvider {
    name: String,
    base_url: String,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl OpenAiProvider {
    /// Create a provider for a base URL such as `https://api.openai.com/v1`.
    pub fn new(
        name: impl Into<String>,
        base_url: impl Into<String>,
        api_key: Option<String>,
    ) -> Result<Self, HarnessError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| HarnessError::Model(format!("cannot build HTTP client: {error}")))?;
        Ok(Self {
            name: name.into(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key,
            client,
        })
    }
}

#[derive(Debug, Serialize)]
struct ChatRequest {
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
}

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: &'static str,
    content: String,
}

#[derive(Debug, Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    model: Option<String>,
    choices: Vec<ChatChoice>,
    usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Debug, Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    total_tokens: Option<u64>,
}

#[async_trait]
impl ModelProvider for OpenAiProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError> {
        let mut messages = Vec::new();
        if let Some(system) = request.system {
            messages.push(ChatMessage {
                role: "system",
                content: system,
            });
        }
        messages.push(ChatMessage {
            role: "user",
            content: request.prompt,
        });

        let body = ChatRequest {
            model: request.model,
            messages,
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            response_format: request.json_response.then_some(ResponseFormat {
                kind: "json_object",
            }),
        };

        let url = format!("{}/chat/completions", self.base_url);
        let mut builder = self.client.post(&url).json(&body);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }
        let response = builder.send().await.map_err(|error| {
            HarnessError::Model(format!("{}: request failed: {error}", self.name))
        })?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let text: String = text.chars().take(500).collect();
            return Err(HarnessError::Model(format!(
                "{}: HTTP {}: {}",
                self.name,
                status.as_u16(),
                text.trim()
            )));
        }

        let parsed: ChatResponse = response.json().await.map_err(|error| {
            HarnessError::Model(format!("{}: invalid response: {error}", self.name))
        })?;
        let Some(choice) = parsed.choices.into_iter().next() else {
            return Err(HarnessError::Model(format!(
                "{}: response has no choices",
                self.name
            )));
        };
        let text = choice.message.content.unwrap_or_default();

        Ok(ModelResponse {
            text,
            model: parsed.model.unwrap_or_else(|| "unknown".to_owned()),
            usage: parsed.usage.map(|usage| ModelUsage {
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.completion_tokens,
                total_tokens: usage.total_tokens,
            }),
        })
    }
}

/// Client for the Anthropic Messages API.
#[derive(Debug, Clone)]
pub struct AnthropicProvider {
    name: String,
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl AnthropicProvider {
    /// Create a provider for a base URL such as `https://api.anthropic.com`.
    pub fn new(
        name: impl Into<String>,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, HarnessError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| HarnessError::Model(format!("cannot build HTTP client: {error}")))?;
        Ok(Self {
            name: name.into(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: api_key.into(),
            client,
        })
    }
}

#[derive(Debug, Serialize)]
struct AnthropicChatRequest {
    model: String,
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<String>,
    messages: Vec<AnthropicMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
}

#[derive(Debug, Serialize)]
struct AnthropicMessage {
    role: &'static str,
    content: String,
}

#[derive(Debug, Deserialize)]
struct AnthropicChatResponse {
    model: Option<String>,
    #[serde(default)]
    content: Vec<AnthropicBlock>,
    usage: Option<AnthropicUsage>,
}

#[derive(Debug, Deserialize)]
struct AnthropicBlock {
    #[serde(rename = "type", default)]
    kind: String,
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AnthropicUsage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[async_trait]
impl ModelProvider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError> {
        let system = match (request.system, request.json_response) {
            (Some(system), true) => Some(format!("{system}\nReply with one JSON object only.")),
            (Some(system), false) => Some(system),
            (None, true) => Some("Reply with one JSON object only.".to_owned()),
            (None, false) => None,
        };
        let body = AnthropicChatRequest {
            model: request.model.clone(),
            max_tokens: request.max_tokens.unwrap_or(1024).max(1),
            system,
            messages: vec![AnthropicMessage {
                role: "user",
                content: request.prompt,
            }],
            temperature: request.temperature,
        };

        let url = if self.base_url.ends_with("/v1") {
            format!("{}/messages", self.base_url)
        } else {
            format!("{}/v1/messages", self.base_url)
        };
        let response = self
            .client
            .post(&url)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                HarnessError::Model(format!("{}: request failed: {error}", self.name))
            })?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let text: String = text.chars().take(500).collect();
            return Err(HarnessError::Model(format!(
                "{}: HTTP {}: {}",
                self.name,
                status.as_u16(),
                text.trim()
            )));
        }

        let parsed: AnthropicChatResponse = response.json().await.map_err(|error| {
            HarnessError::Model(format!("{}: invalid response: {error}", self.name))
        })?;
        let text: String = parsed
            .content
            .iter()
            .filter(|block| block.kind.is_empty() || block.kind == "text")
            .filter_map(|block| block.text.as_deref())
            .collect::<Vec<_>>()
            .join("");
        if text.is_empty() && parsed.content.is_empty() {
            return Err(HarnessError::Model(format!(
                "{}: response has no text content",
                self.name
            )));
        }
        let usage = parsed.usage.map(|usage| {
            let total = match (usage.input_tokens, usage.output_tokens) {
                (Some(input), Some(output)) => Some(input + output),
                _ => None,
            };
            ModelUsage {
                prompt_tokens: usage.input_tokens,
                completion_tokens: usage.output_tokens,
                total_tokens: total,
            }
        });

        Ok(ModelResponse {
            text,
            model: parsed.model.unwrap_or(request.model),
            usage,
        })
    }
}

/// Client for the Google Gemini generateContent API.
#[derive(Debug, Clone)]
pub struct GeminiProvider {
    name: String,
    base_url: String,
    api_key: String,
    client: reqwest::Client,
}

impl GeminiProvider {
    /// Create a provider for a base URL such as
    /// `https://generativelanguage.googleapis.com`.
    pub fn new(
        name: impl Into<String>,
        base_url: impl Into<String>,
        api_key: impl Into<String>,
    ) -> Result<Self, HarnessError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|error| HarnessError::Model(format!("cannot build HTTP client: {error}")))?;
        Ok(Self {
            name: name.into(),
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            api_key: api_key.into(),
            client,
        })
    }
}

#[derive(Debug, Serialize)]
struct GeminiRequest {
    contents: Vec<GeminiContent>,
    #[serde(rename = "systemInstruction", skip_serializing_if = "Option::is_none")]
    system_instruction: Option<GeminiContent>,
    #[serde(rename = "generationConfig", skip_serializing_if = "Option::is_none")]
    generation_config: Option<GeminiGenerationConfig>,
}

#[derive(Debug, Serialize)]
struct GeminiContent {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    parts: Vec<GeminiPart>,
}

#[derive(Debug, Serialize)]
struct GeminiPart {
    text: String,
}

#[derive(Debug, Serialize)]
struct GeminiGenerationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(rename = "maxOutputTokens", skip_serializing_if = "Option::is_none")]
    max_output_tokens: Option<u32>,
    #[serde(rename = "responseMimeType", skip_serializing_if = "Option::is_none")]
    response_mime_type: Option<&'static str>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
    #[serde(rename = "usageMetadata", default)]
    usage_metadata: Option<GeminiUsage>,
    #[serde(rename = "modelVersion", default)]
    model_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiResponseContent>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponseContent {
    #[serde(default)]
    parts: Vec<GeminiResponsePart>,
}

#[derive(Debug, Deserialize)]
struct GeminiResponsePart {
    text: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GeminiUsage {
    #[serde(rename = "promptTokenCount")]
    prompt_tokens: Option<u64>,
    #[serde(rename = "candidatesTokenCount")]
    candidates_tokens: Option<u64>,
    #[serde(rename = "totalTokenCount")]
    total_tokens: Option<u64>,
}

#[async_trait]
impl ModelProvider for GeminiProvider {
    fn name(&self) -> &str {
        &self.name
    }

    async fn generate(&self, request: ModelRequest) -> Result<ModelResponse, HarnessError> {
        let system_instruction = request.system.map(|system| GeminiContent {
            role: None,
            parts: vec![GeminiPart { text: system }],
        });
        let generation_config = if request.temperature.is_some()
            || request.max_tokens.is_some()
            || request.json_response
        {
            Some(GeminiGenerationConfig {
                temperature: request.temperature,
                max_output_tokens: request.max_tokens,
                response_mime_type: request.json_response.then_some("application/json"),
            })
        } else {
            None
        };
        let body = GeminiRequest {
            contents: vec![GeminiContent {
                role: Some("user"),
                parts: vec![GeminiPart {
                    text: request.prompt,
                }],
            }],
            system_instruction,
            generation_config,
        };

        let model = request.model.trim_start_matches("models/");
        let root = self
            .base_url
            .strip_suffix("/v1beta")
            .or_else(|| self.base_url.strip_suffix("/v1"))
            .unwrap_or(&self.base_url);
        let url = format!("{root}/v1beta/models/{model}:generateContent");
        let response = self
            .client
            .post(&url)
            .header("x-goog-api-key", &self.api_key)
            .json(&body)
            .send()
            .await
            .map_err(|error| {
                HarnessError::Model(format!("{}: request failed: {error}", self.name))
            })?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            let text: String = text.chars().take(500).collect();
            return Err(HarnessError::Model(format!(
                "{}: HTTP {}: {}",
                self.name,
                status.as_u16(),
                text.trim()
            )));
        }

        let parsed: GeminiResponse = response.json().await.map_err(|error| {
            HarnessError::Model(format!("{}: invalid response: {error}", self.name))
        })?;
        let Some(candidate) = parsed.candidates.into_iter().next() else {
            return Err(HarnessError::Model(format!(
                "{}: response has no candidates (the prompt may be blocked)",
                self.name
            )));
        };
        let text = candidate
            .content
            .map(|content| {
                content
                    .parts
                    .into_iter()
                    .filter_map(|part| part.text)
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();

        Ok(ModelResponse {
            text,
            model: parsed.model_version.unwrap_or(request.model),
            usage: parsed.usage_metadata.map(|usage| ModelUsage {
                prompt_tokens: usage.prompt_tokens,
                completion_tokens: usage.candidates_tokens,
                total_tokens: usage.total_tokens,
            }),
        })
    }
}

/// Environment variables that hold the API key for a provider.
///
/// The harness checks these names for `provider_for` and `veyqo doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderEnv {
    /// Environment variable names to check, in order.
    pub key_vars: Vec<String>,
    /// True when the key is optional.
    pub optional: bool,
}

fn lookup_env(vars: &[String]) -> Option<String> {
    vars.iter()
        .find_map(|name| std::env::var(name).ok())
        .filter(|value| !value.trim().is_empty())
}

fn normalize_kind(kind: &str) -> Option<String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "custom" => Some("openai-compatible".to_owned()),
        "fake" | "openai" | "openrouter" | "ollama" | "anthropic" | "gemini"
        | "openai-compatible" => Some(kind.trim().to_ascii_lowercase()),
        _ => None,
    }
}

fn custom_provider<'a>(
    name: &str,
    providers: &'a BTreeMap<String, ProviderConfig>,
) -> Option<&'a ProviderConfig> {
    providers.get(name).or_else(|| {
        providers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    })
}

fn default_base_url(kind: &str) -> &'static str {
    match kind {
        "openai" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        "ollama" => "http://localhost:11434/v1",
        "anthropic" => "https://api.anthropic.com",
        "gemini" => "https://generativelanguage.googleapis.com",
        _ => "",
    }
}

/// Resolved provider settings: kind, base URL, and API key environment names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderSettings {
    /// Provider name as requested (used in errors and logs).
    pub name: String,
    /// Normalized provider kind.
    pub kind: String,
    /// Base URL for the API.
    pub base_url: String,
    /// Environment variables to check for the API key, in order.
    pub key_vars: Vec<String>,
    /// True when a missing API key is allowed.
    pub optional: bool,
}

/// Resolve a provider name against built-in kinds and configured providers.
///
/// A configured provider named like a built-in kind overrides that kind.
#[allow(clippy::needless_pass_by_value)]
pub fn resolve_provider(
    provider: &str,
    base_url: Option<&str>,
    api_key_env: Option<&str>,
    providers: &BTreeMap<String, ProviderConfig>,
) -> Result<ProviderSettings, HarnessError> {
    let name = provider.trim();
    if name.is_empty() {
        return Err(HarnessError::Config(
            "model provider name must not be empty".to_owned(),
        ));
    }
    let custom = custom_provider(name, providers);
    let kind = match custom {
        Some(config) => normalize_kind(&config.kind).ok_or_else(|| {
            HarnessError::Config(format!(
                "providers.{name}.kind {:?} is not supported; use openai, openrouter, ollama, anthropic, gemini, or openai-compatible",
                config.kind
            ))
        })?,
        None => normalize_kind(name).ok_or_else(|| {
            HarnessError::Config(format!(
                "unknown model provider {name:?}; use fake, openai, openrouter, ollama, anthropic, gemini, openai-compatible, or a [providers.<name>] entry"
            ))
        })?,
    };
    if kind == "fake" && custom.is_some() {
        return Err(HarnessError::Config(format!(
            "providers.{name}.kind \"fake\" is not supported"
        )));
    }

    let explicit_base = base_url
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            custom
                .and_then(|config| config.base_url.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        });
    let resolved_base = explicit_base.unwrap_or_else(|| default_base_url(&kind));
    if kind != "fake" && resolved_base.is_empty() {
        return Err(HarnessError::Config(format!(
            "base_url is required for provider {name:?} (kind {kind:?})"
        )));
    }

    let explicit_env = api_key_env
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            custom
                .and_then(|config| config.api_key_env.as_deref())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        });
    let (key_vars, optional) = match &explicit_env {
        Some(env) => (vec![env.clone()], false),
        None => match kind.as_str() {
            "fake" | "ollama" => (Vec::new(), true),
            "openai" => (
                vec![
                    "VEYQO_OPENAI_API_KEY".to_owned(),
                    "OPENAI_API_KEY".to_owned(),
                ],
                false,
            ),
            "openrouter" => (
                vec![
                    "VEYQO_OPENROUTER_API_KEY".to_owned(),
                    "OPENROUTER_API_KEY".to_owned(),
                ],
                false,
            ),
            "anthropic" => (
                vec![
                    "VEYQO_ANTHROPIC_API_KEY".to_owned(),
                    "ANTHROPIC_API_KEY".to_owned(),
                ],
                false,
            ),
            "gemini" => (
                vec![
                    "VEYQO_GEMINI_API_KEY".to_owned(),
                    "GEMINI_API_KEY".to_owned(),
                    "GOOGLE_API_KEY".to_owned(),
                ],
                false,
            ),
            _ => (vec!["VEYQO_MODEL_API_KEY".to_owned()], true),
        },
    };

    Ok(ProviderSettings {
        name: name.to_owned(),
        kind,
        base_url: resolved_base.to_owned(),
        key_vars,
        optional,
    })
}

/// Return the API key environment variables for a provider name.
pub fn provider_env(
    provider: &str,
    providers: &BTreeMap<String, ProviderConfig>,
    api_key_env: Option<&str>,
) -> ProviderEnv {
    match resolve_provider(provider, None, api_key_env, providers) {
        Ok(settings) => ProviderEnv {
            key_vars: settings.key_vars,
            optional: settings.optional,
        },
        Err(_) => ProviderEnv {
            key_vars: vec!["VEYQO_MODEL_API_KEY".to_owned()],
            optional: true,
        },
    }
}

/// Build a model provider from configuration values.
///
/// Supported kinds: `fake`, `openai`, `openrouter`, `ollama`, `anthropic`,
/// `gemini`, and `openai-compatible` (any OpenAI-compatible endpoint with a
/// base URL). Named providers from `[providers.<name>]` are resolved by name.
/// The model name is sent with each [`ModelProvider::generate`] request.
pub fn provider_for(
    provider: &str,
    base_url: Option<&str>,
    api_key_env: Option<&str>,
    providers: &BTreeMap<String, ProviderConfig>,
) -> Result<Box<dyn ModelProvider>, HarnessError> {
    let settings = resolve_provider(provider, base_url, api_key_env, providers)?;
    if settings.kind == "fake" {
        return Ok(Box::new(FakeModelProvider::new(FAKE_PLAN_JSON)));
    }

    let key = lookup_env(&settings.key_vars);
    if key.is_none() && !settings.optional {
        return Err(HarnessError::Config(format!(
            "model provider {:?} needs one of these environment variables: {}",
            settings.name,
            settings.key_vars.join(", ")
        )));
    }

    let name = settings.name.as_str();
    let base = settings.base_url.as_str();
    match settings.kind.as_str() {
        "anthropic" => Ok(Box::new(AnthropicProvider::new(
            name,
            base,
            key.unwrap_or_default(),
        )?)),
        "gemini" => Ok(Box::new(GeminiProvider::new(
            name,
            base,
            key.unwrap_or_default(),
        )?)),
        _ => Ok(Box::new(OpenAiProvider::new(name, base, key)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock(
        status: &'static str,
        body: &'static str,
    ) -> (String, tokio::sync::oneshot::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 1024];
            let mut header_end = None;
            let mut content_length = 0usize;
            loop {
                let count = socket.read(&mut chunk).await.unwrap_or(0);
                if count == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..count]);
                if header_end.is_none()
                    && let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    header_end = Some(pos + 4);
                    let headers = String::from_utf8_lossy(&buffer[..pos]).to_ascii_lowercase();
                    for line in headers.lines() {
                        if let Some(value) = line.strip_prefix("content-length:") {
                            content_length = value.trim().parse().unwrap_or(0);
                        }
                    }
                }
                if let Some(end) = header_end
                    && buffer.len() >= end + content_length
                {
                    break;
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&buffer).into_owned());
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        (format!("http://{addr}/v1"), rx)
    }

    fn request() -> ModelRequest {
        ModelRequest {
            model: "test-model".to_owned(),
            system: Some("be brief".to_owned()),
            prompt: "hello".to_owned(),
            temperature: None,
            max_tokens: Some(64),
            json_response: true,
        }
    }

    #[tokio::test]
    async fn openai_provider_parses_a_response() {
        let (base_url, rx) = spawn_mock(
            "200 OK",
            r#"{"model":"test-model","choices":[{"message":{"role":"assistant","content":"hi there"}}],"usage":{"prompt_tokens":3,"completion_tokens":2,"total_tokens":5}}"#,
        )
        .await;

        let provider =
            OpenAiProvider::new("mock", base_url, Some("secret".to_owned())).expect("provider");
        let response = provider.generate(request()).await.expect("response");
        assert_eq!(response.text, "hi there");
        assert_eq!(response.model, "test-model");
        assert_eq!(response.usage.expect("usage").total_tokens, Some(5));

        let raw = rx.await.expect("request captured");
        assert!(raw.starts_with("POST /v1/chat/completions"));
        assert!(
            raw.to_ascii_lowercase()
                .contains("authorization: bearer secret")
        );
        assert!(raw.contains("test-model"));
        assert!(raw.contains("json_object"));
        assert!(raw.contains("hello"));
    }

    #[tokio::test]
    async fn openai_provider_reports_http_errors() {
        let (base_url, _rx) = spawn_mock("401 Unauthorized", r#"{"error":"bad key"}"#).await;
        let provider = OpenAiProvider::new("mock", base_url, None).expect("provider");
        let err = provider.generate(request()).await.expect_err("error");
        assert!(matches!(err, HarnessError::Model(_)));
        assert!(err.to_string().contains("401"));
    }

    #[tokio::test]
    async fn fake_provider_returns_configured_text() {
        let provider = FakeModelProvider::new("planned");
        let response = provider.generate(request()).await.expect("response");
        assert_eq!(response.text, "planned");
        assert_eq!(response.model, "test-model");
    }

    fn no_providers() -> BTreeMap<String, ProviderConfig> {
        BTreeMap::new()
    }

    #[test]
    fn unknown_provider_is_rejected() {
        let providers = no_providers();
        assert!(provider_for("nope", None, None, &providers).is_err());
        assert!(provider_for("openai-compatible", None, None, &providers).is_err());
        assert!(provider_for("fake", None, None, &providers).is_ok());
    }

    #[test]
    fn builtin_providers_resolve_defaults() {
        let providers = no_providers();
        let anthropic =
            resolve_provider("anthropic", None, None, &providers).expect("anthropic settings");
        assert_eq!(anthropic.base_url, "https://api.anthropic.com");
        assert!(anthropic.key_vars.contains(&"ANTHROPIC_API_KEY".to_owned()));
        assert!(!anthropic.optional);

        let gemini = resolve_provider("gemini", None, None, &providers).expect("gemini settings");
        assert_eq!(gemini.base_url, "https://generativelanguage.googleapis.com");
        assert!(gemini.key_vars.contains(&"GEMINI_API_KEY".to_owned()));
        assert!(!gemini.optional);

        let ollama = resolve_provider("ollama", None, None, &providers).expect("ollama settings");
        assert!(ollama.optional);
        assert!(ollama.key_vars.is_empty());
    }

    #[test]
    fn named_provider_resolves_kind_base_and_key_env() {
        let mut providers = no_providers();
        providers.insert(
            "deepseek".to_owned(),
            ProviderConfig {
                kind: "openai-compatible".to_owned(),
                base_url: Some("https://api.deepseek.com/v1".to_owned()),
                api_key_env: Some("VEYQO_TEST_MISSING_DEEPSEEK_KEY".to_owned()),
            },
        );
        let settings =
            resolve_provider("deepseek", None, None, &providers).expect("custom settings");
        assert_eq!(settings.kind, "openai-compatible");
        assert_eq!(settings.base_url, "https://api.deepseek.com/v1");
        assert_eq!(
            settings.key_vars,
            vec!["VEYQO_TEST_MISSING_DEEPSEEK_KEY".to_owned()]
        );
        assert!(!settings.optional);

        let error = match provider_for("deepseek", None, None, &providers) {
            Ok(_) => panic!("missing key should fail"),
            Err(error) => error,
        };
        assert!(
            error
                .to_string()
                .contains("VEYQO_TEST_MISSING_DEEPSEEK_KEY")
        );

        // An explicit api_key_env argument overrides the provider table.
        let env = provider_env("deepseek", &providers, Some("OTHER_KEY"));
        assert_eq!(env.key_vars, vec!["OTHER_KEY".to_owned()]);
    }

    #[tokio::test]
    async fn anthropic_provider_sends_messages_request_and_parses_reply() {
        let (base_url, rx) = spawn_mock(
            "200 OK",
            r#"{"model":"claude-test","content":[{"type":"text","text":"hello "},{"type":"text","text":"claude"}],"usage":{"input_tokens":4,"output_tokens":3}}"#,
        )
        .await;

        let provider =
            AnthropicProvider::new("anthropic", base_url, "secret-key").expect("provider");
        let response = provider.generate(request()).await.expect("response");
        assert_eq!(response.text, "hello claude");
        assert_eq!(response.model, "claude-test");
        let usage = response.usage.expect("usage");
        assert_eq!(usage.prompt_tokens, Some(4));
        assert_eq!(usage.completion_tokens, Some(3));
        assert_eq!(usage.total_tokens, Some(7));

        let raw = rx.await.expect("request captured");
        assert!(raw.starts_with("POST /v1/messages"), "request line: {raw}");
        let lower = raw.to_ascii_lowercase();
        assert!(lower.contains("x-api-key: secret-key"));
        assert!(lower.contains("anthropic-version: 2023-06-01"));
        assert!(raw.contains("test-model"));
        assert!(raw.contains("max_tokens"));
        assert!(raw.contains("one JSON object"));
    }

    #[tokio::test]
    async fn gemini_provider_sends_generate_content_request_and_parses_reply() {
        let (base_url, rx) = spawn_mock(
            "200 OK",
            r#"{"modelVersion":"gemini-test","candidates":[{"content":{"parts":[{"text":"hi "},{"text":"gemini"}]}}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":2,"totalTokenCount":7}}"#,
        )
        .await;

        let provider = GeminiProvider::new("gemini", base_url, "gem-key").expect("provider");
        let response = provider.generate(request()).await.expect("response");
        assert_eq!(response.text, "hi gemini");
        assert_eq!(response.model, "gemini-test");
        assert_eq!(response.usage.expect("usage").total_tokens, Some(7));

        let raw = rx.await.expect("request captured");
        assert!(
            raw.starts_with("POST /v1beta/models/test-model:generateContent"),
            "request line: {raw}"
        );
        let lower = raw.to_ascii_lowercase();
        assert!(lower.contains("x-goog-api-key: gem-key"));
        assert!(raw.contains("application/json"));
        assert!(raw.contains("hello"));
        assert!(raw.contains("systemInstruction"));
    }
}
