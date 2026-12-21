//! SQLite persistence for AiMitra: conversations (a message *tree* so edits and regenerations
//! become branches), folders, personas, provider settings, and generic settings. RAG and
//! memory tables live in the same database file (see [`crate::rag`]).

mod convo;
mod misc;
#[cfg(test)]
mod tests;

use std::path::Path;

use parking_lot::Mutex;
use rusqlite::Connection;

pub use convo::*;
pub use misc::*;

use crate::Result;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS folders (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT REFERENCES folders(id) ON DELETE CASCADE,
    sort INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS conversations (
    id TEXT PRIMARY KEY, title TEXT NOT NULL,
    folder_id TEXT REFERENCES folders(id) ON DELETE SET NULL,
    pinned INTEGER NOT NULL DEFAULT 0, archived INTEGER NOT NULL DEFAULT 0,
    project_id TEXT, persona_id TEXT, model_ref TEXT,
    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
    current_message_id TEXT,
    summary TEXT, summary_upto TEXT,
    citations TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS idx_conv_updated ON conversations(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_conv_folder ON conversations(folder_id);
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    parent_id TEXT, role TEXT NOT NULL, content TEXT NOT NULL, model TEXT,
    created_at INTEGER NOT NULL, meta TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX IF NOT EXISTS idx_msg_conv ON messages(conversation_id, created_at);
CREATE INDEX IF NOT EXISTS idx_msg_parent ON messages(parent_id);
CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(content, content='messages', content_rowid='rowid');
CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts(rowid, content) VALUES (new.rowid, new.content);
END;
CREATE TRIGGER IF NOT EXISTS messages_ad AFTER DELETE ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
END;
CREATE TRIGGER IF NOT EXISTS messages_au AFTER UPDATE OF content ON messages BEGIN
    INSERT INTO messages_fts(messages_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
    INSERT INTO messages_fts(rowid, content) VALUES (new.rowid, new.content);
END;
CREATE TABLE IF NOT EXISTS personas (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
    system_prompt TEXT NOT NULL DEFAULT '', params TEXT NOT NULL DEFAULT '{}',
    model_ref TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS providers (
    id TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, base_url TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1, extra_headers TEXT NOT NULL DEFAULT '{}',
    sort INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS tool_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL, server TEXT NOT NULL, tool TEXT NOT NULL,
    args_preview TEXT NOT NULL, decision TEXT NOT NULL, ok INTEGER NOT NULL, duration_ms INTEGER NOT NULL,
    result_preview TEXT NOT NULL
);
"#;

pub struct Store {
    conn: Mutex<Connection>,
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Store {
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_memory() -> Result<Store> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store> {
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;",
        )
        .ok();
        conn.execute_batch(SCHEMA)?;
        crate::rag::init(&conn)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        Ok(Store {
            conn: Mutex::new(conn),
        })
    }

    /// Runs `f` with the connection (used for RAG / memory functions that take `&Connection`).
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        f(&self.conn.lock())
    }
}

impl crate::mcp::LogSink for Store {
    fn record(&self, e: &crate::mcp::ToolLogEntry) {
        let c = self.conn.lock();
        let _ = c.execute(
            "INSERT INTO tool_log(ts,server,tool,args_preview,decision,ok,duration_ms,result_preview) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            rusqlite::params![
                e.ts,
                e.server,
                e.tool,
                e.args_preview,
                serde_json::to_string(&e.decision).unwrap_or_default().trim_matches('"'),
                e.ok as i64,
                e.duration_ms as i64,
                e.result_preview
            ],
        );
        // keep the table bounded
        let _ = c.execute(
            "DELETE FROM tool_log WHERE id <= (SELECT max(id) FROM tool_log) - 5000",
            [],
        );
    }
}
