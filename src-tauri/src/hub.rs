//! The "hub": everything new in AiMitra 0.4 that lives in `aimitra-core` (providers, conversations,
//! memory, documents, MCP) exposed as Tauri commands. All logic worth testing is in the core
//! crate; this file only adapts it to the app (events, state, the local llama-server).

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aimitra_core::mcp::{
    with_timeout, ApprovalDecision, ApprovalRequest, Approver, BoxFuture, LogSink, McpConfig,
    McpManager, ToolLog,
};
use aimitra_core::prompt;
use aimitra_core::providers::{
    self, ChatMessage, ChatOutcome, ChatRequest, ConnectionStatus, GenParams, ImageData, ModelInfo,
    ProviderConfig, ProviderKind,
};
use aimitra_core::rag::{self, memory, retrieve};
use aimitra_core::secrets::{self, SecretStore};
use aimitra_core::store::{Message, Store};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::chat::GenerationGuard;
use crate::AppState;

pub(crate) fn s<E: ToString>(e: E) -> String {
    e.to_string()
}

/// Provider id of the built-in on-device llama.cpp engine.
pub const LOCAL_ID: &str = "local";

pub struct Hub {
    pub store: Arc<Store>,
    pub secrets: Box<dyn SecretStore>,
    pub mcp: Arc<McpManager>,
    pub skills: aimitra_core::skills::SkillStore,
    pub http: reqwest::Client,
    streams: Mutex<HashMap<String, CancellationToken>>,
    approvals: Mutex<HashMap<String, oneshot::Sender<ApprovalDecision>>>,
    /// Approvals for built-in agent tools; see `agent_gate`.
    pub(crate) tickets: aimitra_core::tickets::Tickets<()>,
    pub(crate) write_tickets: aimitra_core::tickets::Tickets<crate::agent_gate::WriteProposal>,
    next_id: AtomicU64,
}

impl Hub {
    pub fn open(dir: &Path) -> Result<Hub, String> {
        std::fs::create_dir_all(dir).map_err(s)?;
        let store = Arc::new(Store::open(&dir.join("aimitra.db")).map_err(s)?);
        let log = Arc::new(ToolLog::new());
        log.set_sink(store.clone() as Arc<dyn LogSink>);
        let cfg = store
            .get_setting("mcp_config")
            .map_err(s)?
            .and_then(|v| McpConfig::from_json(&v.to_string()).ok())
            .unwrap_or_default();
        Ok(Hub {
            secrets: secrets::auto(dir),
            mcp: Arc::new(McpManager::new(cfg, log)),
            skills: aimitra_core::skills::SkillStore::new(dir.join("skills")),
            store,
            http: providers::client(),
            streams: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
            tickets: aimitra_core::tickets::Tickets::new(),
            write_tickets: aimitra_core::tickets::Tickets::new(),
            next_id: AtomicU64::new(1),
        })
    }

    /// Saved retrieval settings (defaults when none or unreadable).
    pub fn rag_settings(&self) -> rag::settings::RagSettings {
        self.store
            .get_setting("rag")
            .ok()
            .flatten()
            .and_then(|v| serde_json::from_value::<rag::settings::RagSettings>(v).ok())
            .unwrap_or_default()
            .normalized()
    }

    fn new_token(&self, request_id: &str) -> CancellationToken {
        let t = CancellationToken::new();
        self.streams
            .lock()
            .insert(request_id.to_string(), t.clone());
        t
    }

    fn persist_mcp(&self) -> Result<(), String> {
        let v: Value = serde_json::from_str(&self.mcp.config().to_json()).map_err(s)?;
        self.store.set_setting("mcp_config", &v).map_err(s)
    }
}

// ---------------------------------------------------------------- providers

async fn local_config(st: &AppState) -> Result<ProviderConfig, String> {
    let port = st
        .settings
        .read()
        .await
        .port
        .checked_add(1)
        .ok_or("API port cannot be 65535")?;
    Ok(ProviderConfig::new(
        LOCAL_ID,
        "On this computer",
        ProviderKind::OpenAiCompat,
        &format!("http://127.0.0.1:{port}/v1"),
    ))
}

async fn resolve(hub: &Hub, st: &AppState, id: &str) -> Result<ProviderConfig, String> {
    if id == LOCAL_ID {
        if st.model_state.lock().current_model.is_none() {
            return Err("No on-device model is loaded. Pick one in the model menu or download one in Models.".into());
        }
        return local_config(st).await;
    }
    let mut p = hub
        .store
        .list_providers()
        .map_err(s)?
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| format!("Unknown provider '{id}'. Add it in Settings → Models."))?;
    p.api_key = hub
        .secrets
        .get(&secrets::provider_key_name(id))
        .map_err(s)?;
    Ok(p)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInput {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub extra_headers: BTreeMap<String, String>,
    /// New key. Empty / absent = keep the stored key.
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_key: bool,
}
fn yes() -> bool {
    true
}

#[tauri::command]
pub async fn providers_list(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let mut list = vec![json!({
        "id": LOCAL_ID, "name": "On this computer", "kind": "openai_compat", "builtin": true,
        "baseUrl": local_config(&state).await.map(|c| c.base_url).unwrap_or_default(), "enabled": true, "hasApiKey": false, "extraHeaders": {}
    })];
    for p in hub.store.list_providers().map_err(s)? {
        let has = hub
            .secrets
            .get(&secrets::provider_key_name(&p.id))
            .map(|k| k.is_some_and(|k| !k.is_empty()))
            .unwrap_or(false);
        let mut v = p.redacted().view();
        v["hasApiKey"] = has.into();
        list.push(v);
    }
    Ok(json!({ "providers": list, "secretBackend": hub.secrets.backend() }))
}

#[tauri::command]
pub fn provider_presets() -> Vec<Value> {
    ProviderConfig::presets().iter().map(|p| p.view()).collect()
}

