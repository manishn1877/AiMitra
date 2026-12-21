//! Streamable HTTP transport: JSON-RPC over POST; responses are JSON or an SSE stream.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::StreamExt;
use parking_lot::Mutex;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, CONTENT_TYPE};
use serde_json::Value;

use super::jsonrpc::{self, Incoming};
use super::timed_out;
use crate::{Error, Result};

pub(crate) struct HttpConn {
    client: reqwest::Client,
    url: String,
    headers: HeaderMap,
    session: Mutex<Option<String>>,
    next_id: AtomicU64,
}

impl HttpConn {
    pub fn new(url: &str, headers: &BTreeMap<String, String>) -> Result<Self> {
        let mut map = HeaderMap::new();
        for (k, v) in headers {
            let name = HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| Error::Invalid(format!("bad header name '{k}'")))?;
            let mut val = HeaderValue::from_str(v)
                .map_err(|_| Error::Invalid(format!("bad value for header '{k}'")))?;
            val.set_sensitive(true);
            map.insert(name, val);
        }
        Ok(Self {
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .build()
                .map_err(Error::from)?,
            url: url.to_string(),
            headers: map,
            session: Mutex::new(None),
            next_id: AtomicU64::new(1),
        })
    }

    async fn post(&self, body: &Value) -> Result<reqwest::Response> {
        let mut rb = self
            .client
            .post(&self.url)
            .headers(self.headers.clone())
            .header(ACCEPT, "application/json, text/event-stream")
            .header(CONTENT_TYPE, "application/json")
            .json(body);
        if let Some(s) = self.session.lock().clone() {
            rb = rb.header("Mcp-Session-Id", s);
        }
        let resp = rb.send().await?;
        if let Some(s) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.lock() = Some(s.to_string());
        }
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(Error::Other(format!(
                "MCP HTTP {}: {}",
                status.as_u16(),
                super::log::truncate(&body, 300)
            )));
        }
        Ok(resp)
    }

    async fn read_response(resp: reqwest::Response, id: u64) -> Result<Value> {
        let is_sse = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("text/event-stream"));
        if !is_sse {
            let v: Value = resp
                .json()
                .await
                .map_err(|e| Error::Other(format!("bad MCP response: {}", e.without_url())))?;
            return match jsonrpc::classify(&v) {
                Incoming::Response { outcome, .. } => outcome,
                _ => Err(Error::Other("unexpected MCP response".into())),
            };
        }
        let mut stream = resp.bytes_stream();
        let (mut buf, mut data): (Vec<u8>, String) = (Vec::new(), String::new());
        while let Some(chunk) = stream.next().await {
            buf.extend_from_slice(&chunk.map_err(Error::from)?);
            while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                let raw: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&raw).trim_end().to_string();
                if line.is_empty() {
                    if let Ok(v) = serde_json::from_str::<Value>(&data) {
                        if let Incoming::Response { id: rid, outcome } = jsonrpc::classify(&v) {
                            if rid.as_u64() == Some(id) {
                                return outcome;
                            }
                        }
                    }
                    data.clear();
                } else if let Some(d) = line.strip_prefix("data:") {
                    if !data.is_empty() {
                        data.push('\n');
                    }
                    data.push_str(d.trim_start());
                }
            }
        }
        Err(Error::Other("MCP stream ended without a response".into()))
    }

    pub async fn request(
        &self,
        method: &str,
        params: Option<Value>,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let body = jsonrpc::request(id, method, params);
        let work = async {
            let resp = self.post(&body).await?;
            Self::read_response(resp, id).await
        };
        tokio::time::timeout(timeout, work)
            .await
            .unwrap_or_else(|_| Err(timed_out(method)))
    }

    pub async fn notify(&self, method: &str, params: Option<Value>) -> Result<()> {
        self.post(&jsonrpc::notification(method, params))
            .await
            .map(|_| ())
    }

    pub async fn close(&self) {
        let session = self.session.lock().take();
        if let Some(s) = session {
            let _ = self
                .client
                .delete(&self.url)
                .headers(self.headers.clone())
                .header("Mcp-Session-Id", s)
                .send()
                .await;
        }
    }
}
