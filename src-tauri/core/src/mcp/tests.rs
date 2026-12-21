//! Integration tests: a real stdio server (python3 script) and an in-process HTTP server.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};

use super::*;

const SERVER_PY: &str = r#"
import sys, json, time, os
calls = 0
TOOLS1 = [
 {"name":"echo","description":"Echo","inputSchema":{"type":"object","properties":{"text":{"type":"string"}}},"annotations":{"readOnlyHint":True}},
 {"name":"fail","description":"Always errors","inputSchema":{"type":"object"}},
]
TOOLS2 = [
 {"name":"slow","description":"Sleeps","inputSchema":{"type":"object"}},
 {"name":"die","description":"Exits","inputSchema":{"type":"object"}},
 {"name":"delete_all","description":"Dangerous","inputSchema":{"type":"object"}},
 {"name":"count","description":"Calls so far","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":True}},
]
def send(o): sys.stdout.write(json.dumps(o)+"\n"); sys.stdout.flush()
for line in sys.stdin:
    m = json.loads(line)
    method, id_ = m.get("method"), m.get("id")
    if id_ is None: continue
    if method == "initialize":
        sys.stderr.write("hello from stderr\n"); sys.stderr.flush()
        send({"jsonrpc":"2.0","id":id_,"result":{"protocolVersion":"2025-03-26","capabilities":{"tools":{}},"serverInfo":{"name":"mock","version":"1"}}})
    elif method == "tools/list":
        if (m.get("params") or {}).get("cursor") == "p2":
            send({"jsonrpc":"2.0","id":id_,"result":{"tools":TOOLS2}})
        else:
            send({"jsonrpc":"2.0","id":id_,"result":{"tools":TOOLS1,"nextCursor":"p2"}})
    elif method == "ping":
        send({"jsonrpc":"2.0","id":id_,"result":{}})
    elif method == "tools/call":
        calls += 1
        name = m["params"]["name"]; args = m["params"].get("arguments", {})
        if name == "echo": send({"jsonrpc":"2.0","id":id_,"result":{"content":[{"type":"text","text":"echo:"+args.get("text","")}]}})
        elif name == "fail": send({"jsonrpc":"2.0","id":id_,"result":{"content":[{"type":"text","text":"boom"}],"isError":True}})
        elif name == "slow": time.sleep(2); send({"jsonrpc":"2.0","id":id_,"result":{"content":[{"type":"text","text":"late"}]}})
        elif name == "die": os._exit(3)
        elif name == "count": send({"jsonrpc":"2.0","id":id_,"result":{"content":[{"type":"text","text":str(calls-1)}]}})
        else: send({"jsonrpc":"2.0","id":id_,"result":{"content":[{"type":"text","text":"done "+name}]}})
    else:
        send({"jsonrpc":"2.0","id":id_,"error":{"code":-32601,"message":"nope"}})
"#;

fn python() -> Option<&'static str> {
    ["python3", "python"].into_iter().find(|p| {
        std::process::Command::new(p)
            .arg("--version")
            .output()
            .is_ok()
    })
}

struct Fixture {
    mgr: McpManager,
    _dir: tempfile::TempDir,
}

async fn stdio_fixture(timeout_secs: u64) -> Option<Fixture> {
    let Some(py) = python() else {
        eprintln!("python not found; skipping stdio MCP test");
        return None;
    };
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("server.py");
    std::fs::write(&script, SERVER_PY).unwrap();
    let cfg = McpConfig::from_json(
        &json!({"mcpServers": {"mock": {
            "command": py, "args": [script.to_string_lossy()],
            "aimitra": {"timeoutSecs": timeout_secs}
        }}})
        .to_string(),
    )
    .unwrap();
    let mgr = McpManager::new(cfg, Arc::new(ToolLog::new()));
    mgr.start("mock").await.unwrap();
    Some(Fixture { mgr, _dir: dir })
}

const ALLOW: FixedApprover = FixedApprover(ApprovalDecision::AllowOnce);
const DENY: FixedApprover = FixedApprover(ApprovalDecision::Deny);