fn merge_headers(
    existing: &BTreeMap<String, String>,
    incoming: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    // The UI only ever sees "***" for header values; keep the stored value when it is echoed back.
    incoming
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                if v == "***" {
                    existing.get(k).cloned().unwrap_or_default()
                } else {
                    v.clone()
                },
            )
        })
        .collect()
}

#[tauri::command]
pub fn provider_save(hub: State<'_, Arc<Hub>>, input: ProviderInput) -> Result<(), String> {
    if input.id == LOCAL_ID {
        return Err("The on-device engine is built in and cannot be edited.".into());
    }
    let id: String = input.id.trim().to_lowercase();
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Provider id may only contain letters, digits, - and _.".into());
    }
    let existing = hub
        .store
        .list_providers()
        .map_err(s)?
        .into_iter()
        .find(|p| p.id == id);
    let headers = merge_headers(
        &existing.map(|p| p.extra_headers).unwrap_or_default(),
        &input.extra_headers,
    );
    let mut cfg = ProviderConfig::new(&id, &input.name, input.kind, &input.base_url);
    cfg.enabled = input.enabled;
    cfg.extra_headers = headers;
    hub.store.save_provider(&cfg).map_err(s)?;
    let key_name = secrets::provider_key_name(&id);
    if input.clear_key {
        hub.secrets.delete(&key_name).map_err(s)?;
    } else if let Some(k) = input
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    {
        hub.secrets.set(&key_name, k).map_err(s)?;
    }
    Ok(())
}

#[tauri::command]
pub fn provider_delete(hub: State<'_, Arc<Hub>>, id: String) -> Result<(), String> {
    hub.store.delete_provider(&id).map_err(s)?;
    hub.secrets
        .delete(&secrets::provider_key_name(&id))
        .map_err(s)
}

/// Tests unsaved values (so a wrong key is caught before it is saved).
#[tauri::command]
pub async fn provider_test(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    input: ProviderInput,
) -> Result<ConnectionStatus, String> {
    if input.id == LOCAL_ID {
        let cfg = local_config(&state).await?;
        return Ok(providers::test_connection(&hub.http, &cfg).await);
    }
    let id = input.id.trim().to_lowercase();
    let stored = hub
        .store
        .list_providers()
        .map_err(s)?
        .into_iter()
        .find(|p| p.id == id);
    let mut cfg = ProviderConfig::new(&id, &input.name, input.kind, &input.base_url);
    cfg.extra_headers = merge_headers(
        &stored.map(|p| p.extra_headers).unwrap_or_default(),
        &input.extra_headers,
    );
    cfg.api_key = match input
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty())
    {
        Some(k) => Some(k.to_string()),
        None if input.clear_key => None,
        None => hub
            .secrets
            .get(&secrets::provider_key_name(&id))
            .map_err(s)?,
    };
    Ok(providers::test_connection(&hub.http, &cfg).await)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModels {
    pub provider_id: String,
    pub models: Vec<ModelInfo>,
    pub error: Option<String>,
}

async fn models_of(hub: &Hub, st: &AppState, id: &str) -> ProviderModels {
    let out = async {
        if id == LOCAL_ID {
            let cur = st.model_state.lock().current_model.clone();
            return Ok(cur
                .map(|m| {
                    vec![ModelInfo {
                        id: m.clone(),
                        name: m,
                        provider_id: LOCAL_ID.into(),
                        context_length: Some(st.model_state.lock().context_length),
                        supports_vision: None,
                        size_bytes: None,
                    }]
                })
                .unwrap_or_default());
        }
        let cfg = resolve(hub, st, id)
            .await
            .map_err(aimitra_core::Error::Other)?;
        providers::list_models(&hub.http, &cfg).await
    }
    .await;
    match out {
        Ok(models) => ProviderModels {
            provider_id: id.into(),
            models,
            error: None,
        },
        Err(e) => ProviderModels {
            provider_id: id.into(),
            models: vec![],
            error: Some(e.to_string()),
        },
    }
}

#[tauri::command]
pub async fn provider_models(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<ProviderModels, String> {
    Ok(models_of(&hub, &state, &id).await)
}

/// Models of every enabled provider, fetched in parallel; one failing provider never hides the others.
#[tauri::command]
pub async fn models_all(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<ProviderModels>, String> {
    let mut ids = vec![LOCAL_ID.to_string()];
    ids.extend(
        hub.store
            .list_providers()
            .map_err(s)?
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| p.id),
    );
    Ok(futures::future::join_all(ids.iter().map(|id| models_of(&hub, &state, id))).await)
}

// --------------------------------------------------------------------- chat

#[derive(Debug, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendArgs {
    pub request_id: String,
    /// Skills the user picked for this message (`/name`). Only enabled, user-invocable ones apply.
    #[serde(default)]
    pub skill_names: Vec<String>,
    pub conversation_id: Option<String>,
    /// Message to reply to / branch under. Default: the current leaf.
    pub parent_id: Option<String>,
    /// Start a new root (editing the first message).
    #[serde(default)]
    pub as_root: bool,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub images: Vec<ImageData>,
    pub provider_id: String,
    pub model: String,
    pub persona_id: Option<String>,
    #[serde(default)]
    pub params: GenParams,
    #[serde(default = "yes")]
    pub use_memory: bool,
    pub document_ids: Option<Vec<String>>,
    #[serde(default)]
    pub doc_scopes: Vec<String>,
    pub project_id: Option<String>,
    pub folder_id: Option<String>,
    /// Answer this existing user message again (regenerate) instead of adding a new one.
    pub regenerate_of: Option<String>,
    #[serde(default)]
    pub now: String,
    /// What the model should see instead of the stored text of the final user message
    /// (used to add project-code context without saving it in the chat).
    pub prompt_override: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub conversation_id: String,
    pub user_message: Option<Message>,
    pub assistant_message: Message,
    pub sources: Vec<retrieve::Source>,
    pub outcome: ChatOutcome,
    pub suggested_memories: Vec<memory::Memory>,
}

