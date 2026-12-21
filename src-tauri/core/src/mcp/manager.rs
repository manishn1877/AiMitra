//! Owns all configured servers: lifecycle, tool discovery, permission checks, logging.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;

use super::client::{Client, RawTool};
use super::config::{McpConfig, Transport};
use super::log::{LogDecision, ToolLog};
use super::policy::{
    classify, effective_policy, ApprovalDecision, ApprovalRequest, Approver, Risk, ToolPolicy,
};
use super::result::ToolResult;
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", content = "message", rename_all = "snake_case")]
pub enum ServerState {
    Stopped,
    Starting,
    Connected,
    Error(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub name: String,
    pub transport: String,
    #[serde(flatten)]
    pub state: ServerState,
    pub tool_count: usize,
    pub last_error: Option<String>,
    pub stderr_tail: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    pub server: String,
    pub name: String,
    /// `{server}_{tool}` with unsafe characters replaced (what the model calls).
    pub qualified_name: String,
    pub description: String,
    pub input_schema: Value,
    /// false when suppressed in the server settings.
    pub enabled: bool,
    pub risk: Risk,
    pub policy: ToolPolicy,
}

#[derive(Default)]
struct Entry {
    client: Option<Arc<Client>>,
    state: Option<ServerState>,
    tools: Vec<RawTool>,
    last_error: Option<String>,
}

pub struct McpManager {
    config: Mutex<McpConfig>,
    entries: Mutex<BTreeMap<String, Entry>>,
    log: Arc<ToolLog>,
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Model-facing names for `(server, tool)` pairs; collisions get `_2`, `_3`, ... suffixes.
pub fn assign_qualified_names(pairs: &[(String, String)]) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    pairs
        .iter()
        .map(|(s, t)| {
            let base: String = sanitize(&format!("{s}_{t}")).chars().take(60).collect();
            let mut name = base.clone();
            let mut n = 2;
            while !used.insert(name.clone()) {
                name = format!("{base}_{n}");
                n += 1;
            }
            name
        })
        .collect()
}

impl McpManager {
    pub fn new(config: McpConfig, log: Arc<ToolLog>) -> Self {
        Self {
            config: Mutex::new(config),
            entries: Mutex::new(BTreeMap::new()),
            log,
        }
    }

    pub fn log(&self) -> &Arc<ToolLog> {
        &self.log
    }

    pub fn config(&self) -> McpConfig {
        self.config.lock().clone()
    }

    /// Replaces the configuration (validated). Servers that were removed are stopped.
    pub async fn set_config(&self, cfg: McpConfig) -> Result<()> {
        for (n, s) in &cfg.mcp_servers {
            super::config::validate_name(n)?;
            s.validate()?;
        }
        let removed: Vec<String> = {
            let old = self.config.lock();
            old.mcp_servers
                .keys()
                .filter(|k| !cfg.mcp_servers.contains_key(*k))
                .cloned()
                .collect()
        };
        *self.config.lock() = cfg;
        for n in removed {
            self.stop(&n).await;
            self.entries.lock().remove(&n);
        }
        Ok(())
    }

