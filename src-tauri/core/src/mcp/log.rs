//! Tool execution log: bounded in-memory ring plus an optional persistent sink.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const CAP: usize = 500;
const PREVIEW: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogDecision {
    /// Policy allowed it without asking.
    Auto,
    AllowOnce,
    AllowAlways,
    Denied,
    Timeout,
    /// The tool is switched off in the server settings.
    Suppressed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolLogEntry {
    pub id: u64,
    pub ts: i64,
    pub server: String,
    pub tool: String,
    pub args_preview: String,
    pub decision: LogDecision,
    pub ok: bool,
    pub duration_ms: u64,
    pub result_preview: String,
}

pub trait LogSink: Send + Sync {
    fn record(&self, entry: &ToolLogEntry);
}

fn secret_key(k: &str) -> bool {
    let k = k.to_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "authorization",
        "credential",
    ]
    .iter()
    .any(|w| k.contains(w))
}

pub fn scrub(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        if secret_key(k) {
                            Value::String("***".into())
                        } else {
                            scrub(v)
                        },
                    )
                })
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(scrub).collect()),
        other => other.clone(),
    }
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// JSON text of `args` with secret-looking values replaced, truncated for display.
pub fn redact_args(args: &Value) -> String {
    truncate(&scrub(args).to_string(), PREVIEW)
}

#[derive(Default)]
pub struct ToolLog {
    entries: Mutex<VecDeque<ToolLogEntry>>,
    next: AtomicU64,
    sink: Mutex<Option<Arc<dyn LogSink>>>,
}

impl ToolLog {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set_sink(&self, sink: Arc<dyn LogSink>) {
        *self.sink.lock() = Some(sink);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        server: &str,
        tool: &str,
        args: &Value,
        decision: LogDecision,
        ok: bool,
        duration_ms: u64,
        result: &str,
    ) {
        let entry = ToolLogEntry {
            id: self.next.fetch_add(1, Ordering::Relaxed) + 1,
            ts: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0),
            server: server.into(),
            tool: tool.into(),
            args_preview: redact_args(args),
            decision,
            ok,
            duration_ms,
            result_preview: truncate(result, PREVIEW),
        };
        if let Some(s) = self.sink.lock().clone() {
            s.record(&entry);
        }
        let mut q = self.entries.lock();
        if q.len() >= CAP {
            q.pop_front();
        }
        q.push_back(entry);
    }
    /// Newest first.
    pub fn entries(&self) -> Vec<ToolLogEntry> {
        self.entries.lock().iter().rev().cloned().collect()
    }
    pub fn clear(&self) {
        self.entries.lock().clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_nested_secrets_and_truncates() {
        let s = redact_args(
            &json!({"q":"hi","apiKey":"sk-123","nested":{"Password":"p","list":[{"auth_token":"t"}]}}),
        );
        assert!(!s.contains("sk-123") && !s.contains("\"p\"") && !s.contains("\"t\""));
        assert!(s.contains("\"q\":\"hi\"") && s.contains("***"));
        assert!(redact_args(&json!({"x": "a".repeat(2000)})).chars().count() <= PREVIEW + 1);
    }

    #[test]
    fn ring_is_bounded_newest_first() {
        let log = ToolLog::new();
        for i in 0..(CAP + 10) {
            log.record(
                "s",
                &format!("t{i}"),
                &json!({}),
                LogDecision::Auto,
                true,
                1,
                "ok",
            );
        }
        let e = log.entries();
        assert_eq!(e.len(), CAP);
        assert_eq!(e[0].tool, format!("t{}", CAP + 9));
    }
}
