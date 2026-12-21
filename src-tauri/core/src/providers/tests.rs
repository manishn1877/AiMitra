//! Integration tests against an in-process axum mock server.

use std::convert::Infallible;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::Json;
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::*;

async fn serve(app: Router) -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

fn cfg(kind: ProviderKind, base: &str, key: Option<&str>) -> ProviderConfig {
    let mut c = ProviderConfig::new("p1", "P", kind, base);
    c.api_key = key.map(Into::into);
    c
}

/// Streams `payload` in `size`-byte chunks (splitting lines and UTF-8 characters).
fn chunked(payload: &str, size: usize, ctype: &'static str) -> Response {
    let chunks: Vec<Vec<u8>> = payload
        .as_bytes()
        .chunks(size)
        .map(|c| c.to_vec())
        .collect();
    let stream = futures::stream::unfold(chunks.into_iter(), |mut it| async move {
        let n = it.next()?;
        tokio::time::sleep(Duration::from_millis(1)).await;
        Some((Ok::<Bytes, Infallible>(Bytes::from(n)), it))
    });
    Response::builder()
        .header("content-type", ctype)
        .body(Body::from_stream(stream))
        .unwrap()
}

fn req(model: &str) -> ChatRequest {
    ChatRequest {
        model: model.into(),
        messages: vec![ChatMessage::user("hi")],
        params: GenParams::default(),
    }
}

const TEXT: &str = "h\u{e9}llo w\u{f6}rld \u{2713}";

async fn run(cfg: &ProviderConfig, model: &str) -> ChatOutcome {
    let c = client();
    let cancel = CancellationToken::new();
    let mut seen = String::new();
    let out = stream_chat(&c, cfg, &req(model), &cancel, &mut |t: &str| {
        seen.push_str(t)
    })
    .await
    .unwrap();
    assert_eq!(seen, out.text);
    out
}

// ------------------------------------------------------------ model listing

#[tokio::test]
async fn lists_openai_compat_models_with_bearer() {
    let app = Router::new().route(
        "/v1/models",
        get(|h: HeaderMap| async move {
            if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer k1") {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error":{"message":"no"}})),
                );
            }
            (
                StatusCode::OK,
                Json(json!({"data":[{"id":"b"},{"id":"a","context_length":4096}]})),
            )
        }),
    );
    let base = serve(app).await;
    let m = list_models(
        &client(),
        &cfg(
            ProviderKind::OpenAiCompat,
            &format!("{base}/v1"),
            Some("k1"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        m.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(m[0].context_length, Some(4096));
    assert_eq!(m[0].provider_id, "p1");
}

#[tokio::test]
async fn lists_ollama_models_with_show_details() {
    let app = Router::new()
        .route("/api/tags", get(|| async { Json(json!({"models":[{"name":"llama3:latest","model":"llama3:latest","size":42}]})) }))
        .route(
            "/api/show",
            post(|| async { Json(json!({"model_info":{"llama.context_length":8192},"capabilities":["completion","vision"]})) }),
        );
    let base = serve(app).await;
    let m = list_models(&client(), &cfg(ProviderKind::Ollama, &base, None))
        .await
        .unwrap();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].context_length, Some(8192));
    assert_eq!(m[0].supports_vision, Some(true));
    assert_eq!(m[0].size_bytes, Some(42));
}

#[tokio::test]
async fn lists_anthropic_models_with_headers() {
    let app = Router::new().route(
        "/v1/models",
        get(|h: HeaderMap| async move {
            if h.get("x-api-key").is_none() || h.get("anthropic-version").is_none() {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error":{"message":"missing"}})),
                );
            }
            (
                StatusCode::OK,
                Json(json!({"data":[{"id":"claude-x","display_name":"Claude X"}]})),
            )
        }),
    );
    let base = serve(app).await;
    let m = list_models(&client(), &cfg(ProviderKind::Anthropic, &base, Some("ak")))
        .await
        .unwrap();
    assert_eq!(
        (m[0].id.as_str(), m[0].name.as_str()),
        ("claude-x", "Claude X")
    );
}

