//! Google Gemini (generateContent SSE). The key is sent in `x-goog-api-key`, never in the URL.

use reqwest::{Client, Method, RequestBuilder};
use serde_json::{json, Value};

use super::sse::sse_data;
use super::*;

fn api(cfg: &ProviderConfig, path: &str) -> String {
    join(&root(&cfg.base_url, "v1beta"), &format!("v1beta/{path}"))
}

fn bare(model: &str) -> &str {
    model.strip_prefix("models/").unwrap_or(model)
}

pub(crate) fn chat_body(req: &ChatRequest) -> Value {
    let p = &req.params;
    let system: Vec<&str> = req
        .messages
        .iter()
        .filter(|m| m.role == Role::System)
        .map(|m| m.content.as_str())
        .collect();
    let contents: Vec<Value> = req
        .messages
        .iter()
        .filter(|m| m.role != Role::System)
        .map(|m| {
            let role = if m.role == Role::Assistant {
                "model"
            } else {
                "user"
            };
            let mut parts = vec![json!({ "text": m.content })];
            for i in &m.images {
                parts.push(json!({ "inline_data": { "mime_type": i.mime, "data": i.base64 } }));
            }
            json!({ "role": role, "parts": parts })
        })
        .collect();
    let mut cfg = serde_json::Map::new();
    if let Some(v) = p.temperature {
        cfg.insert("temperature".into(), json!(v));
    }
    if let Some(v) = p.top_p {
        cfg.insert("topP".into(), json!(v));
    }
    if let Some(v) = p.top_k {
        cfg.insert("topK".into(), json!(v));
    }
    if let Some(v) = p.max_tokens {
        cfg.insert("maxOutputTokens".into(), json!(v));
    }
    if !p.stop.is_empty() {
        cfg.insert("stopSequences".into(), json!(p.stop));
    }
    if let Some(v) = p.seed {
        cfg.insert("seed".into(), json!(v));
    }
    if let Some(v) = p.presence_penalty {
        cfg.insert("presencePenalty".into(), json!(v));
    }
    if let Some(v) = p.frequency_penalty {
        cfg.insert("frequencyPenalty".into(), json!(v));
    }
    let mut body = json!({ "contents": contents, "generationConfig": cfg });
    if !system.is_empty() {
        body["system_instruction"] = json!({ "parts": [{ "text": system.join("\n\n") }] });
    }
    body
}

pub(crate) fn chat_request(c: &Client, cfg: &ProviderConfig, req: &ChatRequest) -> RequestBuilder {
    let url = format!(
        "{}?alt=sse",
        api(
            cfg,
            &format!("models/{}:streamGenerateContent", bare(&req.model))
        )
    );
    request(c, cfg, Method::POST, url).json(&chat_body(req))
}

pub(crate) fn parse_line(line: &str) -> Result<Vec<Ev>> {
    let Some(data) = sse_data(line) else {
        return Ok(vec![]);
    };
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
    let text: String = v["candidates"][0]["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["thought"].as_bool() != Some(true))
        .filter_map(|p| p["text"].as_str())
        .collect();
    if !text.is_empty() {
        out.push(Ev::Token(text));
    }
    let u = &v["usageMetadata"];
    let (prompt, completion) = (
        u32_of(&u["promptTokenCount"]),
        u32_of(&u["candidatesTokenCount"]),
    );
    if prompt.is_some() || completion.is_some() {
        out.push(Ev::Usage {
            prompt,
            completion,
            tps: None,
        });
    }
    Ok(out)
}

pub(crate) fn parse_models(v: &Value, provider_id: &str) -> Vec<ModelInfo> {
    v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| {
            m["supportedGenerationMethods"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| x.as_str() == Some("generateContent")))
        })
        .filter_map(|m| {
            let id = bare(m["name"].as_str()?).to_string();
            Some(ModelInfo {
                name: m["displayName"].as_str().unwrap_or(&id).to_string(),
                id,
                provider_id: provider_id.to_string(),
                context_length: u32_of(&m["inputTokenLimit"]),
                supports_vision: None,
                size_bytes: None,
            })
        })
        .collect()
}

pub(crate) async fn list(c: &Client, cfg: &ProviderConfig) -> Result<Vec<ModelInfo>> {
    let v = get_json(c, cfg, format!("{}?pageSize=200", api(cfg, "models"))).await?;
    Ok(parse_models(&v, &cfg.id))
}

pub(crate) async fn embed(
    c: &Client,
    cfg: &ProviderConfig,
    model: &str,
    inputs: &[String],
) -> Result<Vec<Vec<f32>>> {
    let m = bare(model);
    let requests: Vec<Value> = inputs
        .iter()
        .map(|t| json!({ "model": format!("models/{m}"), "content": { "parts": [{ "text": t }] } }))
        .collect();
    let url = api(cfg, &format!("models/{m}:batchEmbedContents"));
    let v = post_json(
        c,
        cfg,
        url,
        &json!({ "requests": requests }),
        EMBED_REQUEST_TIMEOUT,
    )
    .await?;
    let arr = v["embeddings"]
        .as_array()
        .ok_or_else(|| Error::Other("unexpected embeddings response".into()))?;
    Ok(arr
        .iter()
        .map(|e| {
            e["values"]
                .as_array()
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
    fn body_maps_roles_system_and_images() {
        let mut u = ChatMessage::user("pic");
        u.images.push(ImageData {
            mime: "image/png".into(),
            base64: "QQ==".into(),
        });
        let req = ChatRequest {
            model: "models/gemini-x".into(),
            messages: vec![ChatMessage::system("sys"), u, ChatMessage::assistant("ok")],
            params: GenParams {
                max_tokens: Some(50),
                top_p: Some(0.8),
                ..Default::default()
            },
        };
        let b = chat_body(&req);
        assert_eq!(b["system_instruction"]["parts"][0]["text"], "sys");
        assert_eq!(b["contents"][0]["role"], "user");
        assert_eq!(
            b["contents"][0]["parts"][1]["inline_data"]["mime_type"],
            "image/png"
        );
        assert_eq!(b["contents"][1]["role"], "model");
        assert_eq!(b["generationConfig"]["maxOutputTokens"], 50);
        assert!((b["generationConfig"]["topP"].as_f64().unwrap() - 0.8).abs() < 1e-6);
    }

    #[test]
    fn parses_chunks_and_models() {
        let ev = parse_line(r#"data: {"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"},{"text":"hidden","thought":true}]}}],"usageMetadata":{"promptTokenCount":2,"candidatesTokenCount":3}}"#).unwrap();
        assert_eq!(ev[0], Ev::Token("ab".into()));
        assert_eq!(
            ev[1],
            Ev::Usage {
                prompt: Some(2),
                completion: Some(3),
                tps: None
            }
        );
        assert!(parse_line(r#"data: {"error":{"message":"quota"}}"#)
            .unwrap_err()
            .to_string()
            .contains("quota"));
        let m = parse_models(
            &json!({"models":[
              {"name":"models/g1","displayName":"G1","inputTokenLimit":1000,"supportedGenerationMethods":["generateContent"]},
              {"name":"models/emb","supportedGenerationMethods":["embedContent"]}]}),
            "g",
        );
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].id, "g1");
        assert_eq!(m[0].context_length, Some(1000));
    }
}