#[derive(Debug, Clone, Deserialize)]
struct EmbeddingSetting {
    #[serde(rename = "providerId")]
    provider_id: String,
    model: String,
}

fn embedding_setting(hub: &Hub) -> Option<EmbeddingSetting> {
    hub.store
        .get_setting("embedding")
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_value(v).ok())
        .filter(|e: &EmbeddingSetting| !e.model.is_empty())
}

/// Embedding of `text` if an embedding model is configured and reachable (best effort).
async fn embed_query(hub: &Hub, st: &AppState, text: &str) -> Option<(Vec<f32>, String)> {
    let e = embedding_setting(hub)?;
    let cfg = resolve(hub, st, &e.provider_id).await.ok()?;
    let mut v = tokio::time::timeout(
        Duration::from_secs(8),
        providers::embed(&hub.http, &cfg, &e.model, &[text.to_string()]),
    )
    .await
    .ok()?
    .ok()?;
    let first = v.pop()?;
    Some((first, format!("{}::{}", e.provider_id, e.model)))
}

fn base_params(st_settings: &crate::Settings) -> GenParams {
    GenParams {
        temperature: Some(st_settings.temperature),
        top_p: Some(st_settings.top_p),
        max_tokens: Some(st_settings.max_tokens),
        ..Default::default()
    }
}

fn persona_params(v: &Value) -> GenParams {
    serde_json::from_value(v.clone()).unwrap_or_default()
}

fn timing_meta(o: &ChatOutcome) -> Value {
    json!({ "tokens": o.completion_tokens, "tokensPerSecond": o.tokens_per_second, "generationMs": o.duration_ms, "firstTokenMs": o.first_token_ms, "retries": o.retries })
}