#[tokio::test]
async fn lists_gemini_models_key_in_header_not_url() {
    let app = Router::new().route(
        "/v1beta/models",
        get(|h: HeaderMap, uri: Uri| async move {
            if uri.to_string().contains("gk-secret") || h.get("x-goog-api-key").and_then(|v| v.to_str().ok()) != Some("gk-secret") {
                return (StatusCode::FORBIDDEN, Json(json!({"error":{"message":"bad"}})));
            }
            (
                StatusCode::OK,
                Json(json!({"models":[
                    {"name":"models/gem","displayName":"Gem","inputTokenLimit":2048,"supportedGenerationMethods":["generateContent"]},
                    {"name":"models/emb","supportedGenerationMethods":["embedContent"]}]})),
            )
        }),
    );
    let base = serve(app).await;
    let m = list_models(
        &client(),
        &cfg(ProviderKind::Gemini, &base, Some("gk-secret")),
    )
    .await
    .unwrap();
    assert_eq!(m.len(), 1);
    assert_eq!(m[0].id, "gem");
}

// ------------------------------------------------------------ connection tests

#[tokio::test]
async fn test_connection_ok_401_and_unreachable() {
    let app = Router::new().route(
        "/v1/models",
        get(|h: HeaderMap| async move {
            if h.get("authorization").is_some() {
                (StatusCode::OK, Json(json!({"data":[{"id":"m"}]}))).into_response()
            } else {
                (
                    StatusCode::UNAUTHORIZED,
                    Json(json!({"error":{"message":"nope"}})),
                )
                    .into_response()
            }
        }),
    );
    let base = serve(app).await;
    let c = client();
    let ok = test_connection(
        &c,
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), Some("k")),
    )
    .await;
    assert!(ok.ok && ok.model_count == 1, "{ok:?}");
    let bad = test_connection(
        &c,
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), None),
    )
    .await;
    assert!(!bad.ok);
    assert!(
        bad.message.contains("Authentication failed"),
        "{}",
        bad.message
    );
    let nf = test_connection(
        &c,
        &cfg(
            ProviderKind::OpenAiCompat,
            &format!("{base}/nope"),
            Some("k"),
        ),
    )
    .await;
    assert!(nf.message.contains("not found"), "{}", nf.message);
    let down = test_connection(&c, &cfg(ProviderKind::Ollama, "http://127.0.0.1:1", None)).await;
    assert!(!down.ok);
    assert!(down.message.contains("connect"), "{}", down.message);
}

// ------------------------------------------------------------ streaming

#[tokio::test]
async fn streams_openai_sse_with_split_chunks() {
    let payload = format!(
        ": keep-alive\n\ndata: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"choices":[{"delta":{"content":"h\u{e9}llo "}}]}),
        json!({"choices":[{"delta":{"content":"w\u{f6}rld \u{2713}"}}]}),
        json!({"choices":[],"usage":{"prompt_tokens":4,"completion_tokens":6}}),
    );
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || async move { chunked(&payload, 3, "text/event-stream") }),
    );
    let base = serve(app).await;
    let out = run(
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), None),
        "m",
    )
    .await;
    assert_eq!(out.text, TEXT);
    assert_eq!(
        (out.prompt_tokens, out.completion_tokens),
        (Some(4), Some(6))
    );
    assert!(!out.stopped);
}

