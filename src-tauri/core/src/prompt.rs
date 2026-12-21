//! Prompt assembly: system prompt + persona + memory + document context + summary + history,
//! trimmed to the model's budget. Pure functions, so the behaviour is fully unit-tested.

use serde_json::Value;

use crate::providers::{ChatMessage, ImageData, Role};
use crate::store::Message;

pub const DEFAULT_SYSTEM_PROMPT: &str = "You are AiMitra, a helpful, honest and concise AI assistant running on the user's own computer. \
Use Markdown. Put code in fenced blocks that start with the language name. \
If you are unsure, say so instead of guessing.";

pub struct PromptInputs<'a> {
    /// Persona system prompt; replaces [`DEFAULT_SYSTEM_PROMPT`] when non-empty.
    pub persona_prompt: Option<&'a str>,
    /// The user's global custom instructions (always appended).
    pub custom_instructions: Option<&'a str>,
    /// `<memory_context>` block (may be empty).
    pub memory_block: &'a str,
    /// `<context>` block from document retrieval (None = no documents in play).
    pub doc_context: Option<&'a str>,
    /// Compacted summary of earlier turns.
    pub summary: Option<&'a str>,
    /// Current branch, oldest first, ending with the user message to answer.
    pub history: &'a [Message],
    /// Total character budget for the whole prompt.
    pub char_budget: usize,
    /// Local date/time string for `{{datetime}}` variables.
    pub now: &'a str,
}

/// Replaces `{{date}}`, `{{time}}`, `{{datetime}}` in system prompts.
pub fn expand_variables(text: &str, now: &str) -> String {
    let (date, time) = now.split_once(' ').unwrap_or((now, ""));
    text.replace("{{datetime}}", now)
        .replace("{{date}}", date)
        .replace("{{time}}", time)
}

fn attachments_text(meta: &Value) -> String {
    let mut out = String::new();
    for a in meta
        .get("attachments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("file");
        let text = a.get("text").and_then(Value::as_str).unwrap_or("");
        if !text.is_empty() {
            out.push_str(&format!("\n\n[Attached file: {name}]\n```\n{text}\n```"));
        }
    }
    out
}

fn images_of(meta: &Value) -> Vec<ImageData> {
    meta.get("images")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some(ImageData {
                mime: i.get("mime")?.as_str()?.to_string(),
                base64: i.get("base64")?.as_str()?.to_string(),
            })
        })
        .collect()
}

fn to_chat(m: &Message) -> Option<ChatMessage> {
    let role = match m.role.as_str() {
        "user" => Role::User,
        "assistant" => Role::Assistant,
        _ => return None,
    };
    let mut content = m.content.clone();
    if role == Role::User {
        content.push_str(&attachments_text(&m.meta));
    }
    Some(ChatMessage {
        role,
        content,
        images: if role == Role::User {
            images_of(&m.meta)
        } else {
            vec![]
        },
    })
}

pub fn system_prompt(i: &PromptInputs) -> String {
    let base = i
        .persona_prompt
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or(DEFAULT_SYSTEM_PROMPT);
    let mut s = expand_variables(base, i.now);
    if let Some(c) = i
        .custom_instructions
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        s.push_str("\n\nThe user's standing instructions:\n");
        s.push_str(&expand_variables(c, i.now));
    }
    if !i.memory_block.is_empty() {
        s.push_str("\n\n");
        s.push_str(i.memory_block);
    }
    if let Some(ctx) = i.doc_context {
        s.push_str("\n\n");
        s.push_str(crate::rag::CITATION_INSTRUCTIONS);
        s.push('\n');
        s.push_str(ctx);
    }
    if let Some(sum) = i.summary.map(str::trim).filter(|x| !x.is_empty()) {
        s.push_str("\n\n<conversation_summary>\n");
        s.push_str(sum);
        s.push_str("\n</conversation_summary>");
    }
    s
}

/// System message + trimmed history. Whole turns are dropped oldest-first and the history always
/// starts with a user message; the system prompt and the final user message are never dropped
/// (an oversized last message is cut instead, keeping its beginning).
pub fn build_messages(i: &PromptInputs) -> Vec<ChatMessage> {
    let system = system_prompt(i);
    let mut msgs: Vec<ChatMessage> = i.history.iter().filter_map(to_chat).collect();
    // merge consecutive same-role messages (failed replies leave user,user sequences)
    let mut merged: Vec<ChatMessage> = Vec::new();
    for m in msgs.drain(..) {
        match merged.last_mut() {
            Some(l) if l.role == m.role => {
                l.content.push_str("\n\n");
                l.content.push_str(&m.content);
                l.images.extend(m.images);
            }
            _ => merged.push(m),
        }
    }
    let sys_len = system.chars().count();
    let mut budget = i.char_budget.saturating_sub(sys_len).max(500);
    let mut kept: Vec<ChatMessage> = Vec::new();
    for (n, m) in merged.into_iter().rev().enumerate() {
        let len = m.content.chars().count();
        if n == 0 && len > budget {
            let head: String = m.content.chars().take(budget).collect();
            kept.push(ChatMessage {
                content: format!("{head}\n[... cut to fit the model's context window]"),
                ..m
            });
            budget = 0;
            continue;
        }
        if len > budget {
            break;
        }
        budget -= len;
        kept.push(m);
    }
    kept.reverse();
    while kept.len() > 1 && kept[0].role != Role::User {
        kept.remove(0);
    }
    let mut out = vec![ChatMessage::system(system)];
    out.extend(kept);
    out
}

/// Roughly 3 characters per token for mixed text/code, keeping about a third for the answer.
pub fn char_budget_for_context(context_tokens: u32) -> usize {
    if context_tokens == 0 {
        return 12_000;
    }
    ((context_tokens as usize) * 3 * 65 / 100).max(1500)
}

