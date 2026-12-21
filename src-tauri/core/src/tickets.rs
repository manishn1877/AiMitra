//! Single-use, expiring tickets that tie a user decision to one exact action.
//!
//! The backend, not the UI, decides whether a risky action may run: the action's command must
//! present a ticket that was issued for the same tool, the same arguments (compared by hash) and
//! the same run, that has not expired and has not been used. Using a ticket consumes it, and a
//! failed check burns it, so one approval can never cover two calls or a different call.
//!
//! This stops logic mistakes in the UI (a missing await, a stale approval, replayed or edited
//! arguments). It cannot protect against a fully compromised UI process, which can ask the user
//! for approval like any other caller.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{Error, Result};

/// Most tickets held at once; the oldest are dropped first.
const MAX_TICKETS: usize = 64;

#[derive(Debug)]
struct Ticket<T> {
    tool: String,
    args_hash: String,
    run: Option<String>,
    expires_ms: i64,
    issued_ms: i64,
    payload: T,
}

/// Hash of `v` that does not depend on key order or whitespace.
pub fn args_hash(v: &Value) -> String {
    fn canon(v: &Value, out: &mut String) {
        match v {
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                out.push('{');
                for k in keys {
                    out.push_str(&Value::String(k.clone()).to_string());
                    out.push(':');
                    canon(&m[k], out);
                    out.push(',');
                }
                out.push('}');
            }
            Value::Array(a) => {
                out.push('[');
                for x in a {
                    canon(x, out);
                    out.push(',');
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut s = String::new();
    canon(v, &mut s);
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub struct Tickets<T = ()> {
    inner: Mutex<HashMap<String, Ticket<T>>>,
}

impl<T> Default for Tickets<T> {
    fn default() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
        }
    }
}

impl<T> Tickets<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn issue(
        &self,
        tool: &str,
        args: &Value,
        run: Option<&str>,
        ttl_ms: i64,
        payload: T,
    ) -> String {
        self.issue_at(now_ms(), tool, args, run, ttl_ms, payload)
    }

    pub fn issue_at(
        &self,
        now: i64,
        tool: &str,
        args: &Value,
        run: Option<&str>,
        ttl_ms: i64,
        payload: T,
    ) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        let mut m = self.inner.lock();
        m.retain(|_, t| t.expires_ms > now);
        while m.len() >= MAX_TICKETS {
            let Some(oldest) = m
                .iter()
                .min_by_key(|(_, t)| t.issued_ms)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            m.remove(&oldest);
        }
        m.insert(
            id.clone(),
            Ticket {
                tool: tool.into(),
                args_hash: args_hash(args),
                run: run.map(Into::into),
                expires_ms: now + ttl_ms,
                issued_ms: now,
                payload,
            },
        );
        id
    }

    pub fn redeem(&self, id: &str, tool: &str, args: &Value, run: Option<&str>) -> Result<T> {
        self.redeem_at(now_ms(), id, tool, args, run)
    }

    /// Consumes the ticket. Any mismatch or expiry also removes it.
    pub fn redeem_at(
        &self,
        now: i64,
        id: &str,
        tool: &str,
        args: &Value,
        run: Option<&str>,
    ) -> Result<T> {
        let t = self.inner.lock().remove(id).ok_or_else(|| {
            Error::Invalid("this approval is missing, already used or revoked".into())
        })?;
        if t.expires_ms <= now {
            return Err(Error::Invalid("this approval has expired".into()));
        }
        if t.tool != tool || t.args_hash != args_hash(args) || t.run.as_deref() != run {
            return Err(Error::Invalid(
                "this approval was given for a different action".into(),
            ));
        }
        Ok(t.payload)
    }

    pub fn revoke(&self, id: &str) -> bool {
        self.inner.lock().remove(id).is_some()
    }

    /// Revokes everything issued for `run`; with `None`, everything.
    pub fn revoke_run(&self, run: Option<&str>) -> usize {
        let mut m = self.inner.lock();
        let before = m.len();
        match run {
            Some(r) => m.retain(|_, t| t.run.as_deref() != Some(r)),
            None => m.clear(),
        }
        before - m.len()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hash_ignores_key_order_but_not_values() {
        assert_eq!(
            args_hash(&json!({"a":1,"b":[1,2],"c":{"x":1,"y":2}})),
            args_hash(&json!({"c":{"y":2,"x":1},"b":[1,2],"a":1}))
        );
        assert_ne!(args_hash(&json!({"a":1})), args_hash(&json!({"a":2})));
        assert_ne!(
            args_hash(&json!({"a":[1,2]})),
            args_hash(&json!({"a":[2,1]}))
        );
        assert_ne!(args_hash(&json!({"a":"1"})), args_hash(&json!({"a":1})));
    }

    #[test]
    fn redeems_once_for_the_exact_call() {
        let t: Tickets<&str> = Tickets::new();
        let args = json!({"url":"https://example.com"});
        let id = t.issue("web_fetch", &args, Some("run1"), 60_000, "payload");
        assert_eq!(
            t.redeem(&id, "web_fetch", &args, Some("run1")).unwrap(),
            "payload"
        );
        // The same approval cannot be replayed.
        assert!(t.redeem(&id, "web_fetch", &args, Some("run1")).is_err());
    }

    #[test]
    fn a_ticket_for_another_tool_arguments_or_run_is_refused_and_burned() {
        let t: Tickets = Tickets::new();
        let args = json!({"url":"https://a.example"});
        for (tool, a, run) in [
            ("write_file", args.clone(), Some("r")),
            (
                "web_fetch",
                json!({"url":"https://evil.example"}),
                Some("r"),
            ),
            ("web_fetch", args.clone(), Some("other-run")),
            ("web_fetch", args.clone(), None),
        ] {
            let id = t.issue("web_fetch", &args, Some("r"), 60_000, ());
            assert!(t.redeem(&id, tool, &a, run).is_err(), "{tool} {a} {run:?}");
            assert!(
                t.redeem(&id, "web_fetch", &args, Some("r")).is_err(),
                "must be burned after a failed check"
            );
        }
        assert!(t.is_empty());
    }

    #[test]
    fn expired_forged_and_revoked_tickets_fail() {
        let t: Tickets = Tickets::new();
        let args = json!({});
        let id = t.issue_at(1_000, "x", &args, None, 500, ());
        assert!(
            t.redeem_at(1_500, &id, "x", &args, None).is_err(),
            "expires exactly at the deadline"
        );
        let id = t.issue_at(1_000, "x", &args, None, 500, ());
        assert!(t.redeem_at(1_499, &id, "x", &args, None).is_ok());
        assert!(t
            .redeem("00000000-0000-0000-0000-000000000000", "x", &args, None)
            .is_err());
        let id = t.issue("x", &args, Some("r"), 60_000, ());
        assert!(t.revoke(&id));
        assert!(t.redeem(&id, "x", &args, Some("r")).is_err());
    }

    #[test]
    fn revoking_a_run_leaves_other_runs_alone_and_the_book_is_bounded() {
        let t: Tickets = Tickets::new();
        let a = t.issue("x", &json!({}), Some("r1"), 60_000, ());
        let b = t.issue("x", &json!({}), Some("r2"), 60_000, ());
        assert_eq!(t.revoke_run(Some("r1")), 1);
        assert!(t.redeem(&a, "x", &json!({}), Some("r1")).is_err());
        assert!(t.redeem(&b, "x", &json!({}), Some("r2")).is_ok());
        for i in 0..(MAX_TICKETS + 20) {
            t.issue_at(i as i64, "x", &json!({ "i": i }), None, 1_000_000, ());
        }
        assert!(t.len() <= MAX_TICKETS);
    }
}