#[tauri::command]
pub async fn chat_send(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    args: SendArgs,
) -> Result<SendResult, String> {
    let hub = hub.inner().clone();
    let st = state.inner().clone();
    let is_local = args.provider_id == LOCAL_ID;
    let cfg = resolve(&hub, &st, &args.provider_id).await?;
    if args.regenerate_of.is_none()
        && args.content.trim().is_empty()
        && args.attachments.is_empty()
        && args.images.is_empty()
    {
        return Err("There is no message to send.".into());
    }
    let settings = st.settings.read().await.clone();

    // --- conversation + user message --------------------------------------------------
    let conv = match &args.conversation_id {
        Some(id) => hub.store.get_conversation(id).map_err(s)?,
        None => hub
            .store
            .create_conversation(
                "",
                args.folder_id.as_deref(),
                args.project_id.as_deref(),
                args.persona_id.as_deref(),
            )
            .map_err(s)?,
    };
    let (user_msg, new_user) = match &args.regenerate_of {
        Some(id) => (hub.store.get_message(id).map_err(s)?, None),
        None => {
            let parent = if args.as_root {
                None
            } else {
                args.parent_id
                    .clone()
                    .or_else(|| conv.current_message_id.clone())
            };
            let meta = json!({
                "attachments": args.attachments.iter().map(|a| json!({"name": a.name, "text": a.text})).collect::<Vec<_>>(),
                "images": args.images,
            });
            let m = hub
                .store
                .add_message(
                    &conv.id,
                    parent.as_deref(),
                    "user",
                    &args.content,
                    None,
                    meta,
                )
                .map_err(s)?;
            (m.clone(), Some(m))
        }
    };
    if let Some(p) = &args.persona_id {
        hub.store
            .set_conversation_links(&conv.id, None, Some(Some(p.as_str())), None, None)
            .map_err(s)?;
    }
    let model_ref = format!("{}::{}", args.provider_id, args.model);
    hub.store
        .set_conversation_links(&conv.id, None, None, Some(Some(model_ref.as_str())), None)
        .map_err(s)?;
    let conv = hub.store.get_conversation(&conv.id).map_err(s)?;
    let path = hub.store.path_to(&user_msg.id).map_err(s)?;

    // --- persona, instructions, memory, documents -------------------------------------
    let persona = match args.persona_id.as_deref().or(conv.persona_id.as_deref()) {
        Some(id) => hub.store.get_persona(id).ok(),
        None => None,
    };
    let mut custom = hub
        .store
        .get_setting("custom_instructions")
        .map_err(s)?
        .and_then(|v| v.as_str().map(String::from));
    if !args.skill_names.is_empty() {
        let picked: Vec<_> = args
            .skill_names
            .iter()
            .take(3)
            .filter_map(|n| hub.skills.get(n).ok())
            .filter(|k| k.user_invocable)
            .collect();
        let block = aimitra_core::skills::prompt_block(&picked);
        if !block.is_empty() {
            custom = Some(match custom {
                Some(c) if !c.trim().is_empty() => format!("{c}\n\n{block}"),
                _ => block,
            });
        }
    }
    let query_text = user_msg.content.clone();
    let wants_docs =
        args.document_ids.as_ref().is_some_and(|d| !d.is_empty()) || !args.doc_scopes.is_empty();
    let emb = if args.use_memory || wants_docs {
        embed_query(&hub, &st, &query_text).await
    } else {
        None
    };
    let project = args.project_id.clone().or_else(|| conv.project_id.clone());

    let mut suggested = Vec::new();
    let memory_block = if args.use_memory {
        hub.store
            .with_conn(|c| {
                let q = memory::MemoryQuery {
                    text: query_text.clone(),
                    embedding: emb.as_ref().map(|e| e.0.clone()),
                    embedding_model: emb.as_ref().map(|e| e.1.clone()),
                    project: project.clone(),
                    top_k: 6,
                };
                let mems = memory::relevant(c, &q)?;
                memory::inject_block(c, &mems, 2000)
            })
            .map_err(s)?
    } else {
        String::new()
    };
    if new_user.is_some() && args.use_memory {
        for text in memory::suggest_memories(&args.content) {
            let _ = hub.store.with_conn(|c| {
                let dup = memory::list(
                    c,
                    &memory::MemoryFilter {
                        text: Some(text.clone()),
                        ..Default::default()
                    },
                )?
                .iter()
                .any(|m| m.content.eq_ignore_ascii_case(&text));
                if !dup {
                    suggested.push(memory::create(c, "global", "fact", &text, "suggested")?);
                }
                Ok(())
            });
        }
    }

    let mut sources = Vec::new();
    let doc_context = if wants_docs {
        let mut map = hub.store.get_citations(&conv.id).map_err(s)?;
        let rag_cfg = hub.rag_settings();
        let q = retrieve::SearchQuery {
            text: query_text.clone(),
            embedding: emb.as_ref().map(|e| e.0.clone()),
            embedding_model: emb.as_ref().map(|e| e.1.clone()),
            scopes: args.doc_scopes.clone(),
            document_ids: args.document_ids.clone(),
            top_k: rag_cfg.top_k,
            min_score: rag_cfg.min_score,
            ..Default::default()
        };
        let hits = hub
            .store
            .with_conn(|c| retrieve::search(c, &q))
            .map_err(s)?;
        let (ctx, src) = retrieve::build_context(&hits, &mut map);
        sources = src;
        hub.store.set_citations(&conv.id, &map).map_err(s)?;
        Some(if hits.is_empty() {
            "<context>\n(no relevant passages were found in the selected documents)\n</context>"
                .to_string()
        } else {
            ctx
        })
    } else {
        None
    };

    // --- prompt ---------------------------------------------------------------------------
    let context_tokens = if is_local {
        st.model_state.lock().context_length
    } else {
        0
    };
    let history = prompt::after_watermark(&path, conv.summary_upto.as_deref()).to_vec();
    let mut messages = prompt::build_messages(&prompt::PromptInputs {
        persona_prompt: persona.as_ref().map(|p| p.system_prompt.as_str()),
        custom_instructions: custom.as_deref(),
        memory_block: &memory_block,
        doc_context: doc_context.as_deref(),
        summary: if conv
            .summary_upto
            .as_deref()
            .is_some_and(|u| path.iter().any(|m| m.id == u))
        {
            conv.summary.as_deref()
        } else {
            None
        },
        history: &history,
        char_budget: if context_tokens > 0 {
            prompt::char_budget_for_context(context_tokens)
        } else {
            60_000
        },
        now: &args.now,
    });
    if let Some(over) = args
        .prompt_override
        .as_deref()
        .filter(|o| !o.trim().is_empty())
    {
        if let Some(last) = messages
            .iter_mut()
            .rev()
            .find(|m| m.role == providers::Role::User)
        {
            last.content = over.to_string();
        }
    }
    let params = args
        .params
        .merged_over(
            &persona
                .as_ref()
                .map(|p| persona_params(&p.params))
                .unwrap_or_default(),
        )
        .merged_over(&base_params(&settings));
    let req = ChatRequest {
        model: args.model.clone(),
        messages,
        params,
    };

    // --- stream ---------------------------------------------------------------------------
    let _guard = if is_local {
        Some(GenerationGuard::start(&st)?.0)
    } else {
        None
    };
    let token = hub.new_token(&args.request_id);
    let started = Instant::now();
    let (app2, rid) = (app.clone(), args.request_id.clone());
    let outcome = providers::stream_chat(&hub.http, &cfg, &req, &token, &mut |t: &str| {
        let _ = app2.emit("chat:token", json!({ "requestId": rid, "text": t }));
    })
    .await;
    hub.streams.lock().remove(&args.request_id);
    let outcome = outcome.map_err(|e| e.to_string())?;
    if is_local {
        if let Some(tps) = outcome.tokens_per_second {
            *st.last_tokens_per_second.write().await = Some(tps);
        }
        *st.last_model_activity.write().await = Instant::now();
    }
    let _ = started;

    let mut meta = json!({ "timing": timing_meta(&outcome), "providerId": args.provider_id, "stopped": outcome.stopped });
    if !sources.is_empty() {
        meta["sources"] = serde_json::to_value(&sources).unwrap_or_default();
    }
    let assistant = hub
        .store
        .add_message(
            &conv.id,
            Some(&user_msg.id),
            "assistant",
            &outcome.text,
            Some(&model_ref),
            meta,
        )
        .map_err(s)?;
    Ok(SendResult {
        conversation_id: conv.id,
        user_message: new_user,
        assistant_message: assistant,
        sources,
        outcome,
        suggested_memories: suggested,
    })
}

/// Stateless streaming call (agents, tools): nothing is saved, no memory or documents are added.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // injected Tauri state counts toward the limit
pub async fn chat_raw(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    request_id: String,
    provider_id: String,
    model: String,
    messages: Vec<ChatMessage>,
    params: Option<GenParams>,
) -> Result<ChatOutcome, String> {
    let (hub, st) = (hub.inner().clone(), state.inner().clone());
    if messages.is_empty() {
        return Err("There is no message to send.".into());
    }
    let cfg = resolve(&hub, &st, &provider_id).await?;
    let _guard = if provider_id == LOCAL_ID {
        Some(GenerationGuard::start(&st)?.0)
    } else {
        None
    };
    let settings = st.settings.read().await.clone();
    let req = ChatRequest {
        model,
        messages,
        params: params
            .unwrap_or_default()
            .merged_over(&base_params(&settings)),
    };
    let token = hub.new_token(&request_id);
    let (app2, rid) = (app.clone(), request_id.clone());
    let out = providers::stream_chat(&hub.http, &cfg, &req, &token, &mut |t: &str| {
        let _ = app2.emit("chat:token", json!({ "requestId": rid, "text": t }));
    })
    .await;
    hub.streams.lock().remove(&request_id);
    if provider_id == LOCAL_ID {
        *st.last_model_activity.write().await = Instant::now();
    }
    out.map_err(s)
}

