//! Anthropic Messages API (SSE).

use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use super::sse::sse_data;
use super::*;

fn api(cfg: &ProviderConfig, path: &str) -> String {
    join(&root(&cfg.base_url, "v1"), &format!("v1/{path}"))
}

pub(crate) fn chat_body(req: &ChatRequest) -> Value {
    let p = &req.params;
    let system: Vec<&str> = req
        .messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect();
    let messages: Vec<Value> = req
        .messages
        .iter()
        .filter(|m| m.role != Role::System)
        .map(|m| {
            let role = if m.role == Role::Assistant { "assistant" } else { "user" };
            if m.images.is_empty() {
                return json!({ "role": role, "content": m.content });
            }
            let mut parts: Vec<Value> = m
                .images
                .iter()
                .map(|i| json!({ "type": "image", "source": { "type": "base64", "media_type": i.mime, "data": i.base64 } }))
                .collect();
            parts.push(json!({ "type": "text", "text": m.content }));
            json!({ "role": role, "content": parts })
        })
        .collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": p.max_tokens.unwrap_or(4096),
        "stream": true,
        "messages": messages,
    });
    let o = body.as_object_mut().expect("object");
    if !system.is_empty() {
        o.insert("system".into(), json!(system.join("\n\n")));
    }
    if let Some(v) = p.temperature {
        o.insert("temperature".into(), json!(v));
    }
    if let Some(v) = p.top_p {
        o.insert("top_p".into(), json!(v));
    }
    if let Some(v) = p.top_k {
        o.insert("top_k".into(), json!(v));
    }
    if !p.stop.is_empty() {
        o.insert("stop_sequences".into(), json!(p.stop));
    }
    body
}

pub(crate) fn chat_request(c: &Client, cfg: &ProviderConfig, req: &ChatRequest) -> RequestBuilder {
    request(c, cfg, Method::POST, api(cfg, "messages")).json(&chat_body(req))
}

pub(crate) fn parse_line(line: &str) -> Result<Vec<Ev>> {
    let Some(data) = sse_data(line) else {
        return Ok(vec![]);
    };
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return Ok(vec![]);
    };
    match v["type"].as_str() {
        Some("content_block_delta") => Ok(v["delta"]["text"]
            .as_str()
            .filter(|t| !t.is_empty() && v["delta"]["type"].as_str() == Some("text_delta"))
            .map(|t| vec![Ev::Token(t.to_string())])
            .unwrap_or_default()),
        Some("message_start") => Ok(vec![Ev::Usage {
            prompt: u32_of(&v["message"]["usage"]["input_tokens"]),
            completion: None,
            tps: None,
        }]),
        Some("message_delta") => Ok(vec![Ev::Usage {
            prompt: None,
            completion: u32_of(&v["usage"]["output_tokens"]),
            tps: None,
        }]),
        Some("message_stop") => Ok(vec![Ev::Done]),
        Some("error") => Err(Error::Provider {
            status: 200,
            message: error_message(&v["error"]),
        }),
        _ => Ok(vec![]),
    }
}

pub(crate) fn parse_models(v: &Value, provider_id: &str) -> Vec<ModelInfo> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            Some(ModelInfo {
                id: id.to_string(),
                name: m["display_name"].as_str().unwrap_or(id).to_string(),
                provider_id: provider_id.to_string(),
                context_length: None,
                supports_vision: Some(true),
                size_bytes: None,
            })
        })
        .collect()
}

pub(crate) async fn list(c: &Client, cfg: &ProviderConfig) -> Result<Vec<ModelInfo>> {
    let v = get_json(c, cfg, format!("{}?limit=1000", api(cfg, "models"))).await?;
    Ok(parse_models(&v, &cfg.id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_has_top_level_system_and_default_max_tokens() {
        let mut u = ChatMessage::user("look");
        u.images.push(ImageData {
            mime: "image/jpeg".into(),
            base64: "QQ==".into(),
        });
        let req = ChatRequest {
            model: "claude".into(),
            messages: vec![
                ChatMessage::system("be brief"),
                ChatMessage::system("be kind"),
                u,
            ],
            params: GenParams {
                stop: vec!["END".into()],
                top_k: Some(5),
                ..Default::default()
            },
        };
        let b = chat_body(&req);
        assert_eq!(b["system"], "be brief\n\nbe kind");
        assert_eq!(b["max_tokens"], 4096);
        assert_eq!(b["stop_sequences"][0], "END");
        assert_eq!(b["messages"].as_array().unwrap().len(), 1);
        assert_eq!(
            b["messages"][0]["content"][0]["source"]["media_type"],
            "image/jpeg"
        );
        assert_eq!(b["messages"][0]["content"][1]["text"], "look");
    }

    #[test]
    fn parses_events() {
        let t = parse_line(r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"yo"}}"#).unwrap();
        assert_eq!(t, vec![Ev::Token("yo".into())]);
        assert!(parse_line("event: content_block_delta").unwrap().is_empty());
        let s = parse_line(r#"data: {"type":"message_start","message":{"usage":{"input_tokens":7,"output_tokens":1}}}"#).unwrap();
        assert_eq!(
            s,
            vec![Ev::Usage {
                prompt: Some(7),
                completion: None,
                tps: None
            }]
        );
        let d =
            parse_line(r#"data: {"type":"message_delta","usage":{"output_tokens":12}}"#).unwrap();
        assert_eq!(
            d,
            vec![Ev::Usage {
                prompt: None,
                completion: Some(12),
                tps: None
            }]
        );
        assert_eq!(
            parse_line(r#"data: {"type":"message_stop"}"#).unwrap(),
            vec![Ev::Done]
        );
        assert!(parse_line(
            r#"data: {"type":"error","error":{"type":"overloaded_error","message":"busy"}}"#
        )
        .unwrap_err()
        .to_string()
        .contains("busy"));
    }

    #[test]
    fn v1_suffix_tolerated() {
        let c = ProviderConfig::new(
            "a",
            "A",
            ProviderKind::Anthropic,
            "https://api.anthropic.com/v1",
        );
        assert_eq!(api(&c, "messages"), "https://api.anthropic.com/v1/messages");
    }
}
