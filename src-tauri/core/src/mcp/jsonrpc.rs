//! JSON-RPC 2.0 helpers.

use crate::{Error, Result};
use serde_json::{json, Value};

pub const PROTOCOL_VERSION: &str = "2025-03-26";

pub fn request(id: u64, method: &str, params: Option<Value>) -> Value {
    let mut v = json!({"jsonrpc": "2.0", "id": id, "method": method});
    if let Some(p) = params {
        v["params"] = p;
    }
    v
}

pub fn notification(method: &str, params: Option<Value>) -> Value {
    let mut v = json!({"jsonrpc": "2.0", "method": method});
    if let Some(p) = params {
        v["params"] = p;
    }
    v
}

pub fn error_response(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

pub fn result_response(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

#[derive(Debug)]
pub enum Incoming {
    Response { id: Value, outcome: Result<Value> },
    Request { id: Value, method: String },
    Notification,
    Invalid,
}

pub fn classify(v: &Value) -> Incoming {
    if let Some(method) = v.get("method").and_then(Value::as_str) {
        return match v.get("id") {
            Some(id) if !id.is_null() => Incoming::Request {
                id: id.clone(),
                method: method.to_string(),
            },
            _ => Incoming::Notification,
        };
    }
    let Some(id) = v.get("id") else {
        return Incoming::Invalid;
    };
    if let Some(err) = v.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(0);
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        return Incoming::Response {
            id: id.clone(),
            outcome: Err(Error::Other(format!("MCP error {code}: {msg}"))),
        };
    }
    if let Some(res) = v.get("result") {
        return Incoming::Response {
            id: id.clone(),
            outcome: Ok(res.clone()),
        };
    }
    Incoming::Invalid
}

/// The reply we give to a server→client request.
pub fn reply_to_server_request(id: &Value, method: &str) -> Value {
    if method == "ping" {
        result_response(id, json!({}))
    } else {
        error_response(id, -32601, "Method not supported by AiMitra")
    }
}

pub fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "aimitra", "version": env!("CARGO_PKG_VERSION")}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classifies_messages() {
        assert!(matches!(
            classify(&json!({"id":1,"result":{}})),
            Incoming::Response { .. }
        ));
        assert!(matches!(
            classify(&json!({"id":1,"error":{"code":-1,"message":"x"}})),
            Incoming::Response {
                outcome: Err(_),
                ..
            }
        ));
        assert!(matches!(
            classify(&json!({"id":"a","method":"sampling/createMessage"})),
            Incoming::Request { .. }
        ));
        assert!(matches!(
            classify(&json!({"method":"notifications/x"})),
            Incoming::Notification
        ));
        assert!(matches!(classify(&json!({"foo":1})), Incoming::Invalid));
    }
    #[test]
    fn unsupported_requests_get_method_not_found() {
        let r = reply_to_server_request(&json!(5), "sampling/createMessage");
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(
            reply_to_server_request(&json!(5), "ping")["result"],
            json!({})
        );
    }
}