#[tauri::command]
pub fn chat_cancel(hub: State<'_, Arc<Hub>>, request_id: String) {
    // Cancel an exact id, or every compare stream that starts with "<id>:".
    let tokens: Vec<CancellationToken> = hub
        .streams
        .lock()
        .iter()
        .filter(|(k, _)| **k == request_id || k.starts_with(&format!("{request_id}:")))
        .map(|(_, t)| t.clone())
        .collect();
    for t in tokens {
        t.cancel();
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareTarget {
    pub provider_id: String,
    pub model: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareResult {
    pub index: usize,
    pub provider_id: String,
    pub model: String,
    pub outcome: Option<ChatOutcome>,
    pub error: Option<String>,
}

/// Sends one prompt to several models at once. Nothing is saved; tokens stream as
/// `chat:token` events with requestId `"<requestId>:<index>"`.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // injected Tauri state counts toward the limit
pub async fn chat_compare(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    request_id: String,
    prompt_text: String,
    targets: Vec<CompareTarget>,
    params: Option<GenParams>,
    system: Option<String>,
) -> Result<Vec<CompareResult>, String> {
    if prompt_text.trim().is_empty() {
        return Err("Type a prompt to compare.".into());
    }
    if targets.len() < 2 || targets.len() > 4 {
        return Err("Pick 2 to 4 models to compare.".into());
    }
    if targets.iter().filter(|t| t.provider_id == LOCAL_ID).count() > 1 {
        return Err("Only one on-device model can run at a time. Pick one on-device model and the rest from other providers.".into());
    }
    let hub = hub.inner().clone();
    let st = state.inner().clone();
    let settings = st.settings.read().await.clone();
    let params = params
        .unwrap_or_default()
        .merged_over(&base_params(&settings));
    let sys = system
        .filter(|x| !x.trim().is_empty())
        .unwrap_or_else(|| prompt::DEFAULT_SYSTEM_PROMPT.to_string());

    let runs = targets.iter().enumerate().map(|(i, t)| {
        let (hub, st, app) = (hub.clone(), st.clone(), app.clone());
        let (rid, sys, text, params) = (
            format!("{request_id}:{i}"),
            sys.clone(),
            prompt_text.clone(),
            params.clone(),
        );
        async move {
            let res = async {
                let cfg = resolve(&hub, &st, &t.provider_id).await?;
                let _guard = if t.provider_id == LOCAL_ID {
                    Some(GenerationGuard::start(&st)?.0)
                } else {
                    None
                };
                let token = hub.new_token(&rid);
                let req = ChatRequest {
                    model: t.model.clone(),
                    messages: vec![ChatMessage::system(sys), ChatMessage::user(text)],
                    params,
                };
                let rid2 = rid.clone();
                let out =
                    providers::stream_chat(&hub.http, &cfg, &req, &token, &mut |tok: &str| {
                        let _ = app.emit("chat:token", json!({ "requestId": rid2, "text": tok }));
                    })
                    .await;
                hub.streams.lock().remove(&rid);
                out.map_err(|e| e.to_string())
            }
            .await;
            match res {
                Ok(o) => CompareResult {
                    index: i,
                    provider_id: t.provider_id.clone(),
                    model: t.model.clone(),
                    outcome: Some(o),
                    error: None,
                },
                Err(e) => CompareResult {
                    index: i,
                    provider_id: t.provider_id.clone(),
                    model: t.model.clone(),
                    outcome: None,
                    error: Some(e),
                },
            }
        }
    });
    Ok(futures::future::join_all(runs).await)
}

/// Non-streaming helper for summaries (picks the provider like chat does).
async fn complete(
    hub: &Hub,
    st: &Arc<AppState>,
    provider_id: &str,
    model: &str,
    messages: Vec<ChatMessage>,
) -> Result<String, String> {
    let cfg = resolve(hub, st, provider_id).await?;
    let _guard = if provider_id == LOCAL_ID {
        Some(GenerationGuard::start(st)?.0)
    } else {
        None
    };
    let req = ChatRequest {
        model: model.into(),
        messages,
        params: GenParams {
            temperature: Some(0.2),
            ..Default::default()
        },
    };
    providers::complete_once(&hub.http, &cfg, &req)
        .await
        .map_err(s)
}

/// Folds older turns into a summary. Nothing is deleted: the UI still shows every message, but the
/// model receives the summary instead of the folded turns (watermark design).
#[tauri::command]
pub async fn conv_compact(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    conversation_id: String,
    provider_id: String,
    model: String,
) -> Result<String, String> {
    let conv = hub.store.get_conversation(&conversation_id).map_err(s)?;
    let path: Vec<Message> = hub
        .store
        .current_path(&conversation_id)
        .map_err(s)?
        .into_iter()
        .map(|p| p.message)
        .collect();
    let live = prompt::after_watermark(&path, conv.summary_upto.as_deref());
    const KEEP: usize = 4;
    if live.len() <= KEEP + 1 {
        return Err("This conversation is still short, so there is nothing to compact yet.".into());
    }
    let fold = &live[..live.len() - KEEP];
    let transcript: String = fold
        .iter()
        .filter(|m| m.role == "user" || m.role == "assistant")
        .map(|m| {
            format!(
                "{}: {}\n",
                if m.role == "user" {
                    "User"
                } else {
                    "Assistant"
                },
                m.content.chars().take(3000).collect::<String>()
            )
        })
        .collect();
    let prev = conv
        .summary
        .as_deref()
        .filter(|_| conv.summary_upto.is_some());
    let summary = complete(
        &hub,
        &state,
        &provider_id,
        &model,
        prompt::summary_request(prev, &transcript),
    )
    .await?;
    let summary = summary.trim().to_string();
    if summary.is_empty() {
        return Err("The model returned an empty summary; nothing was changed.".into());
    }
    let upto = fold.last().map(|m| m.id.clone()).unwrap_or_default();
    hub.store
        .set_summary(&conversation_id, &summary, &upto)
        .map_err(s)?;
    Ok(summary)
}

#[tauri::command]
pub fn conv_clear_summary(hub: State<'_, Arc<Hub>>, conversation_id: String) -> Result<(), String> {
    hub.store.clear_summary(&conversation_id).map_err(s)
}

// ---------------------------------------------------------------- documents

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestResult {
    pub path: String,
    pub document: Option<rag::index::DocumentRecord>,
    pub error: Option<String>,
}

/// Indexes files the user picked in the file dialog. Parsing runs off the UI thread.
#[tauri::command]
pub async fn doc_ingest(
    hub: State<'_, Arc<Hub>>,
    paths: Vec<String>,
    scope: String,
) -> Result<Vec<IngestResult>, String> {
    let hub = hub.inner().clone();
    let cfg = hub.rag_settings();
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .map(|p| {
                let r = hub
                    .store
                    .with_conn(|c| rag::index::ingest_path_with(c, Path::new(&p), &scope, &cfg));
                match r {
                    Ok(d) => IngestResult {
                        path: p,
                        document: Some(d),
                        error: None,
                    },
                    Err(e) => IngestResult {
                        path: p,
                        document: None,
                        error: Some(e.to_string()),
                    },
                }
            })
            .collect()
    })
    .await
    .map_err(s)
}

/// Indexes the supported files in a folder (skipping hidden, ignored and oversized ones).
#[tauri::command]
pub async fn doc_ingest_folder(
    hub: State<'_, Arc<Hub>>,
    path: String,
    scope: String,
) -> Result<rag::index::FolderReport, String> {
    let hub = hub.inner().clone();
    let cfg = hub.rag_settings();
    tokio::task::spawn_blocking(move || {
        hub.store
            .with_conn(|c| rag::index::ingest_folder(c, Path::new(&path), &scope, &cfg))
            .map_err(s)
    })
    .await
    .map_err(s)?
}

/// Re-reads indexed files from disk: changed files are re-indexed, missing ones are reported.
#[tauri::command]
pub async fn doc_reindex(
    hub: State<'_, Arc<Hub>>,
    id: Option<String>,
) -> Result<rag::index::ReindexReport, String> {
    let hub = hub.inner().clone();
    let cfg = hub.rag_settings();
    tokio::task::spawn_blocking(move || {
        hub.store
            .with_conn(|c| rag::index::reindex(c, id.as_deref(), &cfg))
            .map_err(s)
    })
    .await
    .map_err(s)?
}

#[tauri::command]
pub fn rag_settings_get(hub: State<'_, Arc<Hub>>) -> rag::settings::RagSettings {
    hub.rag_settings()
}

#[tauri::command]
pub fn rag_settings_set(
    hub: State<'_, Arc<Hub>>,
    settings: rag::settings::RagSettings,
) -> Result<rag::settings::RagSettings, String> {
    let n = settings.normalized();
    hub.store.set_setting("rag", &json!(n)).map_err(s)?;
    Ok(n)
}

#[tauri::command]
pub fn doc_ingest_text(
    hub: State<'_, Arc<Hub>>,
    title: String,
    text: String,
    scope: String,
) -> Result<rag::index::DocumentRecord, String> {
    hub.store
        .with_conn(|c| {
            rag::index::ingest_text(
                c,
                &title,
                &text,
                &scope,
                &rag::index::IngestOptions {
                    chunk: hub.rag_settings().chunk(),
                },
            )
        })
        .map_err(s)
}

#[tauri::command]
pub fn doc_list(
    hub: State<'_, Arc<Hub>>,
    scopes: Option<Vec<String>>,
) -> Result<Vec<rag::index::DocumentRecord>, String> {
    hub.store
        .with_conn(|c| rag::index::list_documents(c, &scopes.unwrap_or_default()))
        .map_err(s)
}

#[tauri::command]
pub fn doc_delete(hub: State<'_, Arc<Hub>>, id: String) -> Result<(), String> {
    hub.store
        .with_conn(|c| rag::index::delete_document(c, &id))
        .map_err(s)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocSearchArgs {
    pub text: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub document_ids: Option<Vec<String>>,
    pub top_k: Option<usize>,
}

#[tauri::command]
pub async fn doc_search(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    args: DocSearchArgs,
) -> Result<Vec<retrieve::Hit>, String> {
    let emb = embed_query(&hub, &state, &args.text).await;
    let q = retrieve::SearchQuery {
        text: args.text,
        embedding: emb.as_ref().map(|e| e.0.clone()),
        embedding_model: emb.map(|e| e.1),
        scopes: args.scopes,
        document_ids: args.document_ids,
        top_k: args.top_k.unwrap_or(8),
        min_score: hub.rag_settings().min_score,
        ..Default::default()
    };
    hub.store.with_conn(|c| retrieve::search(c, &q)).map_err(s)
}

/// Map-reduce summary of a whole document (works for documents larger than the context window).
#[tauri::command]
pub async fn doc_summarize(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
    document_id: String,
    provider_id: String,
    model: String,
) -> Result<String, String> {
    let (hub, st) = (hub.inner().clone(), state.inner().clone());
    let text = hub
        .store
        .with_conn(|c| rag::index::full_text(c, &document_id))
        .map_err(s)?;
    let doc = hub
        .store
        .with_conn(|c| rag::index::get_document(c, &document_id))
        .map_err(s)?;
    let budget = if provider_id == LOCAL_ID {
        prompt::char_budget_for_context(st.model_state.lock().context_length)
            .saturating_sub(2500)
            .max(3000)
    } else {
        24_000
    };
    let mut parts = rag::map_reduce_plan(&text, budget);
    let truncated = parts.len() > 16;
    parts.truncate(16);
    let ask = |body: String, what: &str| {
        vec![ChatMessage::system("You write accurate, compact summaries. Do not invent facts that are not in the text."), ChatMessage::user(format!("{what}\n\n{body}"))]
    };
    let result = if parts.len() == 1 {
        complete(&hub, &st, &provider_id, &model, ask(parts.remove(0), &format!("Summarise the document \"{}\". Use short paragraphs or bullets covering the key points.", doc.title))).await?
    } else {
        let total = parts.len();
        let mut partials = Vec::new();
        for (i, part) in parts.into_iter().enumerate() {
            let _ = app.emit(
                "doc:progress",
                json!({ "documentId": document_id, "step": i + 1, "total": total + 1 }),
            );
            partials.push(
                complete(
                    &hub,
                    &st,
                    &provider_id,
                    &model,
                    ask(
                        part,
                        &format!(
                            "Summarise part {} of {} of \"{}\".",
                            i + 1,
                            total,
                            doc.title
                        ),
                    ),
                )
                .await?,
            );
        }
        let _ = app.emit(
            "doc:progress",
            json!({ "documentId": document_id, "step": total + 1, "total": total + 1 }),
        );
        let joined = partials
            .iter()
            .enumerate()
            .map(|(i, p)| format!("Part {}:\n{p}", i + 1))
            .collect::<Vec<_>>()
            .join("\n\n");
        complete(
            &hub,
            &st,
            &provider_id,
            &model,
            ask(
                joined,
                &format!(
                    "Combine these part summaries into one coherent summary of \"{}\".",
                    doc.title
                ),
            ),
        )
        .await?
    };
    Ok(if truncated {
        format!("{result}\n\n_Only the first part of this long document was summarised._")
    } else {
        result
    })
}

/// Computes missing embeddings (documents and memories) with the configured embedding model.
/// Returns how many vectors were added; no-op when no embedding model is set.
#[tauri::command]
pub async fn embeddings_sync(
    hub: State<'_, Arc<Hub>>,
    state: State<'_, Arc<AppState>>,
) -> Result<usize, String> {
    let Some(e) = embedding_setting(&hub) else {
        return Ok(0);
    };
    let cfg = resolve(&hub, &state, &e.provider_id).await?;
    let key = format!("{}::{}", e.provider_id, e.model);
    let mut added = 0;
    loop {
        let pending = hub
            .store
            .with_conn(|c| rag::index::chunks_missing_embeddings(c, &key, 24))
            .map_err(s)?;
        if pending.is_empty() {
            break;
        }
        let texts: Vec<String> = pending.iter().map(|p| p.text.clone()).collect();
        let vecs = providers::embed(&hub.http, &cfg, &e.model, &texts)
            .await
            .map_err(s)?;
        if vecs.len() != pending.len() {
            return Err("The embedding model returned an unexpected number of vectors.".into());
        }
        let items: Vec<(i64, Vec<f32>)> = pending.iter().map(|p| p.chunk_id).zip(vecs).collect();
        added += hub
            .store
            .with_conn(|c| rag::index::set_chunk_embeddings(c, &key, &items))
            .map_err(s)?;
    }
    loop {
        let pending = hub
            .store
            .with_conn(|c| memory::memories_missing_embeddings(c, &key, 24))
            .map_err(s)?;
        if pending.is_empty() {
            break;
        }
        let texts: Vec<String> = pending.iter().map(|p| p.1.clone()).collect();
        let vecs = providers::embed(&hub.http, &cfg, &e.model, &texts)
            .await
            .map_err(s)?;
        if vecs.len() != pending.len() {
            return Err("The embedding model returned an unexpected number of vectors.".into());
        }
        let items: Vec<(String, Vec<f32>)> = pending.into_iter().map(|p| p.0).zip(vecs).collect();
        added += hub
            .store
            .with_conn(|c| memory::set_memory_embeddings(c, &key, &items))
            .map_err(s)?;
    }
    Ok(added)
}

// ---------------------------------------------------------------------- MCP

struct UiApprover {
    app: AppHandle,
    hub: Arc<Hub>,
}

impl Approver for UiApprover {
    fn approve<'a>(&'a self, req: &'a ApprovalRequest) -> BoxFuture<'a, ApprovalDecision> {
        Box::pin(async move {
            let id = format!("appr-{}", self.hub.next_id.fetch_add(1, Ordering::Relaxed));
            let (tx, rx) = oneshot::channel();
            self.hub.approvals.lock().insert(id.clone(), tx);
            let _ = self
                .app
                .emit("tool:approval", json!({ "id": id, "request": req }));
            let d = with_timeout(Duration::from_secs(120), async {
                rx.await.unwrap_or(ApprovalDecision::Deny)
            })
            .await;
            self.hub.approvals.lock().remove(&id);
            d
        })
    }
}

/// Asks the user to approve an action of a built-in agent tool (same card as MCP tools).
pub async fn ask_user(app: &AppHandle, hub: &Arc<Hub>, req: ApprovalRequest) -> ApprovalDecision {
    UiApprover {
        app: app.clone(),
        hub: hub.clone(),
    }
    .approve(&req)
    .await
}

#[tauri::command]
pub fn tool_approval_respond(
    hub: State<'_, Arc<Hub>>,
    id: String,
    decision: ApprovalDecision,
) -> bool {
    match hub.approvals.lock().remove(&id) {
        Some(tx) => tx.send(decision).is_ok(),
        None => false,
    }
}

#[tauri::command]
pub fn mcp_get_config(hub: State<'_, Arc<Hub>>) -> String {
    hub.mcp.config().to_json()
}

#[tauri::command]
pub async fn mcp_set_config(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    json_text: String,
) -> Result<(), String> {
    let cfg = McpConfig::from_json(&json_text).map_err(s)?;
    let powers = crate::consent::mcp_new_powers(&hub.mcp.config(), &cfg);
    if !powers.is_empty()
        && !crate::consent::confirm(&app, "Allow these tool servers?", powers.join("\n"))
    {
        return Err("The tool server changes were cancelled.".to_string());
    }
    hub.mcp.set_config(cfg).await.map_err(s)?;
    hub.persist_mcp()
}

#[tauri::command]
pub fn mcp_status(hub: State<'_, Arc<Hub>>) -> Value {
    json!(hub.mcp.status())
}

#[tauri::command]
pub async fn mcp_start(hub: State<'_, Arc<Hub>>, name: String) -> Result<(), String> {
    hub.mcp.start(&name).await.map_err(s)
}

#[tauri::command]
pub async fn mcp_stop(hub: State<'_, Arc<Hub>>, name: String) -> Result<(), String> {
    hub.mcp.stop(&name).await;
    Ok(())
}

#[tauri::command]
pub async fn mcp_restart(hub: State<'_, Arc<Hub>>, name: String) -> Result<(), String> {
    hub.mcp.restart(&name).await.map_err(s)
}

#[tauri::command]
pub fn mcp_tools(hub: State<'_, Arc<Hub>>) -> Value {
    json!(hub.mcp.tools())
}

#[tauri::command]
pub async fn mcp_set_policy(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    server: String,
    tool: String,
    policy: Option<aimitra_core::mcp::ToolPolicy>,
) -> Result<(), String> {
    if policy == Some(aimitra_core::mcp::ToolPolicy::Allow)
        && !crate::consent::confirm(
            &app,
            "Stop asking for this tool?",
            format!("{server}: {tool} will run without asking."),
        )
    {
        return Err("The tool will keep asking.".to_string());
    }
    hub.mcp.set_tool_policy(&server, &tool, policy).map_err(s)?;
    hub.persist_mcp()
}

#[tauri::command]
pub fn mcp_set_tool_enabled(
    hub: State<'_, Arc<Hub>>,
    server: String,
    tool: String,
    enabled: bool,
) -> Result<(), String> {
    hub.mcp
        .set_tool_enabled(&server, &tool, enabled)
        .map_err(s)?;
    hub.persist_mcp()
}

#[tauri::command]
pub fn mcp_log(hub: State<'_, Arc<Hub>>) -> Value {
    json!(hub.mcp.log().entries())
}

/// Runs an MCP tool for an agent. Asks the user first unless the tool is allowed by policy.
/// The result is data: it is wrapped so it cannot pose as an instruction.
#[tauri::command]
pub async fn mcp_call(
    app: AppHandle,
    hub: State<'_, Arc<Hub>>,
    qualified_name: String,
    args: Value,
) -> Result<Value, String> {
    let hub = hub.inner().clone();
    let approver = UiApprover {
        app,
        hub: hub.clone(),
    };
    let r = hub
        .mcp
        .call_tool(&qualified_name, args, &approver)
        .await
        .map_err(s)?;
    let _ = hub.persist_mcp(); // "allow always" may have changed the policy
    Ok(json!({ "text": r.render_for_model(), "isError": r.is_error, "denied": r.denied }))
}

// ------------------------------------------------------------- agent tools

/// Column statistics for CSV / TSV / JSON text the agent already read.
#[tauri::command]
pub fn agent_data_profile(text: String, kind: String) -> Result<String, String> {
    let p = if kind.eq_ignore_ascii_case("json") {
        aimitra_core::analysis::profile_json(&text)
    } else {
        aimitra_core::analysis::profile_csv(&text)
    }
    .map_err(s)?;
    Ok(aimitra_core::analysis::render_profile(&p))
}

/// Proposes a memory. It stays pending until the user approves it in the Memory page.
#[tauri::command]
pub fn agent_memory_propose(
    hub: State<'_, Arc<Hub>>,
    content: String,
    scope: Option<String>,
) -> Result<memory::Memory, String> {
    hub.store
        .with_conn(|c| {
            memory::create(
                c,
                scope.as_deref().unwrap_or("global"),
                "fact",
                &content,
                "suggested",
            )
        })
        .map_err(s)
}

// ------------------------------------------------------------------ skills

#[tauri::command]
pub fn skill_list(hub: State<'_, Arc<Hub>>) -> Value {
    json!({
        "skills": hub.skills.list(),
        "problems": hub.skills.problems(),
        "dir": hub.skills.root().to_string_lossy(),
    })
}

#[tauri::command]
pub fn skill_save(
    hub: State<'_, Arc<Hub>>,
    skill: aimitra_core::skills::Skill,
) -> Result<(), String> {
    hub.skills.save(&skill).map_err(s)
}

#[tauri::command]
pub fn skill_delete(hub: State<'_, Arc<Hub>>, name: String) -> Result<(), String> {
    hub.skills.delete(&name).map_err(s)
}

#[tauri::command]
pub fn skill_set_enabled(
    hub: State<'_, Arc<Hub>>,
    name: String,
    enabled: bool,
) -> Result<(), String> {
    hub.skills.set_enabled(&name, enabled).map_err(s)
}

/// The instructions of a skill an agent asked for. Only enabled, model-invocable skills.
#[tauri::command]
pub fn agent_use_skill(hub: State<'_, Arc<Hub>>, name: String) -> Result<String, String> {
    let k = hub.skills.get(&name).map_err(s)?;
    if !k.enabled || !k.model_invocable {
        return Err("this skill is not available to agents".into());
    }
    Ok(k.body
        .chars()
        .take(aimitra_core::skills::PROMPT_BUDGET_CHARS)
        .collect())
}
