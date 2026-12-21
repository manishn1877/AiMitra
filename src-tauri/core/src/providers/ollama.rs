//! Ollama native API (/api/chat NDJSON, /api/tags, /api/show, /api/embed).

use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use super::*;

fn api(cfg: &ProviderConfig, path: &str) -> String {
    join(&root(&cfg.base_url, "v1"), &format!("api/{path}"))
}

pub(crate) fn chat_body(req: &ChatRequest) -> Value {
    let p = &req.params;
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            let mut o = json!({ "role": role, "content": m.content });
            if !m.images.is_empty() {
                o["images"] = json!(m
                    .images
                    .iter()
                    .map(|i| i.base64.clone())
                    .collect::<Vec<_>>());
            }
            o
        })
        .collect();
    let mut options = serde_json::Map::new();
    if let Some(v) = p.temperature {
        options.insert("temperature".into(), json!(v));
    }
    if let Some(v) = p.top_p {
        options.insert("top_p".into(), json!(v));
    }
    if let Some(v) = p.max_tokens {
        options.insert("num_predict".into(), json!(v));
    }
    if !p.stop.is_empty() {
        options.insert("stop".into(), json!(p.stop));
    }
    if let Some(v) = p.seed {
        options.insert("seed".into(), json!(v));
    }
    if let Some(v) = p.top_k {
        options.insert("top_k".into(), json!(v));
    }
    if let Some(v) = p.presence_penalty {
        options.insert("presence_penalty".into(), json!(v));
    }
    if let Some(v) = p.frequency_penalty {
        options.insert("frequency_penalty".into(), json!(v));
    }
    json!({ "model": req.model, "messages": messages, "stream": true, "options": options })
}

pub(crate) fn chat_request(c: &Client, cfg: &ProviderConfig, req: &ChatRequest) -> RequestBuilder {
    request(c, cfg, Method::POST, api(cfg, "chat")).json(&chat_body(req))
}

pub(crate) fn parse_line(line: &str) -> Result<Vec<Ev>> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(vec![]);
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Ok(vec![]);
    };
    if let Some(err) = v.get("error") {
        return Err(Error::Provider {
            status: 200,
            message: error_message(err),
        });
    }
    let mut out = vec![];
    if let Some(t) = v["message"]["content"].as_str().filter(|t| !t.is_empty()) {
        out.push(Ev::Token(t.to_string()));
    }
    if v["done"].as_bool() == Some(true) {
        let completion = u32_of(&v["eval_count"]);
        let tps = match (v["eval_count"].as_f64(), v["eval_duration"].as_f64()) {
            (Some(n), Some(ns)) if ns > 0.0 => Some((n * 1e9 / ns) as f32),
            _ => None,
        };
        out.push(Ev::Usage {
            prompt: u32_of(&v["prompt_eval_count"]),
            completion,
            tps,
        });
        out.push(Ev::Done);
    }
    Ok(out)
}

/// (context length, supports vision) from an /api/show response.
pub(crate) fn parse_show(v: &Value) -> (Option<u32>, Option<bool>) {
    let ctx = v["model_info"].as_object().and_then(|o| {
        o.iter()
            .find(|(k, _)| k.ends_with(".context_length"))
            .and_then(|(_, x)| u32_of(x))
    });
    let vision = v["capabilities"]
        .as_array()
        .map(|a| a.iter().any(|c| c.as_str() == Some("vision")));
    (ctx, vision)
}

pub(crate) fn parse_tags(v: &Value, provider_id: &str) -> Vec<ModelInfo> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["model"].as_str().or_else(|| m["name"].as_str())?;
            Some(ModelInfo {
                id: id.to_string(),
                name: m["name"].as_str().unwrap_or(id).to_string(),
                provider_id: provider_id.to_string(),
                context_length: None,
                supports_vision: None,
                size_bytes: m["size"].as_u64(),
            })
        })
        .collect()
}

