//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// Chat streaming
// ============================================================================

pub const CHAT_SYSTEM_PROMPT: &str =
    "You are AiMitra, a concise local coding assistant running on the user's own computer. \
Give correct, runnable code in fenced code blocks that start with the language name. \
When a task needs several files, put every file in its own code block and write the file name \
after the language on the opening fence, for example ```html index.html or ```python app.py. \
Keep explanations short unless the user asks for more detail.";

/// One message sent to the model. Only "user" and "assistant" roles are accepted from the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatTurn {
    pub role: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatResult {
    pub text: String,
    pub tokens: u32,
    pub generation_ms: u64,
    pub tokens_per_second: f32,
    pub stopped: bool,
}

#[derive(Debug, PartialEq)]
pub enum SseEvent {
    Token(String),
    Done,
    Ignore,
}

/// Parses one line of llama-server's OpenAI-style event stream. The second value is the
/// server's own tokens/second figure, which it sends with the last chunk.
pub fn parse_sse_line(line: &str) -> (SseEvent, Option<f32>) {
    let Some(data) = line.trim().strip_prefix("data:") else {
        return (SseEvent::Ignore, None);
    };
    let data = data.trim();
    if data == "[DONE]" {
        return (SseEvent::Done, None);
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        return (SseEvent::Ignore, None);
    };
    let tps = value["timings"]["predicted_per_second"]
        .as_f64()
        .map(|v| v as f32);
    let event = value["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(|text| SseEvent::Token(text.to_string()))
        .unwrap_or(SseEvent::Ignore);
    (event, tps)
}

/// Splits complete lines off the front of a byte buffer. Working on bytes (not text) means a
/// multi-byte character that is split across two network chunks is never corrupted.
pub fn drain_lines(buffer: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
        let raw: Vec<u8> = buffer.drain(..=pos).collect();
        lines.push(String::from_utf8_lossy(&raw).trim_end().to_string());
    }
    lines
}

/// Some chat templates reject two messages from the same role in a row (for example when an
/// earlier answer failed). Join them instead.
pub fn merge_consecutive_roles(messages: &[ChatTurn]) -> Vec<ChatTurn> {
    let mut merged: Vec<ChatTurn> = Vec::new();
    for message in messages {
        match merged.last_mut() {
            Some(last) if last.role == message.role => {
                last.content.push_str("\n\n");
                last.content.push_str(&message.content);
            }
            _ => merged.push(message.clone()),
        }
    }
    merged
}

/// Keeps the newest messages that fit in `budget_chars`. If the newest message alone is too
/// large it is cut (the question comes first, attached files last, so the question survives).
pub fn trim_history(messages: &[ChatTurn], budget_chars: usize) -> Vec<ChatTurn> {
    let mut kept: Vec<ChatTurn> = Vec::new();
    let mut used = 0_usize;
    for message in messages.iter().rev() {
        let len = message.content.chars().count();
        if kept.is_empty() && len > budget_chars {
            let head: String = message.content.chars().take(budget_chars).collect();
            kept.push(ChatTurn {
                role: message.role.clone(),
                content: format!("{head}\n[... cut to fit the model's context window]"),
            });
            break;
        }
        if used + len > budget_chars {
            break;
        }
        used += len;
        kept.push(message.clone());
    }
    kept.reverse();
    kept
}

/// Roughly 3 characters per token for code, leaving about a third of the window for the answer.
pub fn history_char_budget(context_tokens: u32) -> usize {
    if context_tokens == 0 {
        return 4000;
    }
    ((context_tokens as usize) * 3 * 65 / 100).max(1500)
}

/// The context window actually requested from llama-server. Small PCs get a smaller window,
/// because the KV cache grows with it.
pub fn effective_context(user_setting: u32, model_max: u32, low_ram_mode: bool) -> u32 {
    let mut context = user_setting.min(model_max);
    if context < 512 {
        context = 512;
    }
    if low_ram_mode {
        context = context.min(2048);
    }
    context
}

/// "Auto" (0) uses roughly the physical core count: llama.cpp is fastest when it does not
/// compete with hyper-threads, and the UI stays responsive.
pub fn resolve_threads(configured: u32) -> usize {
    if configured > 0 {
        return configured as usize;
    }
    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    if logical <= 2 {
        logical
    } else if logical >= 8 {
        logical / 2
    } else {
        logical - 1
    }
}

pub struct StreamOutcome {
    pub text: String,
    pub chunks: u32,
    pub server_tps: Option<f32>,
    pub stopped: bool,
}

#[derive(Debug)]
pub enum StreamError {
    /// Could not reach llama-server (it probably exited).
    Unreachable(String),
    /// llama-server answered with an error.
    Server(String),
}