#[tokio::test]
async fn stdio_discovers_paginated_tools_and_calls() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    let tools = f.mgr.tools();
    assert_eq!(tools.len(), 6, "both pages must be listed");
    let echo = tools.iter().find(|t| t.name == "echo").unwrap();
    assert_eq!(echo.qualified_name, "mock_echo");
    assert_eq!(
        echo.policy,
        ToolPolicy::Allow,
        "read-only low-risk tool runs without a prompt"
    );
    let r = f
        .mgr
        .call_tool("mock_echo", json!({"text":"hi"}), &DENY)
        .await
        .unwrap();
    assert_eq!(r.text, "echo:hi");
    assert!(r
        .render_for_model()
        .contains("<tool_result server=\"mock\" tool=\"echo\">"));
    let st = f.mgr.status();
    assert_eq!(st[0].state, ServerState::Connected);
    assert_eq!(st[0].tool_count, 6);
    assert!(st[0]
        .stderr_tail
        .iter()
        .any(|l| l.contains("hello from stderr")));
    f.mgr.stop_all().await;
    assert_eq!(f.mgr.status()[0].state, ServerState::Stopped);
}

#[tokio::test]
async fn denied_call_never_reaches_the_server() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    let r = f
        .mgr
        .call_tool("mock_fail", json!({}), &DENY)
        .await
        .unwrap();
    assert!(r.denied && r.is_error);
    f.mgr
        .set_tool_policy("mock", "fail", Some(ToolPolicy::Deny))
        .unwrap();
    assert!(
        f.mgr
            .call_tool("mock_fail", json!({}), &ALLOW)
            .await
            .unwrap()
            .denied,
        "policy deny beats approver"
    );
    let c = f
        .mgr
        .call_tool("mock_count", json!({}), &DENY)
        .await
        .unwrap();
    assert_eq!(
        c.text, "0",
        "the server saw no tools/call for the denied tools (only this one)"
    );
    let log = f.mgr.log().entries();
    assert!(log
        .iter()
        .any(|e| e.tool == "fail" && e.decision == LogDecision::Denied));
}

struct Counting(AtomicUsize, ApprovalDecision);
impl Approver for Counting {
    fn approve<'a>(&'a self, _r: &'a ApprovalRequest) -> BoxFuture<'a, ApprovalDecision> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let d = self.1;
        Box::pin(async move { d })
    }
}

#[tokio::test]
async fn allow_once_asks_each_time_allow_always_persists() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    let once = Counting(AtomicUsize::new(0), ApprovalDecision::AllowOnce);
    for _ in 0..2 {
        let r = f
            .mgr
            .call_tool("mock_fail", json!({}), &once)
            .await
            .unwrap();
        assert!(r.is_error && !r.denied && r.text == "boom");
    }
    assert_eq!(once.0.load(Ordering::SeqCst), 2);
    let always = Counting(AtomicUsize::new(0), ApprovalDecision::AllowAlways);
    f.mgr
        .call_tool("mock_fail", json!({}), &always)
        .await
        .unwrap();
    f.mgr
        .call_tool("mock_fail", json!({}), &always)
        .await
        .unwrap();
    assert_eq!(always.0.load(Ordering::SeqCst), 1);
    let saved = f.mgr.config().mcp_servers["mock"].aimitra.tool_policies["fail"];
    assert_eq!(saved, ToolPolicy::Allow);
    assert!(
        f.mgr.config().to_json().contains("allow"),
        "persisted in the config JSON"
    );
}

#[tokio::test]
async fn high_risk_tool_asks_by_default_and_timeout_refuses() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    let t = f
        .mgr
        .tools()
        .into_iter()
        .find(|t| t.name == "delete_all")
        .unwrap();
    assert_eq!((t.risk, t.policy), (Risk::High, ToolPolicy::Ask));
    let r = f
        .mgr
        .call_tool(
            "mock_delete_all",
            json!({}),
            &FixedApprover(ApprovalDecision::Timeout),
        )
        .await
        .unwrap();
    assert!(r.denied);
    assert!(f
        .mgr
        .log()
        .entries()
        .iter()
        .any(|e| e.tool == "delete_all" && e.decision == LogDecision::Timeout));
    let r = f
        .mgr
        .call_tool("mock_delete_all", json!({}), &ALLOW)
        .await
        .unwrap();
    assert_eq!(r.text, "done delete_all");
}

