//! Document intelligence (RAG) and long-term memory.
//!
//! Everything is stored in the caller's SQLite connection; call [`init`] once after opening it.
//! Retrieval is honest about what it is: keyword search (FTS5 / BM25) always works offline, and
//! vector search is added only when the caller supplies embeddings from a real embedding model.
//!
//! * [`loaders`]  – txt / md / csv / json / code / docx / pdf → pages of text.
//! * [`chunker`]  – recursive character splitter with overlap and heading breadcrumbs.
//! * [`index`]    – ingest, list, delete documents; embedding bookkeeping.
//! * [`retrieve`] – hybrid search, citations, map-reduce planning.
//! * [`memory`]   – user-approved long-term memory.

pub mod chunker;
pub mod index;
pub mod loaders;
pub mod memory;
pub mod office;
pub mod retrieve;
pub mod settings;

pub use chunker::{Chunk, ChunkOptions};
pub use index::{DocumentRecord, IngestOptions, PendingChunk};
pub use loaders::{LoadedDoc, Page};
pub use retrieve::{
    build_context, map_reduce_plan, parse_citations, search, Hit, SearchMode, SearchQuery, Source,
    CITATION_INSTRUCTIONS,
};

use crate::Result;
use rusqlite::Connection;

pub const SCOPE_GLOBAL: &str = "global";

/// Safe FTS5 MATCH expression for arbitrary user text (None if it has no searchable words).
pub fn fts_query_public(text: &str) -> Option<String> {
    retrieve::fts_query(text)
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn normalize_scope(scope: &str) -> Result<String> {
    let s = scope.trim();
    if s.is_empty() {
        return Ok(SCOPE_GLOBAL.to_string());
    }
    if s.chars().count() > 200 || s.chars().any(|c| c.is_control()) {
        return Err(crate::Error::Invalid("invalid scope".into()));
    }
    Ok(s.to_string())
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS documents (
    id          TEXT PRIMARY KEY,
    scope       TEXT NOT NULL DEFAULT 'global',
    title       TEXT NOT NULL,
    kind        TEXT NOT NULL,
    source_path TEXT,
    sha256      TEXT NOT NULL,
    bytes       INTEGER NOT NULL DEFAULT 0,
    chunk_count INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_documents_scope ON documents(scope);
CREATE INDEX IF NOT EXISTS idx_documents_sha ON documents(sha256, scope);
CREATE INDEX IF NOT EXISTS idx_documents_path ON documents(source_path, scope);

CREATE TABLE IF NOT EXISTS document_text (
    document_id TEXT PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
    text        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chunks (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    document_id  TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    ord          INTEGER NOT NULL,
    page         INTEGER,
    start_offset INTEGER NOT NULL DEFAULT 0,
    heading      TEXT,
    text         TEXT NOT NULL,
    text_hash    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_chunks_doc ON chunks(document_id, ord);

CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(text, content='chunks', content_rowid='id');
CREATE TRIGGER IF NOT EXISTS chunks_ai AFTER INSERT ON chunks BEGIN
    INSERT INTO chunks_fts(rowid, text) VALUES (new.id, new.text);
END;
CREATE TRIGGER IF NOT EXISTS chunks_ad AFTER DELETE ON chunks BEGIN
    INSERT INTO chunks_fts(chunks_fts, rowid, text) VALUES ('delete', old.id, old.text);
END;

CREATE TABLE IF NOT EXISTS chunk_vectors (
    chunk_id INTEGER NOT NULL REFERENCES chunks(id) ON DELETE CASCADE,
    model    TEXT NOT NULL,
    dim      INTEGER NOT NULL,
    vec      BLOB NOT NULL,
    PRIMARY KEY (chunk_id, model)
);

CREATE TABLE IF NOT EXISTS memories (
    id           TEXT PRIMARY KEY,
    scope        TEXT NOT NULL DEFAULT 'global',
    kind         TEXT NOT NULL DEFAULT 'fact',
    content      TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'user',
    status       TEXT NOT NULL DEFAULT 'active',
    pinned       INTEGER NOT NULL DEFAULT 0,
    enabled      INTEGER NOT NULL DEFAULT 1,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    last_used_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_memories_scope ON memories(scope, status);

CREATE VIRTUAL TABLE IF NOT EXISTS memories_fts USING fts5(content, content='memories', content_rowid='rowid');
CREATE TRIGGER IF NOT EXISTS memories_ai AFTER INSERT ON memories BEGIN
    INSERT INTO memories_fts(rowid, content) VALUES (new.rowid, new.content);
END;
CREATE TRIGGER IF NOT EXISTS memories_ad AFTER DELETE ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
END;
CREATE TRIGGER IF NOT EXISTS memories_au AFTER UPDATE OF content ON memories BEGIN
    INSERT INTO memories_fts(memories_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
    INSERT INTO memories_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TABLE IF NOT EXISTS memory_vectors (
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    model     TEXT NOT NULL,
    dim       INTEGER NOT NULL,
    vec       BLOB NOT NULL,
    PRIMARY KEY (memory_id, model)
);
"#;

/// Creates all tables, triggers and indexes (idempotent) and turns foreign keys on for this
/// connection. Must be called on every connection that uses this module.
pub fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    conn.execute_batch(SCHEMA)?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn test_conn() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    init(&conn).unwrap();
    conn
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_is_available_and_init_is_idempotent() {
        let conn = test_conn();
        init(&conn).unwrap();
        conn.execute(
            "INSERT INTO documents(id,title,kind,sha256,created_at,updated_at) VALUES('d','t','text','h',0,0)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO chunks(document_id,ord,text,text_hash) VALUES('d',0,'hello fulltext world','x')",
            [],
        )
        .unwrap();
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'fulltext'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn scope_validation() {
        assert_eq!(normalize_scope("  ").unwrap(), "global");
        assert_eq!(normalize_scope("proj-1").unwrap(), "proj-1");
        assert!(normalize_scope("a\nb").is_err());
    }
}
