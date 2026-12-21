//! Universal model-provider layer: Ollama, LM Studio / OpenAI-compatible, Anthropic, Gemini.
//!
//! Every backend exposes the same operations (`list_models`, `test_connection`, `stream_chat`,
//! `embed`). Request builders and stream parsers are pure functions and unit-tested; HTTP is
//! exercised against an in-process mock server. API keys travel only in headers and are scrubbed
//! from every error message.

mod anthropic;
mod gemini;
mod ollama;
mod openai;
mod sse;
#[cfg(test)]
mod tests;
mod types;

use std::time::{Duration, Instant};

use futures::StreamExt;
use reqwest::header::{HeaderName, HeaderValue};
use reqwest::{Client, Method, RequestBuilder, Response};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::{Error, Result};

pub use sse::LineBuffer;
pub use types::*;

const SHORT_TIMEOUT: Duration = Duration::from_secs(15);
const EMBED_TIMEOUT: Duration = Duration::from_secs(120);

/// Shared HTTP client. No overall timeout (streams can run long); per-request timeouts are set
/// on the short calls.
pub fn client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .user_agent(concat!("AiMitra/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default()
}

// ---------------------------------------------------------------- shared helpers

/// One parsed stream event.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ev {
    Token(String),
    Usage {
        prompt: Option<u32>,
        completion: Option<u32>,
        tps: Option<f32>,
    },
    Done,
}

type Parser = fn(&str) -> Result<Vec<Ev>>;

pub(crate) fn join(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

/// Base URL without a trailing `/{ver}` so users may paste either form.
pub(crate) fn root(base: &str, ver: &str) -> String {
    let b = base.trim().trim_end_matches('/');
    b.strip_suffix(&format!("/{ver}")).unwrap_or(b).to_string()
}

pub(crate) fn error_message(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.to_string();
    }
    if let Some(s) = v.get("message").and_then(Value::as_str) {
        return s.to_string();
    }
    v.to_string()
}

fn looks_secret(tok: &str) -> bool {
    tok.len() >= 20
        && (tok.starts_with("sk-")
            || tok.starts_with("sk_")
            || tok.starts_with("AIza")
            || tok.starts_with("key-"))
}

fn flush_token(tok: &mut String, out: &mut String) {
    if looks_secret(tok) {
        out.push_str("[redacted]");
    } else {
        out.push_str(tok);
    }
    tok.clear();
}

/// Removes the configured key and anything shaped like a well-known API key from `s`.
pub(crate) fn redact(s: &str, key: Option<&str>) -> String {
    let mut text = s.to_string();
    if let Some(k) = key.filter(|k| k.len() >= 4) {
        text = text.replace(k, "[redacted]");
    }
    let (mut out, mut tok) = (String::with_capacity(text.len()), String::new());
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            tok.push(ch);
        } else {
            flush_token(&mut tok, &mut out);
            out.push(ch);
        }
    }
    flush_token(&mut tok, &mut out);
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let head: String = s.chars().take(max).collect();
        format!("{head}…")
    }
}

/// Human-readable message from an error response body.
pub(crate) fn clean_error(status: u16, body: &str, key: Option<&str>) -> String {
    let msg = match serde_json::from_str::<Value>(body) {
        Ok(v) => v
            .get("error")
            .map(error_message)
            .or_else(|| v.get("message").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| body.to_string()),
        Err(_) => body.to_string(),
    };
    let msg = truncate(redact(msg.trim(), key).trim(), 500);
    if msg.is_empty() {
        format!("HTTP {status}")
    } else {
        msg
    }
}

/// Network failure with a friendly, URL-free message.
pub(crate) fn net_err(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Network("the request timed out".into())
    } else if e.is_connect() {
        Error::Network("could not connect — is the server running and the address correct?".into())
    } else {
        Error::Network(e.without_url().to_string())
    }
}

fn key_of(cfg: &ProviderConfig) -> Option<&str> {
    cfg.api_key.as_deref().filter(|k| !k.is_empty())
}

/// Builds a request with the provider's auth headers and any user-defined headers.
pub(crate) fn request(
    c: &Client,
    cfg: &ProviderConfig,
    method: Method,
    url: String,
) -> RequestBuilder {
    let mut rb = c.request(method, url);
    if let Some(k) = key_of(cfg) {
        rb = match cfg.kind {
            ProviderKind::OpenAiCompat | ProviderKind::Ollama => rb.bearer_auth(k),
            ProviderKind::Anthropic => rb.header("x-api-key", k),
            ProviderKind::Gemini => rb.header("x-goog-api-key", k),
        };
    }
    if cfg.kind == ProviderKind::Anthropic {
        rb = rb.header("anthropic-version", "2023-06-01");
    }
    for (name, value) in &cfg.extra_headers {
        if let (Ok(n), Ok(v)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value),
        ) {
            rb = rb.header(n, v);
        }
    }
    rb
}

