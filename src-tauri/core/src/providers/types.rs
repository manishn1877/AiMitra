//! Shared provider types. Serde: camelCase fields, snake_case enums.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderKind {
    /// LM Studio, llama.cpp llama-server, vLLM, OpenAI, OpenRouter, any custom endpoint.
    #[serde(rename = "openai_compat")]
    OpenAiCompat,
    #[serde(rename = "ollama")]
    Ollama,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "gemini")]
    Gemini,
}

fn default_true() -> bool {
    true
}

/// A configured connection. `api_key` is never serialized (store it with the secrets module and
/// fill it in before calling the client); `Debug` redacts it too.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(default, skip_serializing)]
    pub api_key: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub extra_headers: BTreeMap<String, String>,
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<&String> = self.extra_headers.keys().collect();
        f.debug_struct("ProviderConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("enabled", &self.enabled)
            .field("extra_header_names", &headers)
            .finish()
    }
}

impl ProviderConfig {
    pub fn new(id: &str, name: &str, kind: ProviderKind, base_url: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            base_url: base_url.into(),
            api_key: None,
            enabled: true,
            extra_headers: BTreeMap::new(),
        }
    }

    pub fn has_api_key(&self) -> bool {
        self.api_key.as_deref().is_some_and(|k| !k.is_empty())
    }

    /// Copy that is safe to hand to the UI: no key, header values hidden.
    pub fn redacted(&self) -> Self {
        let mut c = self.clone();
        c.api_key = None;
        for v in c.extra_headers.values_mut() {
            *v = "***".into();
        }
        c
    }

    /// JSON for the UI: redacted config plus `hasApiKey`.
    pub fn view(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self.redacted()).unwrap_or_default();
        v["hasApiKey"] = self.has_api_key().into();
        v
    }

    /// Suggested connections (disabled until the user enables them, except local ones).
    pub fn presets() -> Vec<ProviderConfig> {
        let mut out = vec![
            Self::new(
                "ollama",
                "Ollama",
                ProviderKind::Ollama,
                "http://127.0.0.1:11434",
            ),
            Self::new(
                "lmstudio",
                "LM Studio",
                ProviderKind::OpenAiCompat,
                "http://127.0.0.1:1234/v1",
            ),
            Self::new(
                "openai",
                "OpenAI",
                ProviderKind::OpenAiCompat,
                "https://api.openai.com/v1",
            ),
            Self::new(
                "anthropic",
                "Anthropic",
                ProviderKind::Anthropic,
                "https://api.anthropic.com",
            ),
            Self::new(
                "gemini",
                "Google Gemini",
                ProviderKind::Gemini,
                "https://generativelanguage.googleapis.com",
            ),
        ];
        for p in out.iter_mut().filter(|p| !p.base_url.contains("127.0.0.1")) {
            p.enabled = false; // cloud providers stay off until a key is added
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageData {
    pub mime: String,
    pub base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    #[serde(default)]
    pub images: Vec<ImageData>,
}

impl ChatMessage {
    pub fn new(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            images: vec![],
        }
    }
    pub fn system(c: impl Into<String>) -> Self {
        Self::new(Role::System, c)
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self::new(Role::User, c)
    }
    pub fn assistant(c: impl Into<String>) -> Self {
        Self::new(Role::Assistant, c)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GenParams {
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub max_tokens: Option<u32>,
    pub stop: Vec<String>,
    pub seed: Option<i64>,
    pub top_k: Option<u32>,
    pub presence_penalty: Option<f32>,
    pub frequency_penalty: Option<f32>,
}

impl GenParams {
    /// Request params beat preset params: every value set on `self` wins, gaps come from `base`.
    pub fn merged_over(&self, base: &GenParams) -> GenParams {
        GenParams {
            temperature: self.temperature.or(base.temperature),
            top_p: self.top_p.or(base.top_p),
            max_tokens: self.max_tokens.or(base.max_tokens),
            stop: if self.stop.is_empty() {
                base.stop.clone()
            } else {
                self.stop.clone()
            },
            seed: self.seed.or(base.seed),
            top_k: self.top_k.or(base.top_k),
            presence_penalty: self.presence_penalty.or(base.presence_penalty),
            frequency_penalty: self.frequency_penalty.or(base.frequency_penalty),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub params: GenParams,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub provider_id: String,
    pub context_length: Option<u32>,
    pub supports_vision: Option<bool>,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionStatus {
    pub ok: bool,
    pub latency_ms: u64,
    pub message: String,
    pub model_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatOutcome {
    pub text: String,
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub duration_ms: u64,
    pub tokens_per_second: Option<f32>,
    pub stopped: bool,
    /// Milliseconds from sending the request to the first piece of text.
    #[serde(default)]
    pub first_token_ms: Option<u64>,
    /// How many times the request was repeated after a temporary provider error.
    #[serde(default)]
    pub retries: u32,
}