/// With `details`, fills context length / vision from /api/show (best effort, 8 at a time,
/// first 32 models only, short timeout each).
pub(crate) async fn list(
    c: &Client,
    cfg: &ProviderConfig,
    details: bool,
) -> Result<Vec<ModelInfo>> {
    let v = get_json(c, cfg, api(cfg, "tags")).await?;
    let mut models = parse_tags(&v, &cfg.id);
    if details {
        let limit = models.len().min(32);
        for chunk in models[..limit].chunks_mut(8) {
            let futs = chunk.iter().map(|m| async {
                let body = json!({ "model": m.id, "name": m.id });
                let rb = request(c, cfg, Method::POST, api(cfg, "show"))
                    .timeout(std::time::Duration::from_secs(3))
                    .json(&body);
                match rb.send().await {
                    Ok(r) if r.status().is_success() => {
                        r.json::<Value>().await.ok().map(|j| parse_show(&j))
                    }
                    _ => None,
                }
            });
            let results = futures::future::join_all(futs).await;
            for (m, r) in chunk.iter_mut().zip(results) {
                if let Some((ctx, vision)) = r {
                    m.context_length = ctx;
                    m.supports_vision = vision;
                }
            }
        }
    }
    Ok(models)
}

pub(crate) async fn embed(
    c: &Client,
    cfg: &ProviderConfig,
    model: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>> {
    let body = json!({ "model": model, "input": inputs });
    let v = post_json(c, cfg, api(cfg, "embed"), &body, EMBED_REQUEST_TIMEOUT).await?;
    let arr = v["embeddings"]
        .as_array()
        .ok_or_else(|| Error::Other("unexpected embeddings response".into()))?;
    Ok(arr
        .iter()
        .map(|e| {
            e.as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_f64().map(|f| f as f32))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_uses_options_and_images() {
        let mut m = ChatMessage::user("see");
        m.images.push(ImageData {
            mime: "image/png".into(),
            base64: "QUJD".into(),
        });
        let req = ChatRequest {
            model: "llama3".into(),
            messages: vec![m],
            params: GenParams {
                temperature: Some(0.1),
                max_tokens: Some(64),
                top_k: Some(40),
                ..Default::default()
            },
        };
        let b = chat_body(&req);
        assert!((b["options"]["temperature"].as_f64().unwrap() - 0.1).abs() < 1e-6);
        assert_eq!(b["options"]["num_predict"], 64);
        assert_eq!(b["options"]["top_k"], 40);
        assert_eq!(b["messages"][0]["images"][0], "QUJD");
        assert!(b["options"].get("seed").is_none());
    }

    #[test]
    fn parses_ndjson() {
        let ev =
            parse_line(r#"{"message":{"role":"assistant","content":"hi"},"done":false}"#).unwrap();
        assert_eq!(ev, vec![Ev::Token("hi".into())]);
        let ev = parse_line(r#"{"message":{"content":""},"done":true,"prompt_eval_count":4,"eval_count":10,"eval_duration":500000000}"#).unwrap();
        assert_eq!(ev.len(), 2);
        assert_eq!(
            ev[0],
            Ev::Usage {
                prompt: Some(4),
                completion: Some(10),
                tps: Some(20.0)
            }
        );
        assert_eq!(ev[1], Ev::Done);
        assert!(parse_line(r#"{"error":"model not found"}"#)
            .unwrap_err()
            .to_string()
            .contains("model not found"));
        assert!(parse_line("").unwrap().is_empty());
    }

    #[test]
    fn show_and_tags() {
        let (ctx, vis) = parse_show(
            &json!({"model_info":{"general.architecture":"llama","llama.context_length":131072},"capabilities":["completion","vision"]}),
        );
        assert_eq!((ctx, vis), (Some(131072), Some(true)));
        let tags = parse_tags(
            &json!({"models":[{"name":"a:latest","model":"a:latest","size":5}]}),
            "o",
        );
        assert_eq!(tags[0].size_bytes, Some(5));
    }

    #[test]
    fn v1_suffix_tolerated() {
        let c = ProviderConfig::new("o", "O", ProviderKind::Ollama, "http://h:11434/v1/");
        assert_eq!(api(&c, "chat"), "http://h:11434/api/chat");
    }
}