#[tokio::test]
async fn suppressed_tools_cannot_run() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    f.mgr.set_tool_enabled("mock", "echo", false).unwrap();
    assert!(
        !f.mgr
            .tools()
            .iter()
            .find(|t| t.name == "echo")
            .unwrap()
            .enabled
    );
    let r = f
        .mgr
        .call_tool("mock_echo", json!({}), &ALLOW)
        .await
        .unwrap();
    assert!(r.denied);
    assert!(f
        .mgr
        .call_tool("mock_nope", json!({}), &ALLOW)
        .await
        .is_err());
}

#[tokio::test]
async fn request_timeout_is_reported() {
    let Some(f) = stdio_fixture(1).await else {
        return;
    };
    f.mgr
        .set_tool_policy("mock", "slow", Some(ToolPolicy::Allow))
        .unwrap();
    let t = std::time::Instant::now();
    let r = f
        .mgr
        .call_tool("mock_slow", json!({}), &DENY)
        .await
        .unwrap();
    assert!(r.is_error && r.text.contains("timed out"), "{}", r.text);
    assert!(t.elapsed().as_secs() < 4);
    // the late reply to the abandoned request is ignored and the server stays usable
    tokio::time::sleep(std::time::Duration::from_millis(2300)).await;
    assert_eq!(
        f.mgr
            .call_tool("mock_count", json!({}), &DENY)
            .await
            .unwrap()
            .text,
        "1"
    );
}

#[tokio::test]
async fn disconnect_is_detected_and_restart_recovers() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    f.mgr
        .set_tool_policy("mock", "die", Some(ToolPolicy::Allow))
        .unwrap();
    let r = f.mgr.call_tool("mock_die", json!({}), &DENY).await.unwrap();
    assert!(r.is_error && r.text.contains("disconnected"), "{}", r.text);
    assert!(matches!(f.mgr.status()[0].state, ServerState::Error(_)));
    assert!(
        f.mgr.tools().is_empty(),
        "tools of a dead server are no longer offered"
    );
    assert!(f
        .mgr
        .call_tool("mock_echo", json!({}), &DENY)
        .await
        .is_err());
    f.mgr.restart("mock").await.unwrap();
    assert_eq!(
        f.mgr
            .call_tool("mock_echo", json!({"text":"x"}), &DENY)
            .await
            .unwrap()
            .text,
        "echo:x"
    );
}

#[tokio::test]
async fn bad_command_reports_a_clear_error() {
    let cfg = McpConfig::from_json(
        r#"{"mcpServers":{"x":{"command":"definitely-not-a-real-program-xyz"}}}"#,
    )
    .unwrap();
    let m = McpManager::new(cfg, Arc::new(ToolLog::new()));
    let e = m.start("x").await.unwrap_err().to_string();
    assert!(e.contains("could not start"), "{e}");
    assert!(matches!(m.status()[0].state, ServerState::Error(_)));
}

// ------------------------------------------------------------------ HTTP

mod http_mock {
    use axum::extract::State;
    use axum::http::{header, HeaderMap, StatusCode};
    use axum::response::{IntoResponse, Response};
    use axum::{routing::post, Json, Router};
    use serde_json::{json, Value};
    use std::sync::Arc;

    pub struct S {
        pub sse: bool,
        pub seen_session: parking_lot::Mutex<Vec<Option<String>>>,
        pub seen_auth: parking_lot::Mutex<Vec<Option<String>>>,
    }

