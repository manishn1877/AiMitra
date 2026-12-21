//! AiMitra core library. Everything here is plain Rust (no GUI), so it can be unit-tested quickly.
//!
//! * [`providers`] – Ollama / LM Studio / OpenAI-compatible / Anthropic / Gemini clients.
//! * [`store`]     – SQLite persistence: conversations (message tree), folders, personas, settings.
//! * [`rag`]       – document loading, chunking, hybrid (BM25 + vector) retrieval, citations.
//! * [`memory`]    – long-term, user-approved memory (inside `rag` module tree for shared search code).
//! * [`mcp`]       – Model Context Protocol client, tool permissions and execution log.
//! * [`secrets`]   – API-key storage (OS keychain where available).
//! * [`netguard`]  – SSRF-safe URL validation for agent web access.
//! * [`vector`]    – cosine similarity and rank fusion.

pub mod analysis;
pub mod error;
pub mod mcp;
pub mod netguard;
pub mod prompt;
pub mod providers;
pub mod rag;
pub mod secrets;
pub mod skills;
pub mod store;
pub mod tickets;
pub mod vector;

pub use error::{Error, Result};