pub(crate) async fn check(resp: Response, cfg: &ProviderConfig) -> Result<Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    Err(Error::Provider {
        status,
        message: clean_error(status, &body, key_of(cfg)),
    })
}

pub(crate) async fn get_json(c: &Client, cfg: &ProviderConfig, url: String) -> Result<Value> {
    let resp = request(c, cfg, Method::GET, url)
        .timeout(SHORT_TIMEOUT)
        .send()
        .await
        .map_err(net_err)?;
    check(resp, cfg).await?.json().await.map_err(net_err)
}

pub(crate) async fn post_json(
    c: &Client,
    cfg: &ProviderConfig,
    url: String,
    body: &Value,
    timeout: Duration,
) -> Result<Value> {
    let resp = request(c, cfg, Method::POST, url)
        .timeout(timeout)
        .json(body)
        .send()
        .await
        .map_err(net_err)?;
    check(resp, cfg).await?.json().await.map_err(net_err)
}

pub(crate) fn u32_of(v: &Value) -> Option<u32> {
    v.as_u64().map(|n| n.min(u32::MAX as u64) as u32)
}

// ---------------------------------------------------------------- public API

pub async fn list_models(c: &Client, cfg: &ProviderConfig) -> Result<Vec<ModelInfo>> {
    list_models_inner(c, cfg, true).await
}

async fn list_models_inner(
    c: &Client,
    cfg: &ProviderConfig,
    details: bool,
) -> Result<Vec<ModelInfo>> {
    match cfg.kind {
        ProviderKind::OpenAiCompat => openai::list(c, cfg).await,
        ProviderKind::Ollama => ollama::list(c, cfg, details).await,
        ProviderKind::Anthropic => anthropic::list(c, cfg).await,
        ProviderKind::Gemini => gemini::list(c, cfg).await,
    }
}

fn friendly(e: &Error) -> String {
    match e {
        Error::Provider {
            status: 401 | 403, ..
        } => "Authentication failed — check the API key.".into(),
        Error::Provider { status: 404, .. } => "Endpoint not found — check the base URL.".into(),
        Error::Provider { status: 429, .. } => {
            "Rate limited by the provider — try again shortly.".into()
        }
        Error::Provider { status, message } => format!("The server answered {status}: {message}"),
        Error::Network(m) => {
            let mut s = m.clone();
            if let Some(first) = s.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            format!("{s}.")
        }
        other => other.to_string(),
    }
}

/// Never fails: problems are reported in the returned status.
pub async fn test_connection(c: &Client, cfg: &ProviderConfig) -> ConnectionStatus {
    let start = Instant::now();
    let result = list_models_inner(c, cfg, false).await;
    let latency_ms = start.elapsed().as_millis() as u64;
    match result {
        Ok(models) => ConnectionStatus {
            ok: true,
            latency_ms,
            message: format!("Connected — {} model(s) found.", models.len()),
            model_count: models.len(),
        },
        Err(e) => ConnectionStatus {
            ok: false,
            latency_ms,
            message: friendly(&e),
            model_count: 0,
        },
    }
}

#[derive(Default)]
struct Acc {
    text: String,
    prompt: Option<u32>,
    completion: Option<u32>,
    tps: Option<f32>,
}

impl Acc {
    /// Applies events; returns true when the stream signalled completion.
    fn apply(&mut self, events: Vec<Ev>, on_token: &mut (dyn FnMut(&str) + Send)) -> bool {
        let mut done = false;
        for ev in events {
            match ev {
                Ev::Token(t) => {
                    self.text.push_str(&t);
                    on_token(&t);
                }
                Ev::Usage {
                    prompt,
                    completion,
                    tps,
                } => {
                    self.prompt = prompt.or(self.prompt);
                    self.completion = completion.or(self.completion);
                    self.tps = tps.or(self.tps);
                }
                Ev::Done => done = true,
            }
        }
        done
    }
}

fn parse_checked(parse: Parser, line: &str, key: Option<&str>) -> Result<Vec<Ev>> {
    parse(line).map_err(|e| match e {
        Error::Provider { status, message } => Error::Provider {
            status,
            message: truncate(&redact(&message, key), 500),
        },
        other => other,
    })
}

