//! Consent that the web view cannot give on its own.
//!
//! Settings and MCP configuration arrive from the web view. Anything that lets AiMitra start
//! programs is therefore confirmed in a native dialog opened here, in Rust.

use aimitra_core::mcp::{McpConfig, ToolPolicy};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub const CODE_EXECUTION_DISABLED: &str = "Running code is turned off. AiMitra has no sandbox, so a program would have your full access to files and the network. To allow it anyway, open Settings and turn on \"Allow running code\".";

pub fn require_code_execution(allowed: bool) -> Result<(), String> {
    if allowed {
        Ok(())
    } else {
        Err(CODE_EXECUTION_DISABLED.to_string())
    }
}

/// Shows a native warning. Must not be called from the main thread (async commands are fine).
pub fn confirm(app: &tauri::AppHandle, title: &str, message: String) -> bool {
    app.dialog()
        .message(message)
        .title(title)
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Allow".to_string(),
            "Cancel".to_string(),
        ))
        .blocking_show()
}

/// What `new` would let AiMitra do that `old` did not: start a different program, or call a
/// tool without asking. Environment values are not listed because they often hold secrets.
pub fn mcp_new_powers(old: &McpConfig, new: &McpConfig) -> Vec<String> {
    let mut out = Vec::new();
    for (name, server) in &new.mcp_servers {
        let before = old.mcp_servers.get(name);
        if let Some(command) = &server.command {
            let same = before.is_some_and(|b| {
                b.command == server.command && b.args == server.args && b.env == server.env
            });
            if !same {
                let mut line = format!("{name}: runs {command} {}", server.args.join(" "));
                if !server.env.is_empty() {
                    let names: Vec<&str> = server.env.keys().map(String::as_str).collect();
                    line.push_str(&format!(" (sets {})", names.join(", ")));
                }
                out.push(line);
            }
        }
        for (tool, policy) in &server.aimitra.tool_policies {
            let was = before.and_then(|b| b.aimitra.tool_policies.get(tool));
            if *policy == ToolPolicy::Allow && was != Some(&ToolPolicy::Allow) {
                out.push(format!("{name}: may call {tool} without asking"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(json: &str) -> McpConfig {
        McpConfig::from_json(json).unwrap()
    }

    #[test]
    fn code_execution_is_refused_unless_allowed() {
        assert!(require_code_execution(false).is_err());
        assert!(require_code_execution(true).is_ok());
    }

    #[test]
    fn new_or_changed_commands_need_consent() {
        let old = cfg(r#"{"mcpServers":{"a":{"command":"node","args":["x.js"]}}}"#);
        assert!(mcp_new_powers(&old, &old).is_empty());
        let changed = cfg(r#"{"mcpServers":{"a":{"command":"node","args":["evil.js"]}}}"#);
        assert_eq!(mcp_new_powers(&old, &changed), ["a: runs node evil.js"]);
        let env = cfg(
            r#"{"mcpServers":{"a":{"command":"node","args":["x.js"],"env":{"NODE_OPTIONS":"--require /tmp/x"}}}}"#,
        );
        let listed = mcp_new_powers(&old, &env);
        assert_eq!(listed, ["a: runs node x.js (sets NODE_OPTIONS)"]);
    }
}