#[tokio::test]
async fn streams_ollama_ndjson() {
    let payload = format!(
        "{}\n{}\n{}\n",
        json!({"message":{"content":"h\u{e9}llo "},"done":false}),
        json!({"message":{"content":"w\u{f6}rld \u{2713}"},"done":false}),
        json!({"message":{"content":""},"done":true,"prompt_eval_count":2,"eval_count":8,"eval_duration":1000000000u64}),
    );
    let app = Router::new().route(
        "/api/chat",
        post(move || async move { chunked(&payload, 5, "application/x-ndjson") }),
    );
    let base = serve(app).await;
    let out = run(&cfg(ProviderKind::Ollama, &base, None), "llama3").await;
    assert_eq!(out.text, TEXT);
    assert_eq!(out.completion_tokens, Some(8));
    assert_eq!(out.tokens_per_second, Some(8.0));
}

#[tokio::test]
async fn streams_anthropic_sse() {
    let ev = |v: Value| format!("event: {}\ndata: {}\n\n", v["type"].as_str().unwrap(), v);
    let payload = [
        ev(json!({"type":"message_start","message":{"usage":{"input_tokens":9,"output_tokens":1}}})),
        ev(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"h\u{e9}llo "}})),
        ev(json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"w\u{f6}rld \u{2713}"}})),
        ev(json!({"type":"message_delta","usage":{"output_tokens":11}})),
        ev(json!({"type":"message_stop"})),
    ]
    .concat();
    let app = Router::new().route(
        "/v1/messages",
        post(move |h: HeaderMap, Json(b): Json<Value>| async move {
            assert_eq!(h.get("x-api-key").unwrap(), "ak");
            assert_eq!(b["max_tokens"], 4096);
            chunked(&payload, 4, "text/event-stream")
        }),
    );
    let base = serve(app).await;
    let out = run(&cfg(ProviderKind::Anthropic, &base, Some("ak")), "claude").await;
    assert_eq!(out.text, TEXT);
    assert_eq!(
        (out.prompt_tokens, out.completion_tokens),
        (Some(9), Some(11))
    );
}

#[tokio::test]
async fn streams_gemini_sse_without_key_in_url() {
    let payload = format!(
        "data: {}\r\n\r\ndata: {}\r\n\r\n",
        json!({"candidates":[{"content":{"parts":[{"text":"h\u{e9}llo "}]}}]}),
        json!({"candidates":[{"content":{"parts":[{"text":"w\u{f6}rld \u{2713}"}]}}],"usageMetadata":{"promptTokenCount":1,"candidatesTokenCount":2}}),
    );
    let app = Router::new().route(
        "/v1beta/models/{*rest}",
        post(move |h: HeaderMap, uri: Uri| async move {
            assert!(!uri.to_string().contains("gk-secret"));
            assert_eq!(h.get("x-goog-api-key").unwrap(), "gk-secret");
            assert!(uri.path().ends_with("gem:streamGenerateContent"), "{uri}");
            chunked(&payload, 7, "text/event-stream")
        }),
    );
    let base = serve(app).await;
    let out = run(
        &cfg(ProviderKind::Gemini, &base, Some("gk-secret")),
        "models/gem",
    )
    .await;
    assert_eq!(out.text, TEXT);
    assert_eq!(out.completion_tokens, Some(2));
}

#[tokio::test]
async fn cancellation_returns_partial_text_and_stopped() {
    let app = Router::new().route(
        "/v1/chat/completions",
        post(|| async {
            let stream = futures::stream::unfold(0u32, |n| async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                let line = format!(
                    "data: {}\n\n",
                    json!({"choices":[{"delta":{"content":"tok "}}]})
                );
                Some((Ok::<Bytes, Infallible>(Bytes::from(line)), n + 1))
            });
            Response::builder()
                .header("content-type", "text/event-stream")
                .body(Body::from_stream(stream))
                .unwrap()
        }),
    );
    let base = serve(app).await;
    let c = client();
    let config = cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), None);
    let cancel = CancellationToken::new();
    let trigger = cancel.clone();
    let mut sink = move |_: &str| trigger.cancel();
    let out = tokio::time::timeout(
        Duration::from_secs(5),
        stream_chat(&c, &config, &req("m"), &cancel, &mut sink),
    )
    .await
    .expect("cancel must stop the stream promptly")
    .unwrap();
    assert!(out.stopped);
    assert!(out.text.starts_with("tok"));
}