/// Sends the request and forwards tokens to `on_token` until the model finishes or `stop` fires.
/// Dropping the response closes the connection, which makes llama-server stop generating.
pub async fn stream_chat_core(
    client: &Client,
    url: &str,
    payload: &serde_json::Value,
    stop: &Notify,
    mut on_token: impl FnMut(&str),
) -> Result<StreamOutcome, StreamError> {
    let response = client
        .post(url)
        .json(payload)
        .send()
        .await
        .map_err(|e| StreamError::Unreachable(e.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let body: String = body.chars().take(400).collect();
        return Err(StreamError::Server(format!("HTTP {status}: {body}")));
    }

    let mut stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut outcome = StreamOutcome {
        text: String::new(),
        chunks: 0,
        server_tps: None,
        stopped: false,
    };

    'read: loop {
        tokio::select! {
            _ = stop.notified() => {
                outcome.stopped = true;
                break 'read;
            }
            next = stream.next() => {
                let Some(chunk) = next else {
                    break 'read;
                };
                let chunk = chunk.map_err(|e| {
                    StreamError::Unreachable(format!("the connection to the model was lost: {e}"))
                })?;
                buffer.extend_from_slice(&chunk);
                for line in drain_lines(&mut buffer) {
                    let (event, tps) = parse_sse_line(&line);
                    if tps.is_some() {
                        outcome.server_tps = tps;
                    }
                    match event {
                        SseEvent::Token(token) => {
                            outcome.chunks += 1;
                            outcome.text.push_str(&token);
                            on_token(&token);
                        }
                        SseEvent::Done => break 'read,
                        SseEvent::Ignore => {}
                    }
                }
            }
        }
    }
    Ok(outcome)
}

/// Marks a reply as "in progress" so idle/minimize unloading leaves the model alone, and holds
/// the handle that the Stop button uses.
pub struct GenerationGuard {
    pub state: Arc<AppState>,
    pub stop: Arc<Notify>,
}

impl GenerationGuard {
    pub fn start(state: &Arc<AppState>) -> Result<(Self, Arc<Notify>), String> {
        let mut slot = state.generation.lock();
        if slot.is_some() {
            return Err("A reply is already being generated. Press Stop first.".to_string());
        }
        let stop = Arc::new(Notify::new());
        *slot = Some(stop.clone());
        drop(slot);
        state.active_generations.fetch_add(1, Ordering::SeqCst);
        Ok((
            Self {
                state: state.clone(),
                stop: stop.clone(),
            },
            stop,
        ))
    }
}

impl Drop for GenerationGuard {
    fn drop(&mut self) {
        self.state.active_generations.fetch_sub(1, Ordering::SeqCst);
        let mut slot = self.state.generation.lock();
        if slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.stop))
        {
            *slot = None;
        }
    }
}

/// Longest custom-instructions text that is used (characters).
const MAX_INSTRUCTIONS_CHARS: usize = 2000;

/// Adds the person's own instructions after the built-in system prompt. Empty text changes nothing.
pub fn compose_system_prompt(base: &str, extra: Option<&str>) -> String {
    let extra: String = extra
        .unwrap_or("")
        .trim()
        .chars()
        .take(MAX_INSTRUCTIONS_CHARS)
        .collect();
    if extra.is_empty() {
        base.to_string()
    } else {
        format!("{base}\n\nThe user's own instructions (follow them when they do not conflict with safety):\n{extra}")
    }
}

#[cfg(test)]
mod instruction_tests {
    use super::compose_system_prompt;

    #[test]
    fn empty_instructions_leave_the_prompt_alone() {
        assert_eq!(compose_system_prompt("base", None), "base");
        assert_eq!(compose_system_prompt("base", Some("   ")), "base");
    }

    #[test]
    fn instructions_are_appended_and_capped() {
        let out = compose_system_prompt("base", Some("Answer in Hindi."));
        assert!(out.starts_with("base"));
        assert!(out.ends_with("Answer in Hindi."));
        let long = "x".repeat(5000);
        let capped = compose_system_prompt("b", Some(&long));
        assert!(capped.chars().filter(|c| *c == 'x').count() == 2000);
    }
}