/// Messages after the compaction watermark (if the watermark is on this branch).
pub fn after_watermark<'a>(path: &'a [Message], upto: Option<&str>) -> &'a [Message] {
    match upto.and_then(|u| path.iter().position(|m| m.id == u)) {
        Some(pos) => &path[pos + 1..],
        None => path,
    }
}

/// Prompt asking the model to compact `transcript` (older turns) into a summary.
pub fn summary_request(previous_summary: Option<&str>, transcript: &str) -> Vec<ChatMessage> {
    let prev = previous_summary
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("Existing summary:\n{p}\n\n"))
        .unwrap_or_default();
    vec![
        ChatMessage::system("You compress conversations. Write a faithful, compact summary that preserves decisions, facts, names, code identifiers, open questions and the user's preferences. No preamble."),
        ChatMessage::user(format!("{prev}New conversation turns to fold in:\n{transcript}\n\nWrite the updated summary.")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(id: &str, role: &str, content: &str) -> Message {
        Message {
            id: id.into(),
            conversation_id: "c".into(),
            parent_id: None,
            role: role.into(),
            content: content.into(),
            model: None,
            created_at: 0,
            meta: json!({}),
        }
    }
    fn inputs<'a>(h: &'a [Message]) -> PromptInputs<'a> {
        PromptInputs {
            persona_prompt: None,
            custom_instructions: None,
            memory_block: "",
            doc_context: None,
            summary: None,
            history: h,
            char_budget: 100_000,
            now: "2026-12-19 10:30",
        }
    }

    #[test]
    fn system_prompt_layers_in_order() {
        let h = [msg("1", "user", "hi")];
        let mut i = inputs(&h);
        i.persona_prompt = Some("You are a pirate. Today is {{date}}.");
        i.custom_instructions = Some("Answer in {{time}} words or fewer");
        i.memory_block = "<memory_context>\n- [fact] x\n</memory_context>";
        i.doc_context = Some("<context>\n<source id=\"1\"></source>\n</context>");
        i.summary = Some("earlier stuff");
        let s = system_prompt(&i);
        assert!(s.starts_with("You are a pirate. Today is 2026-12-19."));
        let pos = |needle: &str| s.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
        assert!(pos("standing instructions") < pos("<memory_context>"));
        assert!(pos("<memory_context>") < pos("<context>"));
        assert!(pos("<context>") < pos("<conversation_summary>"));
        assert!(s.contains("10:30 words"));
        assert!(!s.contains(DEFAULT_SYSTEM_PROMPT));
        i.persona_prompt = Some("   ");
        assert!(system_prompt(&i).starts_with(DEFAULT_SYSTEM_PROMPT));
    }

    #[test]
    fn attachments_and_images_ride_on_user_messages() {
        let mut m = msg("1", "user", "summarise");
        m.meta = json!({"attachments":[{"name":"a.py","text":"print(1)"}], "images":[{"mime":"image/png","base64":"QQ=="}]});
        let out = build_messages(&inputs(std::slice::from_ref(&m)));
        assert_eq!(out.len(), 2);
        assert!(
            out[1].content.contains("[Attached file: a.py]") && out[1].content.contains("print(1)")
        );
        assert_eq!(out[1].images.len(), 1);
    }

    #[test]
    fn trims_oldest_whole_turns_and_starts_with_user() {
        let h = vec![
            msg("1", "user", &"a".repeat(400)),
            msg("2", "assistant", &"b".repeat(400)),
            msg("3", "user", &"c".repeat(400)),
            msg("4", "assistant", &"d".repeat(400)),
            msg("5", "user", "final question"),
        ];
        let mut i = inputs(&h);
        i.char_budget = DEFAULT_SYSTEM_PROMPT.len() + 950;
        let out = build_messages(&i);
        assert_eq!(out[0].role, Role::System);
        assert_eq!(out[1].role, Role::User, "never starts mid-exchange");
        assert!(out.last().unwrap().content == "final question");
        assert!(out.len() < 6, "something was dropped");
        assert!(!out.iter().any(|m| m.content.starts_with('a')));
    }

    #[test]
    fn oversized_last_message_is_cut_not_dropped() {
        let h = vec![msg("1", "user", &"x".repeat(50_000))];
        let mut i = inputs(&h);
        i.char_budget = 2_000;
        let out = build_messages(&i);
        assert_eq!(out.len(), 2);
        assert!(out[1].content.contains("cut to fit") && out[1].content.len() < 3_000);
    }

    #[test]
    fn consecutive_roles_are_merged_and_tool_roles_skipped() {
        let h = vec![
            msg("1", "user", "first"),
            msg("2", "tool", "ignored"),
            msg("3", "user", "second"),
        ];
        let out = build_messages(&inputs(&h));
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].content, "first\n\nsecond");
    }

    #[test]
    fn watermark_and_budget_helpers() {
        let h = vec![
            msg("1", "user", "a"),
            msg("2", "assistant", "b"),
            msg("3", "user", "c"),
        ];
        assert_eq!(after_watermark(&h, Some("2")).len(), 1);
        assert_eq!(
            after_watermark(&h, Some("zzz")).len(),
            3,
            "unknown watermark (other branch) is ignored"
        );
        assert_eq!(after_watermark(&h, None).len(), 3);
        assert_eq!(char_budget_for_context(4096), 4096 * 3 * 65 / 100);
        assert_eq!(char_budget_for_context(0), 12_000);
        let r = summary_request(Some("old"), "U: hi");
        assert!(r[1].content.contains("Existing summary:\nold"));
    }
}