    async fn handle(State(s): State<Arc<S>>, headers: HeaderMap, Json(m): Json<Value>) -> Response {
        s.seen_session.lock().push(
            headers
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
                .map(String::from),
        );
        s.seen_auth.lock().push(
            headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .map(String::from),
        );
        let Some(id) = m.get("id").cloned() else {
            return StatusCode::ACCEPTED.into_response();
        };
        let result = match m["method"].as_str().unwrap_or("") {
            "initialize" => {
                json!({"protocolVersion":"2025-03-26","capabilities":{},"serverInfo":{"name":"h","version":"1"}})
            }
            "tools/list" => {
                json!({"tools":[{"name":"hello","description":"d","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]})
            }
            "tools/call" => {
                json!({"content":[{"type":"text","text":format!("http:{}", m["params"]["arguments"]["who"].as_str().unwrap_or("?"))}]})
            }
            _ => json!({}),
        };
        let body = json!({"jsonrpc":"2.0","id":id,"result":result});
        let mut resp = if s.sse {
            let text = format!(
                "event: message\ndata: {}\n\n",
                json!({"jsonrpc":"2.0","method":"notifications/message","params":{}})
            ) + &format!("event: message\ndata: {body}\n\n");
            ([(header::CONTENT_TYPE, "text/event-stream")], text).into_response()
        } else {
            Json(body).into_response()
        };
        if m["method"] == "initialize" {
            resp.headers_mut()
                .insert("mcp-session-id", "sess-1".parse().unwrap());
        }
        resp
    }

    pub async fn serve(sse: bool) -> (String, Arc<S>) {
        let s = Arc::new(S {
            sse,
            seen_session: Default::default(),
            seen_auth: Default::default(),
        });
        let app = Router::new()
            .route("/mcp", post(handle))
            .with_state(s.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        (url, s)
    }
}

async fn http_roundtrip(sse: bool) {
    let (url, state) = http_mock::serve(sse).await;
    let cfg = McpConfig::from_json(
        &json!({"mcpServers": {"web": {"url": url, "headers": {"Authorization": "Bearer sekret"}}}}).to_string(),
    )
    .unwrap();
    let m = McpManager::new(cfg, Arc::new(ToolLog::new()));
    m.start("web").await.unwrap();
    assert_eq!(m.tools()[0].qualified_name, "web_hello");
    let r = m
        .call_tool("web_hello", json!({"who":"bob"}), &DENY)
        .await
        .unwrap();
    assert_eq!(r.text, "http:bob");
    let sessions = state.seen_session.lock().clone();
    assert_eq!(sessions[0], None);
    assert!(
        sessions
            .iter()
            .skip(1)
            .all(|s| s.as_deref() == Some("sess-1")),
        "session id is echoed back: {sessions:?}"
    );
    assert!(state
        .seen_auth
        .lock()
        .iter()
        .all(|a| a.as_deref() == Some("Bearer sekret")));
    assert!(!format!("{:?}", m.status()).contains("sekret"));
    m.stop_all().await;
}

#[tokio::test]
async fn http_json_responses() {
    http_roundtrip(false).await;
}

#[tokio::test]
async fn http_sse_responses_with_interleaved_notification() {
    http_roundtrip(true).await;
}

#[tokio::test]
async fn http_unreachable_server_is_an_error_not_a_hang() {
    let cfg =
        McpConfig::from_json(r#"{"mcpServers":{"w":{"url":"http://127.0.0.1:1/mcp"}}}"#).unwrap();
    let m = McpManager::new(cfg, Arc::new(ToolLog::new()));
    assert!(m.start("w").await.is_err());
}

#[tokio::test]
async fn config_changes_stop_removed_servers() {
    let Some(f) = stdio_fixture(10).await else {
        return;
    };
    f.mgr
        .set_config(McpConfig {
            mcp_servers: BTreeMap::new(),
        })
        .await
        .unwrap();
    assert!(f.mgr.status().is_empty() && f.mgr.tools().is_empty());
    let bad = McpConfig::from_json(r#"{"mcpServers":{"ok":{"command":"x"}}}"#).unwrap();
    let mut bad = bad;
    bad.mcp_servers.get_mut("ok").unwrap().command = Some("rm -rf /; x".into());
    assert!(f.mgr.set_config(bad).await.is_err());
    let _: Value = json!(null);
}
