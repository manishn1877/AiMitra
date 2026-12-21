//! Tool permissions: risk classification, per-tool policy and the approval interface.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolPolicy {
    Ask,
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    High,
}

const RISKY_WORDS: &[&str] = &[
    "write",
    "delete",
    "remove",
    "exec",
    "run",
    "shell",
    "send",
    "post",
    "drop",
    "kill",
    "rm",
    "move",
    "overwrite",
    "format",
];

fn name_is_risky(name: &str) -> bool {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            RISKY_WORDS.contains(&w) || RISKY_WORDS.iter().any(|r| r.len() > 3 && w.starts_with(r))
        })
}

fn hint(annotations: &Value, key: &str) -> Option<bool> {
    annotations.get(key).and_then(Value::as_bool)
}

/// High risk when the server says destructive, or the name suggests a side effect. Server hints
/// are untrusted: they can only *lower* friction for tools that are not high risk by name.
pub fn classify(name: &str, annotations: &Value) -> Risk {
    if hint(annotations, "destructiveHint") == Some(true) || name_is_risky(name) {
        Risk::High
    } else {
        Risk::Low
    }
}

/// Explicit user choice wins. Otherwise: read-only low-risk tools run without a prompt,
/// everything else asks.
pub fn effective_policy(
    explicit: Option<ToolPolicy>,
    risk: Risk,
    annotations: &Value,
) -> ToolPolicy {
    if let Some(p) = explicit {
        return p;
    }
    if risk == Risk::Low && hint(annotations, "readOnlyHint") == Some(true) {
        ToolPolicy::Allow
    } else {
        ToolPolicy::Ask
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalRequest {
    pub server: String,
    pub tool: String,
    pub qualified_name: String,
    pub description: String,
    pub args: Value,
    pub risk: Risk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    AllowOnce,
    AllowAlways,
    Deny,
    Timeout,
}

pub trait Approver: Send + Sync {
    fn approve<'a>(&'a self, req: &'a ApprovalRequest) -> BoxFuture<'a, ApprovalDecision>;
}

/// Always answers the same way (tests, headless runs).
pub struct FixedApprover(pub ApprovalDecision);
impl Approver for FixedApprover {
    fn approve<'a>(&'a self, _req: &'a ApprovalRequest) -> BoxFuture<'a, ApprovalDecision> {
        let d = self.0;
        Box::pin(async move { d })
    }
}

/// Runs an approval future with a deadline; expiry is a [`ApprovalDecision::Timeout`] (a refusal).
pub async fn with_timeout<F: Future<Output = ApprovalDecision>>(
    dur: Duration,
    fut: F,
) -> ApprovalDecision {
    tokio::time::timeout(dur, fut)
        .await
        .unwrap_or(ApprovalDecision::Timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classification_and_defaults() {
        assert_eq!(classify("read_file", &json!({})), Risk::Low);
        for n in [
            "delete_all",
            "run_command",
            "write_file",
            "send-email",
            "shell",
            "killProcess",
        ] {
            assert_eq!(classify(n, &json!({})), Risk::High, "{n}");
        }
        assert_eq!(
            classify("list", &json!({"destructiveHint": true})),
            Risk::High
        );
        let ro = json!({"readOnlyHint": true});
        assert_eq!(effective_policy(None, Risk::Low, &ro), ToolPolicy::Allow);
        assert_eq!(
            effective_policy(None, Risk::Low, &json!({})),
            ToolPolicy::Ask
        );
        // a server cannot talk its way out of the prompt for a risky-looking tool
        assert_eq!(effective_policy(None, Risk::High, &ro), ToolPolicy::Ask);
        assert_eq!(
            effective_policy(Some(ToolPolicy::Allow), Risk::High, &json!({})),
            ToolPolicy::Allow
        );
        assert_eq!(
            effective_policy(Some(ToolPolicy::Deny), Risk::Low, &ro),
            ToolPolicy::Deny
        );
    }

    #[tokio::test]
    async fn timeout_is_a_refusal() {
        let d = with_timeout(Duration::from_millis(20), async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            ApprovalDecision::AllowOnce
        })
        .await;
        assert_eq!(d, ApprovalDecision::Timeout);
    }
}
