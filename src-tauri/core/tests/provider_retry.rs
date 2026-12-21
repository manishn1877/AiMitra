//! Temporary provider errors are repeated a bounded number of times; permanent ones are not.
//! Cancellation interrupts the wait, and time-to-first-token is reported.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use aimitra_core::providers::{self, ChatMessage, ChatRequest, ProviderConfig, ProviderKind};
use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::post, Router};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct S {
    calls: Arc<AtomicUsize>,
    /// status returned for the first `fail_times` calls
    fail_status: u16,
    fail_times: usize,
    retry_after: Option<&'static str>,
}

async fn chat(State(s): State<S>) -> impl IntoResponse {
    let n = s.calls.fetch_add(1, Ordering::SeqCst);
    if n < s.fail_times {
        let mut h = axum::http::HeaderMap::new();
        if let Some(r) = s.retry_after {
            h.insert("retry-after", r.parse().unwrap());
        }
        return (
            StatusCode::from_u16(s.fail_status).unwrap(),
            h,
            "{\"error\":{\"message\":\"nope\"}}".to_string(),
        )
            .into_response();
    }
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"}}]}\n\ndata: [DONE]\n\n";
    ([("content-type", "text/event-stream")], sse).into_response()
}

async fn mock(
    status: u16,
    times: usize,
    retry_after: Option<&'static str>,
) -> (ProviderConfig, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let s = S {
        calls: calls.clone(),
        fail_status: status,
        fail_times: times,
        retry_after,
    };
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .with_state(s);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (
        ProviderConfig::new("mock", "Mock", ProviderKind::OpenAiCompat, &url),
        calls,
    )
}

fn req() -> ChatRequest {
    ChatRequest {
        model: "m".into(),
        messages: vec![ChatMessage::user("hi")],
        params: Default::default(),
    }
}

async fn run(
    cfg: &ProviderConfig,
    cancel: &CancellationToken,
) -> aimitra_core::Result<(providers::ChatOutcome, String)> {
    let http = providers::client();
    let mut text = String::new();
    let out =
        providers::stream_chat(&http, cfg, &req(), cancel, &mut |t: &str| text.push_str(t)).await?;
    Ok((out, text))
}

#[tokio::test]
async fn retries_rate_limits_then_succeeds_and_reports_ttft() {
    let (cfg, calls) = mock(429, 2, Some("0")).await;
    let (out, text) = run(&cfg, &CancellationToken::new()).await.unwrap();
    assert_eq!(text, "hello");
    assert_eq!(out.retries, 2);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(out.first_token_ms.is_some());
}

#[tokio::test]
async fn gives_up_after_the_bound_and_returns_the_provider_error() {
    let (cfg, calls) = mock(503, 99, Some("0")).await;
    let err = run(&cfg, &CancellationToken::new())
        .await
        .unwrap_err()
        .to_string();
    assert_eq!(calls.load(Ordering::SeqCst), 3, "one try and two retries");
    assert!(
        err.contains("503") || err.to_lowercase().contains("nope"),
        "{err}"
    );
}

#[tokio::test]
async fn permanent_errors_are_not_repeated() {
    for status in [400u16, 401, 404, 500] {
        let (cfg, calls) = mock(status, 99, None).await;
        assert!(run(&cfg, &CancellationToken::new()).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 1, "status {status}");
    }
}

#[tokio::test]
async fn cancelling_during_the_wait_stops_without_another_call() {
    let (cfg, calls) = mock(503, 99, Some("5")).await;
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        c2.cancel();
    });
    let started = std::time::Instant::now();
    let (out, _) = run(&cfg, &cancel).await.unwrap();
    assert!(out.stopped);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "wait was not interrupted"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}
