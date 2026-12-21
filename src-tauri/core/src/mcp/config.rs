//! MCP server configuration (`mcpServers` JSON) and validation.

use super::policy::ToolPolicy;
use crate::{Error, Result};
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

pub const MAX_NAME_LEN: usize = 40;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct McpConfig {
    #[serde(rename = "mcpServers", default, deserialize_with = "unique_map")]
    pub mcp_servers: BTreeMap<String, ServerConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ServerConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// `stdio`, `http`, `streamable` (alias of http) or `sse` (rejected: unsupported).
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Extra HTTP headers (e.g. `Authorization`). Treat as secret; never logged.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, alias = "anythingllm")]
    pub aimitra: ServerOptions,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ServerOptions {
    pub suppressed_tools: Vec<String>,
    pub timeout_secs: u64,
    pub auto_start: bool,
    /// Explicit per-tool policy by the server's own tool name.
    pub tool_policies: BTreeMap<String, ToolPolicy>,
}

impl Default for ServerOptions {
    fn default() -> Self {
        Self {
            suppressed_tools: vec![],
            timeout_secs: 60,
            auto_start: true,
            tool_policies: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Stdio,
    Http,
}

fn unique_map<'de, D>(d: D) -> std::result::Result<BTreeMap<String, ServerConfig>, D::Error>
where
    D: Deserializer<'de>,
{
    struct V;
    impl<'de> Visitor<'de> for V {
        type Value = BTreeMap<String, ServerConfig>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a map of MCP servers")
        }
        fn visit_map<A: MapAccess<'de>>(
            self,
            mut m: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((k, v)) = m.next_entry::<String, ServerConfig>()? {
                if out.insert(k.clone(), v).is_some() {
                    return Err(A::Error::custom(format!("duplicate server name '{k}'")));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(V)
}

pub fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !ok {
        return Err(Error::Invalid(format!(
            "invalid MCP server name '{name}': use 1-{MAX_NAME_LEN} letters, digits, '_' or '-'"
        )));
    }
    if name == "__proto__" || name == "constructor" || name == "prototype" {
        return Err(Error::Invalid(format!("reserved MCP server name '{name}'")));
    }
    Ok(())
}

/// We never use a shell, but a command with shell metacharacters is almost certainly a mistake
/// (e.g. a whole command line in `command`), so reject it with a helpful message.
fn validate_command(cmd: &str) -> Result<()> {
    if cmd.trim().is_empty() {
        return Err(Error::Invalid("MCP command is empty".into()));
    }
    if cmd.chars().any(|c| {
        matches!(
            c,
            ';' | '&' | '|' | '<' | '>' | '`' | '$' | '\n' | '\r' | '\0'
        )
    }) {
        return Err(Error::Invalid(
            "MCP command contains shell characters; put only the program in `command` and its arguments in `args`".into(),
        ));
    }
    Ok(())
}

impl ServerConfig {
    pub fn transport(&self) -> Result<Transport> {
        let kind = self.kind.as_deref().map(|k| k.to_ascii_lowercase());
        match (kind.as_deref(), self.command.is_some(), self.url.is_some()) {
            (_, true, true) => Err(Error::Invalid("set either `command` (stdio) or `url` (http), not both".into())),
            (Some("sse"), _, _) => Err(Error::Invalid(
                "the legacy HTTP+SSE transport (type \"sse\") is not supported; use a Streamable HTTP endpoint (type \"http\")".into(),
            )),
            (Some("stdio") | None, true, false) => Ok(Transport::Stdio),
            (Some("http") | Some("streamable") | Some("streamable-http") | Some("streamablehttp") | None, false, true) => Ok(Transport::Http),
            (Some("stdio"), false, _) => Err(Error::Invalid("type \"stdio\" needs `command`".into())),
            (Some("http") | Some("streamable") | Some("streamable-http") | Some("streamablehttp"), _, false) => {
                Err(Error::Invalid("type \"http\" needs `url`".into()))
            }
            (Some(other), _, _) if !matches!(other, "stdio" | "http" | "streamable" | "streamable-http" | "streamablehttp") => {
                Err(Error::Invalid(format!("unknown MCP transport type '{other}'")))
            }
            _ => Err(Error::Invalid("an MCP server needs `command` (stdio) or `url` (http)".into())),
        }
    }

    pub fn validate(&self) -> Result<()> {
        match self.transport()? {
            Transport::Stdio => validate_command(self.command.as_deref().unwrap_or_default())?,
            Transport::Http => {
                let raw = self.url.as_deref().unwrap_or_default();
                let u = url::Url::parse(raw)
                    .map_err(|e| Error::Invalid(format!("invalid MCP url: {e}")))?;
                if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
                    return Err(Error::Invalid("MCP url must be http:// or https://".into()));
                }
            }
        }
        if self.aimitra.timeout_secs == 0 || self.aimitra.timeout_secs > 3600 {
            return Err(Error::Invalid(
                "timeoutSecs must be between 1 and 3600".into(),
            ));
        }
        Ok(())
    }
}

impl McpConfig {
    pub fn validate(&self) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for (name, cfg) in &self.mcp_servers {
            validate_name(name)?;
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(Error::Invalid(format!(
                    "duplicate MCP server name '{name}' (names are case-insensitive)"
                )));
            }
            cfg.validate()
                .map_err(|e| Error::Invalid(format!("server '{name}': {e}")))?;
        }
        Ok(())
    }