#[tauri::command]
pub async fn chat_stream(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    request_id: String,
    messages: Vec<ChatTurn>,
    instructions: Option<String>,
) -> Result<ChatResult, String> {
    let state_arc = state.inner().clone();

    let (model_loaded, context_tokens) = {
        let model_state = state_arc.model_state.lock();
        (
            model_state.current_model.is_some(),
            model_state.context_length,
        )
    };
    if !model_loaded {
        return Err(
            "No model is loaded. Pick a model from the list below the message box, or download one in Models."
                .to_string(),
        );
    }

    let cleaned: Vec<ChatTurn> = messages
        .into_iter()
        .filter(|m| (m.role == "user" || m.role == "assistant") && !m.content.trim().is_empty())
        .collect();
    if cleaned.is_empty() {
        return Err("There is no message to send.".to_string());
    }

    let settings = state_arc.settings.read().await.clone();
    let port = settings
        .port
        .checked_add(1)
        .ok_or("API port cannot be 65535 because llama-server uses the next port")?;

    let mut turns = vec![ChatTurn {
        role: "system".to_string(),
        content: compose_system_prompt(CHAT_SYSTEM_PROMPT, instructions.as_deref()),
    }];
    turns.extend(trim_history(
        &merge_consecutive_roles(&cleaned),
        history_char_budget(context_tokens),
    ));

    let payload = serde_json::json!({
        "messages": turns,
        "stream": true,
        "temperature": settings.temperature,
        "top_p": settings.top_p,
        "max_tokens": settings.max_tokens,
    });
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");

    let (_guard, stop) = GenerationGuard::start(&state_arc)?;
    *state_arc.last_model_activity.write().await = Instant::now();

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("Could not create the HTTP client: {e}"))?;

    let started = Instant::now();
    let mut last_touch = Instant::now();
    let touch_state = state_arc.clone();
    let token_app = app.clone();
    let token_request_id = request_id.clone();
    let outcome = stream_chat_core(&client, &url, &payload, &stop, |text: &str| {
        let _ = token_app.emit(
            "chat:token",
            serde_json::json!({ "requestId": token_request_id, "text": text }),
        );
        // Keep the idle timer fresh while tokens are flowing (at most once a second).
        if last_touch.elapsed() >= Duration::from_secs(1) {
            last_touch = Instant::now();
            if let Ok(mut activity) = touch_state.last_model_activity.try_write() {
                *activity = Instant::now();
            }
        }
    })
    .await;

    match outcome {
        Ok(outcome) => {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let tokens_per_second = outcome.server_tps.unwrap_or_else(|| {
                if elapsed_ms > 0 {
                    outcome.chunks as f32 / (elapsed_ms as f32 / 1000.0)
                } else {
                    0.0
                }
            });
            *state_arc.last_tokens_per_second.write().await = Some(tokens_per_second);
            *state_arc.last_model_activity.write().await = Instant::now();
            Ok(ChatResult {
                text: outcome.text,
                tokens: outcome.chunks,
                generation_ms: elapsed_ms,
                tokens_per_second,
                stopped: outcome.stopped,
            })
        }
        Err(StreamError::Server(detail)) => Err(format!(
            "The model could not answer ({detail}). If the conversation is very long, start a new chat."
        )),
        Err(StreamError::Unreachable(detail)) => {
            // llama-server is gone: do not keep showing a model that is not running.
            unload_model_internal(state_arc.clone()).await.ok();
            let _ = app.emit(
                "model:unloaded",
                serde_json::json!({ "reason": "crashed" }),
            );
            Err(format!(
                "The model server is not responding ({detail}). The model was unloaded; select it again to restart it."
            ))
        }
    }
}

#[tauri::command]
pub async fn stop_chat(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let current = state.generation.lock().clone();
    if let Some(stop) = current {
        stop.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub async fn get_active_model(state: State<'_, Arc<AppState>>) -> Result<Option<String>, String> {
    Ok(state.model_state.lock().current_model.clone())
}

// ============================================================================
// Attaching files to a message
// ============================================================================

pub const MAX_ATTACH_BYTES: u64 = 200_000;
pub const MAX_ATTACH_CHARS: usize = 60_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachedFile {
    pub name: String,
    pub content: String,
    pub truncated: bool,
    pub size_bytes: u64,
}

pub async fn read_text_file_internal(path: &Path) -> Result<AttachedFile, String> {
    use tokio::io::AsyncReadExt;

    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("Could not open the file: {e}"))?;
    if !metadata.is_file() {
        return Err("That is not a file.".to_string());
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("Could not open the file: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_ATTACH_BYTES)
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| format!("Could not read the file: {e}"))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("This looks like a binary file, so it cannot be attached.".to_string());
    }

    let mut content = String::from_utf8_lossy(&bytes).into_owned();
    let mut truncated = metadata.len() > MAX_ATTACH_BYTES;
    if content.chars().count() > MAX_ATTACH_CHARS {
        content = content.chars().take(MAX_ATTACH_CHARS).collect();
        truncated = true;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    Ok(AttachedFile {
        name,
        content,
        truncated,
        size_bytes: metadata.len(),
    })
}

/// Reads a text file the user picked in the native file dialog so it can be added to a message.
#[tauri::command]
pub async fn read_text_file(path: String) -> Result<AttachedFile, String> {
    read_text_file_internal(Path::new(&path)).await
}