    pub async fn start(&self, name: &str) -> Result<()> {
        let cfg = self
            .config
            .lock()
            .mcp_servers
            .get(name)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("MCP server '{name}'")))?;
        self.stop(name).await;
        self.entries
            .lock()
            .entry(name.to_string())
            .or_default()
            .state = Some(ServerState::Starting);
        let outcome = async {
            let client = Client::connect(&cfg).await?;
            match client.list_tools().await {
                Ok(tools) => Ok((client, tools)),
                Err(e) => {
                    client.close().await;
                    Err(e)
                }
            }
        }
        .await;
        let mut entries = self.entries.lock();
        let e = entries.entry(name.to_string()).or_default();
        match outcome {
            Ok((client, tools)) => {
                e.client = Some(Arc::new(client));
                e.tools = tools;
                e.state = Some(ServerState::Connected);
                e.last_error = None;
                Ok(())
            }
            Err(err) => {
                e.state = Some(ServerState::Error(err.to_string()));
                e.last_error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub async fn stop(&self, name: &str) {
        let client = {
            let mut entries = self.entries.lock();
            entries.get_mut(name).and_then(|e| {
                e.state = Some(ServerState::Stopped);
                e.tools.clear();
                e.client.take()
            })
        };
        if let Some(c) = client {
            c.close().await;
        }
    }

    pub async fn restart(&self, name: &str) -> Result<()> {
        self.stop(name).await;
        self.start(name).await
    }

    /// Starts every server with `autoStart`; failures are recorded in the status, not returned.
    pub async fn start_all(&self) {
        let names: Vec<String> = self
            .config
            .lock()
            .mcp_servers
            .iter()
            .filter(|(_, s)| s.aimitra.auto_start)
            .map(|(n, _)| n.clone())
            .collect();
        for n in names {
            let _ = self.start(&n).await;
        }
    }

    pub async fn stop_all(&self) {
        let names: Vec<String> = self.entries.lock().keys().cloned().collect();
        for n in names {
            self.stop(&n).await;
        }
    }

    pub fn status(&self) -> Vec<ServerStatus> {
        let cfg = self.config.lock();
        let entries = self.entries.lock();
        cfg.mcp_servers
            .iter()
            .map(|(name, sc)| {
                let e = entries.get(name);
                let mut state = e
                    .and_then(|e| e.state.clone())
                    .unwrap_or(ServerState::Stopped);
                if let (ServerState::Connected, Some(c)) =
                    (&state, e.and_then(|e| e.client.as_ref()))
                {
                    if !c.is_alive() {
                        state = ServerState::Error("the server process exited".into());
                    }
                }
                ServerStatus {
                    name: name.clone(),
                    transport: match sc.transport() {
                        Ok(Transport::Stdio) => "stdio".into(),
                        Ok(Transport::Http) => "http".into(),
                        Err(_) => "invalid".into(),
                    },
                    tool_count: e.map_or(0, |e| e.tools.len()),
                    last_error: e.and_then(|e| e.last_error.clone()),
                    stderr_tail: e
                        .and_then(|e| e.client.as_ref())
                        .map(|c| c.stderr_tail())
                        .unwrap_or_default(),
                    state,
                }
            })
            .collect()
    }

    pub fn tools(&self) -> Vec<ToolInfo> {
        let cfg = self.config.lock();
        let entries = self.entries.lock();
        let mut raw: Vec<(String, &RawTool)> = Vec::new();
        for (server, e) in entries.iter() {
            if cfg.mcp_servers.contains_key(server) && e.state == Some(ServerState::Connected) {
                raw.extend(e.tools.iter().map(|t| (server.clone(), t)));
            }
        }
        let pairs: Vec<(String, String)> = raw
            .iter()
            .map(|(s, t)| (s.clone(), t.name.clone()))
            .collect();
        let names = assign_qualified_names(&pairs);
        raw.into_iter()
            .zip(names)
            .map(|((server, t), qualified_name)| {
                let opts = &cfg.mcp_servers[&server].aimitra;
                let risk = classify(&t.name, &t.annotations);
                ToolInfo {
                    enabled: !opts.suppressed_tools.contains(&t.name),
                    policy: effective_policy(
                        opts.tool_policies.get(&t.name).copied(),
                        risk,
                        &t.annotations,
                    ),
                    risk,
                    server,
                    name: t.name.clone(),
                    qualified_name,
                    description: t.description.clone(),
                    input_schema: t.input_schema.clone(),
                }
            })
            .collect()
    }

    pub fn set_tool_policy(
        &self,
        server: &str,
        tool: &str,
        policy: Option<ToolPolicy>,
    ) -> Result<()> {
        let mut cfg = self.config.lock();
        let s = cfg
            .mcp_servers
            .get_mut(server)
            .ok_or_else(|| Error::NotFound(format!("MCP server '{server}'")))?;
        match policy {
            Some(p) => s.aimitra.tool_policies.insert(tool.to_string(), p),
            None => s.aimitra.tool_policies.remove(tool),
        };
        Ok(())
    }

    pub fn set_tool_enabled(&self, server: &str, tool: &str, enabled: bool) -> Result<()> {
        let mut cfg = self.config.lock();
        let s = cfg
            .mcp_servers
            .get_mut(server)
            .ok_or_else(|| Error::NotFound(format!("MCP server '{server}'")))?;
        s.aimitra.suppressed_tools.retain(|t| t != tool);
        if !enabled {
            s.aimitra.suppressed_tools.push(tool.to_string());
        }
        Ok(())
    }

    /// Runs a tool after the permission check. A refusal returns `Ok` with `denied = true` and
    /// never contacts the server. Transport failures come back as an error result so the
    /// model can see them.
    pub async fn call_tool(
        &self,
        qualified: &str,
        args: Value,
        approver: &dyn Approver,
    ) -> Result<ToolResult> {
        let info = self
            .tools()
            .into_iter()
            .find(|t| t.qualified_name == qualified)
            .ok_or_else(|| Error::NotFound(format!("tool '{qualified}'")))?;
        let started = Instant::now();
        let log = |d: LogDecision, ok: bool, text: &str| {
            self.log.record(
                &info.server,
                &info.name,
                &args,
                d,
                ok,
                started.elapsed().as_millis() as u64,
                text,
            )
        };

        if !info.enabled {
            log(LogDecision::Suppressed, false, "tool is switched off");
            return Ok(ToolResult::denied(
                &info.server,
                &info.name,
                "This tool is switched off in the settings.",
            ));
        }
        let decision = match info.policy {
            ToolPolicy::Deny => {
                log(LogDecision::Denied, false, "denied by policy");
                return Ok(ToolResult::denied(
                    &info.server,
                    &info.name,
                    "This tool is blocked by your permission settings.",
                ));
            }
            ToolPolicy::Allow => LogDecision::Auto,
            ToolPolicy::Ask => {
                let req = ApprovalRequest {
                    server: info.server.clone(),
                    tool: info.name.clone(),
                    qualified_name: info.qualified_name.clone(),
                    description: info.description.clone(),
                    args: super::log::scrub(&args),
                    risk: info.risk,
                };
                match approver.approve(&req).await {
                    ApprovalDecision::AllowOnce => LogDecision::AllowOnce,
                    ApprovalDecision::AllowAlways => {
                        self.set_tool_policy(&info.server, &info.name, Some(ToolPolicy::Allow))?;
                        LogDecision::AllowAlways
                    }
                    ApprovalDecision::Deny => {
                        log(LogDecision::Denied, false, "denied by user");
                        return Ok(ToolResult::denied(
                            &info.server,
                            &info.name,
                            "The user declined to run this tool.",
                        ));
                    }
                    ApprovalDecision::Timeout => {
                        log(LogDecision::Timeout, false, "approval timed out");
                        return Ok(ToolResult::denied(
                            &info.server,
                            &info.name,
                            "No approval was given in time, so the tool was not run.",
                        ));
                    }
                }
            }
        };

        let client = self
            .entries
            .lock()
            .get(&info.server)
            .and_then(|e| e.client.clone());
        let Some(client) = client.filter(|c| c.is_alive()) else {
            self.mark_error(&info.server, "the server process exited");
            log(decision, false, "server not connected");
            return Ok(ToolResult {
                server: info.server,
                tool: info.name,
                text: "The tool server is not running.".into(),
                is_error: true,
                denied: false,
                raw: Value::Null,
            });
        };
        match client.call_tool(&info.name, args.clone()).await {
            Ok(raw) => {
                let r = ToolResult::from_call_result(&info.server, &info.name, &raw);
                self.log.record(
                    &info.server,
                    &info.name,
                    &args,
                    decision,
                    !r.is_error,
                    started.elapsed().as_millis() as u64,
                    &r.text,
                );
                Ok(r)
            }
            Err(e) => {
                if !client.is_alive() {
                    self.mark_error(&info.server, "the server process exited");
                }
                let msg = e.to_string();
                self.log.record(
                    &info.server,
                    &info.name,
                    &args,
                    decision,
                    false,
                    started.elapsed().as_millis() as u64,
                    &msg,
                );
                Ok(ToolResult {
                    server: info.server,
                    tool: info.name,
                    text: msg,
                    is_error: true,
                    denied: false,
                    raw: Value::Null,
                })
            }
        }
    }

    fn mark_error(&self, server: &str, msg: &str) {
        if let Some(e) = self.entries.lock().get_mut(server) {
            e.state = Some(ServerState::Error(msg.into()));
            e.last_error = Some(msg.into());
        }
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn qualified_names_sanitise_and_dedupe() {
        let p = |s: &str, t: &str| (s.to_string(), t.to_string());
        let n = assign_qualified_names(&[
            p("fs", "read file"),
            p("fs", "read_file"),
            p("a.b", "x"),
            p("fs", "read.file"),
        ]);
        assert_eq!(
            n,
            vec!["fs_read_file", "fs_read_file_2", "a_b_x", "fs_read_file_3"]
        );
        let long = assign_qualified_names(&[p(&"s".repeat(40), &"t".repeat(40))]);
        assert!(long[0].len() <= 60);
    }
}