    pub fn from_json(s: &str) -> Result<Self> {
        let cfg: McpConfig = serde_json::from_str(s)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_config_and_alias() {
        let cfg = McpConfig::from_json(
            r#"{"mcpServers":{
              "fs":{"command":"npx","args":["-y","x"],"env":{"A":"b"},"anythingllm":{"suppressedTools":["rm"],"timeoutSecs":5}},
              "web":{"url":"https://example.com/mcp","type":"streamable","aimitra":{"autoStart":false}}}}"#,
        )
        .unwrap();
        assert_eq!(cfg.mcp_servers["fs"].aimitra.suppressed_tools, vec!["rm"]);
        assert_eq!(cfg.mcp_servers["fs"].aimitra.timeout_secs, 5);
        assert!(!cfg.mcp_servers["web"].aimitra.auto_start);
        assert_eq!(cfg.mcp_servers["web"].transport().unwrap(), Transport::Http);
        assert!(cfg.to_json().contains("\"aimitra\""));
    }

    #[test]
    fn empty_config_ok() {
        assert!(McpConfig::from_json("{}").unwrap().mcp_servers.is_empty());
    }

    #[test]
    fn rejects_bad_names() {
        for bad in ["", "has space", "__proto__", "a/b", &"x".repeat(41)] {
            let json = serde_json::json!({"mcpServers": {bad: {"command": "node"}}}).to_string();
            assert!(
                McpConfig::from_json(&json).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_duplicate_names() {
        assert!(McpConfig::from_json(
            r#"{"mcpServers":{"a":{"command":"x"},"a":{"command":"y"}}}"#
        )
        .is_err());
        assert!(McpConfig::from_json(
            r#"{"mcpServers":{"a":{"command":"x"},"A":{"command":"y"}}}"#
        )
        .is_err());
    }

    #[test]
    fn rejects_shell_metacharacters_and_bad_urls() {
        assert!(
            McpConfig::from_json(r#"{"mcpServers":{"a":{"command":"node x.js; rm -rf /"}}}"#)
                .is_err()
        );
        assert!(McpConfig::from_json(r#"{"mcpServers":{"a":{"command":"a | b"}}}"#).is_err());
        assert!(
            McpConfig::from_json(r#"{"mcpServers":{"a":{"url":"file:///etc/passwd"}}}"#).is_err()
        );
        assert!(
            McpConfig::from_json(r#"{"mcpServers":{"a":{"url":"javascript:alert(1)"}}}"#).is_err()
        );
        // Windows-style paths with spaces/parentheses are fine because no shell is used.
        assert!(McpConfig::from_json(
            r#"{"mcpServers":{"a":{"command":"C:\\Program Files (x86)\\n\\node.exe"}}}"#
        )
        .is_ok());
    }

    #[test]
    fn transport_rules() {
        let e = |j: &str| McpConfig::from_json(j).unwrap_err().to_string();
        assert!(e(r#"{"mcpServers":{"a":{"command":"x","url":"http://h"}}}"#).contains("not both"));
        assert!(
            e(r#"{"mcpServers":{"a":{"url":"http://h","type":"sse"}}}"#).contains("not supported")
        );
        assert!(e(r#"{"mcpServers":{"a":{"type":"stdio"}}}"#).contains("needs `command`"));
        assert!(e(r#"{"mcpServers":{"a":{"type":"http"}}}"#).contains("needs `url`"));
        assert!(e(r#"{"mcpServers":{"a":{}}}"#).contains("needs `command`"));
        assert!(
            e(r#"{"mcpServers":{"a":{"command":"x","type":"carrier-pigeon"}}}"#)
                .contains("unknown")
        );
        assert!(
            e(r#"{"mcpServers":{"a":{"command":"x","aimitra":{"timeoutSecs":0}}}}"#)
                .contains("timeoutSecs")
        );
    }
}