async fn drive(
    resp: Response,
    cfg: &ProviderConfig,
    cancel: &CancellationToken,
    on_token: &mut (dyn FnMut(&str) + Send),
    parse: Parser,
    start: Instant,
) -> Result<ChatOutcome> {
    let key = key_of(cfg);
    let mut stream = resp.bytes_stream();
    let mut lines = sse::LineBuffer::default();
    let mut acc = Acc::default();
    let mut stopped = false;
    let mut finished = false;
    let mut first_token_ms: Option<u64> = None;
    let mut tap = |t: &str| {
        if first_token_ms.is_none() && !t.is_empty() {
            first_token_ms = Some(start.elapsed().as_millis() as u64);
        }
        on_token(t)
    };

    'outer: loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => { stopped = true; break; }
            chunk = stream.next() => match chunk {
                None => break,
                Some(Err(e)) => return Err(net_err(e)),
                Some(Ok(bytes)) => {
                    for line in lines.push(&bytes) {
                        if acc.apply(parse_checked(parse, &line, key)?, &mut tap) {
                            finished = true;
                            break 'outer;
                        }
                    }
                }
            }
        }
    }
    if !stopped && !finished {
        if let Some(line) = lines.finish() {
            acc.apply(parse_checked(parse, &line, key)?, &mut tap);
        }
    }
    drop(stream); // closes the connection when stopping early

    let duration_ms = start.elapsed().as_millis() as u64;
    let tps = acc.tps.or_else(|| match (acc.completion, duration_ms) {
        (Some(n), ms) if ms > 0 => Some(n as f32 * 1000.0 / ms as f32),
        _ => None,
    });
    Ok(ChatOutcome {
        text: acc.text,
        prompt_tokens: acc.prompt,
        completion_tokens: acc.completion,
        duration_ms,
        tokens_per_second: tps,
        stopped,
        first_token_ms,
        retries: 0,
    })
}

/// Streams a reply, calling `on_token` for each text piece. Cancelling returns `Ok` with
/// `stopped = true` and the text received so far.
pub async fn stream_chat(
    c: &Client,
    cfg: &ProviderConfig,
    req: &ChatRequest,
    cancel: &CancellationToken,
    on_token: &mut (dyn FnMut(&str) + Send),
) -> Result<ChatOutcome> {
    if req.model.trim().is_empty() {
        return Err(Error::Invalid("no model selected".into()));
    }
    if req.messages.is_empty() {
        return Err(Error::Invalid("no messages to send".into()));
    }
    let start = Instant::now();
    let mut retries = 0u32;
    loop {
        let (rb, parser): (RequestBuilder, Parser) = match cfg.kind {
            ProviderKind::OpenAiCompat => (openai::chat_request(c, cfg, req), openai::parse_line),
            ProviderKind::Ollama => (ollama::chat_request(c, cfg, req), ollama::parse_line),
            ProviderKind::Anthropic => {
                (anthropic::chat_request(c, cfg, req), anthropic::parse_line)
            }
            ProviderKind::Gemini => (gemini::chat_request(c, cfg, req), gemini::parse_line),
        };
        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Ok(ChatOutcome { stopped: true, retries, ..Default::default() });
            }
            r = rb.send() => r.map_err(net_err)?,
        };
        let status = resp.status().as_u16();
        if retries < MAX_RETRIES && is_temporary(status) {
            // Only errors that arrive before any text are repeated, so a reply is never duplicated.
            let wait = retry_delay(
                resp.headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok()),
                retries,
            );
            drop(resp);
            retries += 1;
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(ChatOutcome { stopped: true, retries, ..Default::default() }),
                _ = tokio::time::sleep(wait) => {}
            }
            continue;
        }
        let resp = check(resp, cfg).await?;
        let mut out = drive(resp, cfg, cancel, on_token, parser, start).await?;
        out.retries = retries;
        return Ok(out);
    }
}

/// Most times one request is repeated after a temporary error.
const MAX_RETRIES: u32 = 2;

/// Rate limiting and temporary overload. Other 5xx errors and every 4xx are not repeated.
fn is_temporary(status: u16) -> bool {
    matches!(status, 429 | 502 | 503 | 504)
}

