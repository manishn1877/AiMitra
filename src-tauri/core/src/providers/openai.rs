//! OpenAI-compatible endpoints (OpenAI, LM Studio, llama-server, vLLM, OpenRouter, ...).

use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use super::sse::sse_data;
use super::*;

pub(crate) fn message_json(m: &ChatMessage) -> Value {
    let role = match m.role {
        Role::System => "system",
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    if m.images.is_empty() {
        return json!({ "role": role, "content": m.content });
    }
    let mut parts = vec![json!({ "type": "text", "text": m.content })];
    for img in &m.images {
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": format!("data:{};base64,{}", img.mime, img.base64) }
        }));
    }
    json!({ "role": role, "content": parts })
}

pub(crate) fn chat_body(req: &ChatRequest) -> Value {
    let p = &req.params;
    let mut body = json!({
        "model": req.model,
        "messages": req.messages.iter().map(message_json).collect::<Vec<_>>(),
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    let o = body.as_object_mut().expect("object");
    if let Some(v) = p.temperature {
        o.insert("temperature".into(), json!(v));
    }
    if let Some(v) = p.top_p {
        o.insert("top_p".into(), json!(v));
    }
    if let Some(v) = p.max_tokens {
        o.insert("max_tokens".into(), json!(v));
    }
    if !p.stop.is_empty() {
        o.insert("stop".into(), json!(p.stop));
    }
    if let Some(v) = p.seed {
        o.insert("seed".into(), json!(v));
    }
    if let Some(v) = p.top_k {
        o.insert("top_k".into(), json!(v));
    }
    if let Some(v) = p.presence_penalty {
        o.insert("presence_penalty".into(), json!(v));
    }
    if let Some(v) = p.frequency_penalty {
        o.insert("frequency_penalty".into(), json!(v));
    }
    body
}

pub(crate) fn chat_request(c: &Client, cfg: &ProviderConfig, req: &ChatRequest) -> RequestBuilder {
    request(
        c,
        cfg,
        Method::POST,
        join(&cfg.base_url, "chat/completions"),
    )
    .json(&chat_body(req))
}

pub(crate) fn parse_line(line: &str) -> Result<Vec<Ev>> {
    let Some(data) = sse_data(line) else {
        return Ok(vec![]);
    };
    if data == "[DONE]" {
        return Ok(vec![Ev::Done]);
    }
    let Ok(v) = serde_json::from_str::<Value>(data) else {
        return Ok(vec![]);
    };
    if let Some(err) = v.get("error") {
        return Err(Error::Provider {
            status: 200,
            message: error_message(err),
        });
    }
    let mut out = vec![];
    // `reasoning_content` (thinking models) is intentionally not shown as reply text.
    if let Some(t) = v["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|t| !t.is_empty())
    {
        out.push(Ev::Token(t.to_string()));
    }
    let prompt = u32_of(&v["usage"]["prompt_tokens"]);
    let completion = u32_of(&v["usage"]["completion_tokens"]);
    let tps = v["timings"]["predicted_per_second"]
        .as_f64()
        .map(|x| x as f32);
    if prompt.is_some() || completion.is_some() || tps.is_some() {
        out.push(Ev::Usage {
            prompt,
            completion,
            tps,
        });
    }
    Ok(out)
}

fn ctx_of(m: &Value) -> Option<u32> {
    [
        "context_length",
        "max_context_length",
        "context_window",
        "max_model_len",
    ]
    .iter()
    .find_map(|k| u32_of(&m[*k]))
    .or_else(|| u32_of(&m["meta"]["n_ctx_train"]))
}

pub(crate) fn parse_models(v: &Value, provider_id: &str) -> Vec<ModelInfo> {
    let arr = v["data"]
        .as_array()
        .or_else(|| v["models"].as_array())
        .or_else(|| v.as_array());
    let mut out: Vec<ModelInfo> = arr
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"]
                .as_str()
                .or_else(|| m["model"].as_str())
                .or_else(|| m["name"].as_str())?;
            let vision = if m["type"].as_str() == Some("vlm") || m["vision"].as_bool() == Some(true)
            {
                Some(true)
            } else {
                None
            };
            Some(ModelInfo {
                id: id.to_string(),
                name: m["name"]
                    .as_str()
                    .filter(|n| n.len() < 200)
                    .unwrap_or(id)
                    .to_string(),
                provider_id: provider_id.to_string(),
                context_length: ctx_of(m),
                supports_vision: vision,
                size_bytes: m["meta"]["size"].as_u64().or_else(|| m["size"].as_u64()),
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out.dedup_by(|a, b| a.id == b.id);
    out
}

pub(crate) async fn list(c: &Client, cfg: &ProviderConfig) -> Result<Vec<ModelInfo>> {
    let v = get_json(c, cfg, join(&cfg.base_url, "models")).await?;
    Ok(parse_models(&v, &cfg.id))
}

pub(crate) fn parse_embeddings(v: &Value) -> Result<Vec<Vec<f32>>> {
    let data = v["data"]
        .as_array()
        .ok_or_else(|| Error::Other("unexpected embeddings response".into()))?;
    let mut rows: Vec<(u64, Vec<f32>)> = data
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let vec = d["embedding"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_f64().map(|f| f as f32))
                        .collect()
                })
                .unwrap_or_default();
            (d["index"].as_u64().unwrap_or(i as u64), vec)
        })
        .collect();
    rows.sort_by_key(|(i, _)| *i);
    Ok(rows.into_iter().map(|(_, v)| v).collect())
}

pub(crate) async fn embed(
    c: &Client,
    cfg: &ProviderConfig,
    model: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>> {
    let body = json!({ "model": model, "input": inputs });
    let v = post_json(
        c,
        cfg,
        join(&cfg.base_url, "embeddings"),
        &body,
        EMBED_REQUEST_TIMEOUT,
    )
    .await?;
    parse_embeddings(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_with_params_and_images() {
        let mut m = ChatMessage::user("hi");
        m.images.push(ImageData {
            mime: "image/png".into(),
            base64: "AAA".into(),
        });
        let req = ChatRequest {
            model: "m".into(),
            messages: vec![ChatMessage::system("s"), m],
            params: GenParams {
                temperature: Some(0.5),
                max_tokens: Some(9),
                stop: vec!["x".into()],
                ..Default::default()
            },
        };
        let b = chat_body(&req);
        assert_eq!(b["stream"], true);
        assert_eq!(b["stream_options"]["include_usage"], true);
        assert_eq!(b["temperature"], 0.5);
        assert_eq!(b["max_tokens"], 9);
        assert_eq!(b["stop"][0], "x");
        assert!(b.get("seed").is_none());
        assert_eq!(b["messages"][0]["content"], "s");
        assert_eq!(
            b["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AAA"
        );
    }

    #[test]
    fn parses_stream_lines() {
        assert_eq!(parse_line(": keep-alive").unwrap(), vec![]);
        assert_eq!(parse_line("data: [DONE]").unwrap(), vec![Ev::Done]);
        assert_eq!(parse_line("data: not json").unwrap(), vec![]);
        let ev = parse_line(r#"data: {"choices":[{"delta":{"content":"hé"}}]}"#).unwrap();
        assert_eq!(ev, vec![Ev::Token("hé".into())]);
        let ev =
            parse_line(r#"data: {"choices":[{"delta":{"reasoning_content":"think"}}]}"#).unwrap();
        assert!(ev.is_empty());
        let ev =
            parse_line(r#"data: {"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":5}}"#)
                .unwrap();
        assert_eq!(
            ev,
            vec![Ev::Usage {
                prompt: Some(3),
                completion: Some(5),
                tps: None
            }]
        );
        let err = parse_line(r#"data: {"error":{"message":"boom"}}"#).unwrap_err();
        assert!(err.to_string().contains("boom"));
    }

    #[test]
    fn parses_model_shapes() {
        let openai = json!({"data":[{"id":"b"},{"id":"a","context_length":8192}]});
        let m = parse_models(&openai, "p");
        assert_eq!(
            m.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(m[0].context_length, Some(8192));
        let llama = json!({"models":[{"name":"qwen.gguf","model":"qwen.gguf"}],"data":[{"id":"qwen.gguf","meta":{"n_ctx_train":32768,"size":123}}]});
        let m = parse_models(&llama, "p");
        assert_eq!(m[0].context_length, Some(32768));
        assert_eq!(m[0].size_bytes, Some(123));
    }

    #[test]
    fn embeddings_sorted_by_index() {
        let v = json!({"data":[{"index":1,"embedding":[2.0]},{"index":0,"embedding":[1.0]}]});
        assert_eq!(parse_embeddings(&v).unwrap(), vec![vec![1.0], vec![2.0]]);
    }
}
