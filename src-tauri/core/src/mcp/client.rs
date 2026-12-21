//! One connected MCP server (either transport).

use std::time::Duration;

use serde_json::{json, Value};

use super::config::{ServerConfig, Transport};
use super::http::HttpConn;
use super::jsonrpc;
use super::stdio::StdioConn;
use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct RawTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub annotations: Value,
}

enum Conn {
    Stdio(StdioConn),
    Http(HttpConn),
}

pub struct Client {
    conn: Conn,
    timeout: Duration,
}

const MAX_PAGES: usize = 50;

impl Client {
    /// Starts the server / opens the session and completes the MCP handshake.
    pub async fn connect(cfg: &ServerConfig) -> Result<Client> {
        cfg.validate()?;
        let timeout = Duration::from_secs(cfg.aimitra.timeout_secs.clamp(1, 600));
        let conn = match cfg.transport()? {
            Transport::Stdio => Conn::Stdio(StdioConn::spawn(
                cfg.command.as_deref().unwrap_or_default(),
                &cfg.args,
                &cfg.env,
            )?),
            Transport::Http => Conn::Http(HttpConn::new(
                cfg.url.as_deref().unwrap_or_default(),
                &cfg.headers,
            )?),
        };
        let client = Client { conn, timeout };
        // The handshake gets the configured timeout but never less than 15 s (npx may download).
        let hs = client.timeout.max(Duration::from_secs(15));
        let init = client
            .raw_request("initialize", Some(jsonrpc::initialize_params()), hs)
            .await;
        if let Err(e) = init {
            let tail = client.stderr_tail();
            client.close().await;
            let extra = if tail.is_empty() {
                String::new()
            } else {
                format!(" (server said: {})", tail.join(" | "))
            };
            return Err(Error::Other(format!("{e}{extra}")));
        }
        client.notify("notifications/initialized", None).await?;
        Ok(client)
    }

    async fn raw_request(
        &self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value> {
        match &self.conn {
            Conn::Stdio(c) => c.request(method, params, timeout).await,
            Conn::Http(c) => c.request(method, params, timeout).await,
        }
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        match &self.conn {
            Conn::Stdio(c) => c.notify(method, params).await,
            Conn::Http(c) => c.notify(method, params).await,
        }
    }

    pub async fn request(&self, method: &str, params: Option<Value>) -> Result<Value> {
        self.raw_request(method, params, self.timeout).await
    }

    pub async fn ping(&self) -> Result<()> {
        self.request("ping", None).await.map(|_| ())
    }

    /// All tools, following `nextCursor` (with a loop guard).
    pub async fn list_tools(&self) -> Result<Vec<RawTool>> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..MAX_PAGES {
            let params = cursor.as_ref().map(|c| json!({ "cursor": c }));
            let res = self.request("tools/list", params).await?;
            for t in res
                .get("tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(name) = t.get("name").and_then(Value::as_str) else {
                    continue;
                };
                out.push(RawTool {
                    name: name.to_string(),
                    description: t
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    input_schema: t
                        .get("inputSchema")
                        .cloned()
                        .unwrap_or_else(|| json!({"type": "object"})),
                    annotations: t.get("annotations").cloned().unwrap_or(Value::Null),
                });
            }
            match res.get("nextCursor").and_then(Value::as_str) {
                Some(c) if !c.is_empty() && seen.insert(c.to_string()) => {
                    cursor = Some(c.to_string())
                }
                _ => break,
            }
        }
        Ok(out)
    }

    pub async fn call_tool(&self, name: &str, args: Value) -> Result<Value> {
        let args = if args.is_null() { json!({}) } else { args };
        self.request(
            "tools/call",
            Some(json!({ "name": name, "arguments": args })),
        )
        .await
    }

    pub fn is_alive(&self) -> bool {
        match &self.conn {
            Conn::Stdio(c) => c.is_alive(),
            Conn::Http(_) => true,
        }
    }

    pub fn stderr_tail(&self) -> Vec<String> {
        match &self.conn {
            Conn::Stdio(c) => c.stderr_tail(),
            Conn::Http(_) => vec![],
        }
    }

    pub async fn close(&self) {
        match &self.conn {
            Conn::Stdio(c) => c.close().await,
            Conn::Http(c) => c.close().await,
        }
    }
}