/// `Retry-After` (seconds) when the server gives one, capped at 5 s; otherwise 0.5 s, then 1.5 s.
fn retry_delay(retry_after: Option<&str>, attempt: u32) -> Duration {
    if let Some(secs) = retry_after.and_then(|v| v.trim().parse::<u64>().ok()) {
        return Duration::from_secs(secs.min(5));
    }
    Duration::from_millis(if attempt == 0 { 500 } else { 1500 })
}

/// Non-streaming convenience: returns the full reply text.
pub async fn complete_once(c: &Client, cfg: &ProviderConfig, req: &ChatRequest) -> Result<String> {
    let cancel = CancellationToken::new();
    let mut sink = |_: &str| {};
    Ok(stream_chat(c, cfg, req, &cancel, &mut sink).await?.text)
}

/// Embeds each input; the result has one vector per input, in order.
pub async fn embed(
    c: &Client,
    cfg: &ProviderConfig,
    model: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>> {
    if inputs.is_empty() {
        return Ok(vec![]);
    }
    if model.trim().is_empty() {
        return Err(Error::Invalid("no embedding model selected".into()));
    }
    let vectors = match cfg.kind {
        ProviderKind::OpenAiCompat => openai::embed(c, cfg, model, inputs).await?,
        ProviderKind::Ollama => ollama::embed(c, cfg, model, inputs).await?,
        ProviderKind::Gemini => gemini::embed(c, cfg, model, inputs).await?,
        ProviderKind::Anthropic => return Err(Error::Invalid("no embeddings API".into())),
    };
    if vectors.len() != inputs.len() {
        return Err(Error::Other(format!(
            "provider returned {} embeddings for {} inputs",
            vectors.len(),
            inputs.len()
        )));
    }
    Ok(vectors)
}

pub(crate) const EMBED_REQUEST_TIMEOUT: Duration = EMBED_TIMEOUT;

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn redacts_key_and_key_shaped_tokens() {
        let s = redact(
            "bad key sk-ABCDEFGHIJKLMNOPQRSTUV and mine hunter2xyz",
            Some("hunter2xyz"),
        );
        assert!(!s.contains("sk-ABCDEF"));
        assert!(!s.contains("hunter2xyz"));
        assert!(s.contains("[redacted]"));
        assert_eq!(
            redact("model gpt-4o not found", None),
            "model gpt-4o not found"
        );
    }

    #[test]
    fn clean_error_shapes() {
        assert_eq!(
            clean_error(400, r#"{"error":{"message":"nope"}}"#, None),
            "nope"
        );
        assert_eq!(clean_error(400, r#"{"error":"plain"}"#, None), "plain");
        assert_eq!(clean_error(500, "", None), "HTTP 500");
        let long = "x ".repeat(600);
        assert!(clean_error(500, &long, None).chars().count() <= 501);
    }

    #[test]
    fn url_helpers() {
        assert_eq!(root("http://h:1/v1/", "v1"), "http://h:1");
        assert_eq!(root("http://h:1", "v1"), "http://h:1");
        assert_eq!(join("http://h/", "/a/b"), "http://h/a/b");
    }

    #[test]
    fn params_merge_request_wins() {
        let preset = GenParams {
            temperature: Some(0.2),
            max_tokens: Some(100),
            stop: vec!["a".into()],
            ..Default::default()
        };
        let req = GenParams {
            temperature: Some(0.9),
            ..Default::default()
        };
        let m = req.merged_over(&preset);
        assert_eq!(m.temperature, Some(0.9));
        assert_eq!(m.max_tokens, Some(100));
        assert_eq!(m.stop, vec!["a".to_string()]);
    }

    #[test]
    fn config_never_leaks_key() {
        let mut c = ProviderConfig::new("x", "X", ProviderKind::Gemini, "http://h");
        c.api_key = Some("topsecretvalue".into());
        c.extra_headers.insert("X-Org".into(), "orgsecret".into());
        assert!(!format!("{c:?}").contains("topsecretvalue"));
        assert!(!serde_json::to_string(&c)
            .unwrap()
            .contains("topsecretvalue"));
        let v = c.view().to_string();
        assert!(!v.contains("topsecretvalue") && !v.contains("orgsecret"));
        assert!(v.contains("\"hasApiKey\":true"));
        let back: ProviderConfig = serde_json::from_str(
            r#"{"id":"a","name":"A","kind":"openai_compat","baseUrl":"http://h","apiKey":"k"}"#,
        )
        .unwrap();
        assert_eq!(back.api_key.as_deref(), Some("k"));
        assert!(back.enabled);
        assert_eq!(ProviderConfig::presets().len(), 5);
    }
}
