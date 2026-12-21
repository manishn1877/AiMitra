//! End-to-end: the same composition `chat_send` performs, against a mock OpenAI-compatible server
//! that records what the model would receive.

use std::collections::BTreeMap;
use std::sync::Arc;

use aimitra_core::mcp::{McpConfig, McpManager, ToolLog};
use aimitra_core::prompt::{self, PromptInputs};
use aimitra_core::providers::{self, ChatRequest, GenParams, ProviderConfig, ProviderKind};
use aimitra_core::rag::{self, memory, retrieve};
use aimitra_core::store::{PersonaInput, Store};
use axum::{extract::State, response::IntoResponse, routing::post, Json, Router};
use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

type Seen = Arc<Mutex<Vec<Value>>>;

async fn chat(State(seen): State<Seen>, Json(body): Json<Value>) -> impl IntoResponse {
    seen.lock().push(body);
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Ownership \"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"is moved [1].\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":4}}\n\ndata: [DONE]\n\n";
    ([("content-type", "text/event-stream")], sse)
}

async fn mock() -> (ProviderConfig, Seen) {
    let seen: Seen = Default::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .with_state(seen.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (
        ProviderConfig::new("mock", "Mock", ProviderKind::OpenAiCompat, &url),
        seen,
    )
}

#[tokio::test]
async fn documents_memory_persona_branching_flow_through_to_the_model() {
    let (cfg, seen) = mock().await;
    let store = Store::open_memory().unwrap();
    let http = providers::client();

    // knowledge + memory + persona
    let doc = store
        .with_conn(|c| {
            rag::index::ingest_text(
                c,
                "Rust Book",
                "Ownership means each value has one owner. Moving a value transfers ownership.",
                "global",
                &Default::default(),
            )
        })
        .unwrap();
    store
        .with_conn(|c| {
            memory::create(
                c,
                "global",
                "preference",
                "The user prefers short answers",
                "user",
            )
        })
        .unwrap();
    store
        .with_conn(|c| {
            memory::create(
                c,
                "global",
                "fact",
                "Pending suggestion must stay hidden",
                "suggested",
            )
        })
        .unwrap();
    let persona = store
        .save_persona(&PersonaInput {
            name: "Tutor".into(),
            system_prompt: "You are a Rust tutor. Today is {{date}}.".into(),
            params: json!({"temperature": 0.1}),
            ..Default::default()
        })
        .unwrap();

    // turn 1
    let conv = store
        .create_conversation("", None, None, Some(&persona.id))
        .unwrap();
    let user = store
        .add_message(
            &conv.id,
            None,
            "user",
            "what does ownership mean",
            None,
            json!({}),
        )
        .unwrap();
    let path = store.path_to(&user.id).unwrap();

    let mut citations = BTreeMap::new();
    let hits = store
        .with_conn(|c| {
            retrieve::search(
                c,
                &retrieve::SearchQuery {
                    text: user.content.clone(),
                    document_ids: Some(vec![doc.id.clone()]),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    let (ctx, sources) = retrieve::build_context(&hits, &mut citations);
    store.set_citations(&conv.id, &citations).unwrap();
    let mems = store
        .with_conn(|c| {
            memory::relevant(
                c,
                &memory::MemoryQuery {
                    text: user.content.clone(),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    let mem_block = store
        .with_conn(|c| memory::inject_block(c, &mems, 2000))
        .unwrap();

    let messages = prompt::build_messages(&PromptInputs {
        persona_prompt: Some(&persona.system_prompt),
        custom_instructions: Some("Reply in English."),
        memory_block: &mem_block,
        doc_context: Some(&ctx),
        summary: None,
        history: &path,
        char_budget: 50_000,
        now: "2026-12-19 12:00",
    });
    let params = GenParams::default().merged_over(&GenParams {
        temperature: Some(0.1),
        ..Default::default()
    });
    let mut streamed = String::new();
    let out = providers::stream_chat(
        &http,
        &cfg,
        &ChatRequest {
            model: "m".into(),
            messages,
            params,
        },
        &CancellationToken::new(),
        &mut |t: &str| streamed.push_str(t),
    )
    .await
    .unwrap();
    assert_eq!(streamed, "Ownership is moved [1].");
    assert_eq!(out.completion_tokens, Some(4));
    assert_eq!(retrieve::parse_citations(&out.text), vec![1]);
    let assistant = store
        .add_message(
            &conv.id,
            Some(&user.id),
            "assistant",
            &out.text,
            Some("mock::m"),
            json!({"sources": sources}),
        )
        .unwrap();

    // what the model saw
    let body = seen.lock()[0].clone();
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("You are a Rust tutor. Today is 2026-12-19."));
    assert!(system.contains("Reply in English.") && system.contains("prefers short answers"));
    assert!(
        !system.contains("Pending suggestion"),
        "unapproved memories never reach the model"
    );
    assert!(
        system.contains("<source id=\"1\" title=\"Rust Book\">")
            && system.contains("moving a value")
            || system.contains("Moving a value")
    );
    assert_eq!(body["messages"][1]["role"], "user");
    assert!((body["temperature"].as_f64().unwrap() - 0.1).abs() < 1e-6);

    // regenerate = sibling reply; edit = sibling question; both reachable
    let regen = store
        .add_message(
            &conv.id,
            Some(&user.id),
            "assistant",
            "Second take",
            None,
            json!({}),
        )
        .unwrap();
    let p = store.current_path(&conv.id).unwrap();
    assert_eq!((p[1].sibling_index, p[1].sibling_ids.len()), (1, 2));
    store.switch_branch(&assistant.id).unwrap();
    assert_eq!(
        store.current_path(&conv.id).unwrap()[1].message.id,
        assistant.id
    );
    let edited = store
        .add_message(
            &conv.id,
            None,
            "user",
            "explain borrowing instead",
            None,
            json!({}),
        )
        .unwrap();
    assert_eq!(
        store.current_path(&conv.id).unwrap()[0].sibling_ids.len(),
        2
    );
    store.switch_branch(&user.id).unwrap();
    assert_eq!(
        store
            .current_path(&conv.id)
            .unwrap()
            .last()
            .unwrap()
            .message
            .id,
        regen.id
    );
    let _ = edited;

    // the second turn keeps the same citation number for the same document
    let mut map = store.get_citations(&conv.id).unwrap();
    let (_, src2) = retrieve::build_context(&hits, &mut map);
    assert_eq!(src2[0].id, 1);
}

#[tokio::test]
async fn compaction_watermark_replaces_old_turns_in_the_prompt() {
    let store = Store::open_memory().unwrap();
    let c = store.create_conversation("", None, None, None).unwrap();
    let mut parent: Option<String> = None;
    let mut ids = vec![];
    for i in 0..8 {
        let role = if i % 2 == 0 { "user" } else { "assistant" };
        let m = store
            .add_message(
                &c.id,
                parent.as_deref(),
                role,
                &format!("turn {i}"),
                None,
                json!({}),
            )
            .unwrap();
        parent = Some(m.id.clone());
        ids.push(m.id);
    }
    store
        .set_summary(&c.id, "Turns 0-3 were about lifetimes.", &ids[3])
        .unwrap();
    let conv = store.get_conversation(&c.id).unwrap();
    let path = store.path_to(&ids[7]).unwrap();
    let live = prompt::after_watermark(&path, conv.summary_upto.as_deref()).to_vec();
    let msgs = prompt::build_messages(&PromptInputs {
        persona_prompt: None,
        custom_instructions: None,
        memory_block: "",
        doc_context: None,
        summary: conv.summary.as_deref(),
        history: &live,
        char_budget: 50_000,
        now: "",
    });
    assert!(
        msgs[0].content.contains("<conversation_summary>") && msgs[0].content.contains("lifetimes")
    );
    let texts: Vec<&str> = msgs[1..].iter().map(|m| m.content.as_str()).collect();
    assert_eq!(
        texts.first().copied(),
        Some("turn 4"),
        "folded turns are not sent"
    );
    assert_eq!(
        store.current_path(&c.id).unwrap().len(),
        8,
        "but the UI still has all of them"
    );
}

#[tokio::test]
async fn mcp_manager_drops_into_the_same_store_log() {
    use aimitra_core::mcp::{LogSink, ToolLogEntry};
    let store = Arc::new(Store::open_memory().unwrap());
    let log = Arc::new(ToolLog::new());
    log.set_sink(store.clone() as Arc<dyn LogSink>);
    let m = McpManager::new(McpConfig::default(), log.clone());
    assert!(m.status().is_empty());
    log.record(
        "s",
        "t",
        &json!({"apiKey":"sk-123","q":1}),
        aimitra_core::mcp::LogDecision::AllowOnce,
        true,
        2,
        "ok",
    );
    let rows = store.tool_log_recent(5).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(
        !rows[0]["argsPreview"].as_str().unwrap().contains("sk-123"),
        "secrets are redacted before they reach disk"
    );
    let _: Option<ToolLogEntry> = None;
}
