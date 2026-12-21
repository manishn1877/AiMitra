//! Model Context Protocol (MCP) client.
//!
//! * [`McpConfig`] – the de-facto `{"mcpServers": {...}}` JSON (also accepts the AnythingLLM
//!   `"anythingllm"` options key as an alias for `"aimitra"`).
//! * [`McpManager`] – starts/stops servers (stdio or Streamable HTTP), discovers tools, enforces
//!   per-tool permissions through an [`Approver`], and records every call in a [`ToolLog`].
//! * Tool output is **data**: [`ToolResult::render_for_model`] wraps it in `<tool_result>` and a
//!   result can never grant itself (or any other tool) permission – approval is decided only
//!   by the policy and the [`Approver`] *before* a call is made.
//!
//! Not supported (clear errors, never silent): legacy HTTP+SSE transport (`"type": "sse"`),
//! MCP sampling / elicitation / roots (server→client requests are answered with -32601).

mod client;
pub(crate) mod config;
mod http;
mod jsonrpc;
mod log;
mod manager;
mod policy;
mod result;
mod stdio;

#[cfg(test)]
mod tests;

pub use client::{Client, RawTool};
pub use config::validate_name;
pub use config::{McpConfig, ServerConfig, ServerOptions, Transport};
pub use log::{redact_args, scrub as scrub_secrets, LogDecision, LogSink, ToolLog, ToolLogEntry};
pub use manager::{assign_qualified_names, McpManager, ServerState, ServerStatus, ToolInfo};
pub use policy::{
    classify, effective_policy, with_timeout, ApprovalDecision, ApprovalRequest, Approver,
    BoxFuture, FixedApprover, Risk, ToolPolicy,
};
pub use result::ToolResult;
pub use stdio::scrub_env;

use crate::Error;

pub(crate) fn disconnected() -> Error {
    Error::Other("MCP server disconnected".into())
}

pub(crate) fn timed_out(method: &str) -> Error {
    Error::Other(format!("MCP request '{method}' timed out"))
}