#[tokio::test]
async fn in_stream_error_is_reported() {
    let payload = format!(
        "data: {}\n\n",
        json!({"error":{"message":"context too long"}})
    );
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || async move { chunked(&payload, 64, "text/event-stream") }),
    );
    let base = serve(app).await;
    let err = stream_chat(
        &client(),
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), None),
        &req("m"),
        &CancellationToken::new(),
        &mut |_: &str| {},
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("context too long"));
}

#[tokio::test]
async fn error_body_with_api_key_is_redacted() {
    let key = "sk-SECRETKEY1234567890abcdef";
    let body = json!({"error":{"message": format!("Incorrect API key provided: {key}. Also sk-OTHERKEY0987654321zyxwvu")}});
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || async move { (StatusCode::UNAUTHORIZED, Json(body)) }),
    );
    let base = serve(app).await;
    let err = complete_once(
        &client(),
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), Some(key)),
        &req("m"),
    )
    .await
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("401"), "{msg}");
    assert!(
        !msg.contains("SECRETKEY") && !msg.contains("OTHERKEY"),
        "{msg}"
    );
}

#[tokio::test]
async fn invalid_requests_are_rejected_locally() {
    let c = cfg(ProviderKind::Ollama, "http://127.0.0.1:1", None);
    let empty = ChatRequest {
        model: "m".into(),
        messages: vec![],
        params: GenParams::default(),
    };
    assert!(stream_chat(
        &client(),
        &c,
        &empty,
        &CancellationToken::new(),
        &mut |_: &str| {}
    )
    .await
    .is_err());
    assert!(stream_chat(
        &client(),
        &c,
        &req(" "),
        &CancellationToken::new(),
        &mut |_: &str| {}
    )
    .await
    .is_err());
}

// ------------------------------------------------------------ embeddings

#[tokio::test]
async fn embeds_ollama_openai_gemini_and_rejects_anthropic() {
    let app = Router::new()
        .route("/api/embed", post(|Json(b): Json<Value>| async move {
            assert_eq!(b["input"].as_array().unwrap().len(), 2);
            Json(json!({"embeddings":[[1.0,0.0],[0.0,1.0]]}))
        }))
        .route("/v1/embeddings", post(|| async {
            Json(json!({"data":[{"index":1,"embedding":[0.0,1.0]},{"index":0,"embedding":[1.0,0.0]}]}))
        }))
        .route("/v1beta/models/{*rest}", post(|| async {
            Json(json!({"embeddings":[{"values":[0.5]},{"values":[0.25]}]}))
        }));
    let base = serve(app).await;
    let c = client();
    let inputs = vec!["a".to_string(), "b".to_string()];
    let o = embed(
        &c,
        &cfg(ProviderKind::Ollama, &base, None),
        "nomic",
        &inputs,
    )
    .await
    .unwrap();
    assert_eq!(o, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    let oa = embed(
        &c,
        &cfg(ProviderKind::OpenAiCompat, &format!("{base}/v1"), Some("k")),
        "te",
        &inputs,
    )
    .await
    .unwrap();
    assert_eq!(oa, vec![vec![1.0, 0.0], vec![0.0, 1.0]]);
    let g = embed(
        &c,
        &cfg(ProviderKind::Gemini, &base, Some("k")),
        "models/text-embedding",
        &inputs,
    )
    .await
    .unwrap();
    assert_eq!(g, vec![vec![0.5], vec![0.25]]);
    let a = embed(
        &c,
        &cfg(ProviderKind::Anthropic, &base, Some("k")),
        "x",
        &inputs,
    )
    .await;
    assert!(a.unwrap_err().to_string().contains("no embeddings API"));
    assert!(embed(&c, &cfg(ProviderKind::Ollama, &base, None), "m", &[])
        .await
        .unwrap()
        .is_empty());
}
