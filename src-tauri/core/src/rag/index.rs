//! Document ingestion and bookkeeping (documents, chunks, embedding queue).

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::chunker::{self, ChunkOptions};
use super::loaders::{self, LoadedDoc, Page};
use super::{normalize_scope, now_ms};
use crate::vector::to_blob;
use crate::{Error, Result};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IngestOptions {
    pub chunk: ChunkOptions,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentRecord {
    pub id: String,
    pub scope: String,
    pub title: String,
    pub kind: String,
    pub source_path: Option<String>,
    pub sha256: String,
    pub bytes: u64,
    pub chunk_count: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A chunk that still needs an embedding for some model. `text` is what should be embedded.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingChunk {
    pub chunk_id: i64,
    pub text: String,
}

const DOC_COLS: &str = "id,scope,title,kind,source_path,sha256,bytes,chunk_count,created_at,updated_at";

fn doc_from_row(r: &Row) -> rusqlite::Result<DocumentRecord> {
    Ok(DocumentRecord {
        id: r.get(0)?,
        scope: r.get(1)?,
        title: r.get(2)?,
        kind: r.get(3)?,
        source_path: r.get(4)?,
        sha256: r.get(5)?,
        bytes: r.get::<_, i64>(6)? as u64,
        chunk_count: r.get::<_, i64>(7)? as u32,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

/// Loads a file from disk and indexes it. Same content in the same scope is a no-op; a changed
/// file at the same path replaces the old version.
pub fn ingest_path(conn: &Connection, path: &Path, scope: &str, opts: &IngestOptions) -> Result<DocumentRecord> {
    let doc = loaders::load(path)?;
    let canonical = std::fs::canonicalize(path).map(|p| p.to_string_lossy().into_owned()).ok();
    ingest_loaded(conn, &doc, canonical.as_deref(), scope, opts)
}

/// Indexes pasted text (not tied to a file).
pub fn ingest_text(conn: &Connection, title: &str, text: &str, scope: &str, opts: &IngestOptions) -> Result<DocumentRecord> {
    let title = title.trim();
    let doc = LoadedDoc {
        title: if title.is_empty() { "Pasted text".into() } else { title.chars().take(200).collect() },
        kind: "text".into(),
        mime: "text/plain".into(),
        pages: vec![Page { number: None, label: None, text: text.to_string() }],
        bytes: text.len() as u64,
        sha256: hex::encode(Sha256::digest(text.as_bytes())),
    };
    ingest_loaded(conn, &doc, None, scope, opts)
}

pub fn ingest_loaded(
    conn: &Connection,
    doc: &LoadedDoc,
    source_path: Option<&str>,
    scope: &str,
    opts: &IngestOptions,
) -> Result<DocumentRecord> {
    let scope = normalize_scope(scope)?;
    if let Some(existing) = conn
        .query_row(
            &format!("SELECT {DOC_COLS} FROM documents WHERE sha256=?1 AND scope=?2"),
            params![doc.sha256, scope],
            doc_from_row,
        )
        .optional()?
    {
        return Ok(existing);
    }
    let headings = matches!(doc.kind.as_str(), "markdown" | "docx");
    let chunks = chunker::chunk_pages(&doc.pages, opts.chunk, headings);
    if chunks.iter().all(|c| c.text.trim().is_empty()) {
        return Err(Error::Invalid("the document has no readable text".into()));
    }
    let full: String = doc.pages.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join("\n\n");
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();

    let tx = conn.unchecked_transaction()?;
    if let Some(p) = source_path {
        // A changed file at the same path replaces the old version.
        tx.execute("DELETE FROM documents WHERE source_path=?1 AND scope=?2", params![p, scope])?;
    }
    tx.execute(
        "INSERT INTO documents(id,scope,title,kind,source_path,sha256,bytes,chunk_count,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
        params![id, scope, doc.title, doc.kind, source_path, doc.sha256, doc.bytes as i64, chunks.len() as i64, now],
    )?;
    tx.execute("INSERT INTO document_text(document_id,text) VALUES(?1,?2)", params![id, full])?;
    {
        let mut ins = tx.prepare(
            "INSERT INTO chunks(document_id,ord,page,start_offset,heading,text,text_hash) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )?;
        for (i, c) in chunks.iter().enumerate() {
            let hash = hex::encode(Sha256::digest(c.text.as_bytes()));
            ins.execute(params![id, i as i64, c.page, c.start_offset as i64, c.heading, c.text, hash])?;
        }
    }
    tx.commit()?;
    get_document(conn, &id)
}

pub fn get_document(conn: &Connection, id: &str) -> Result<DocumentRecord> {
    conn.query_row(&format!("SELECT {DOC_COLS} FROM documents WHERE id=?1"), [id], doc_from_row)
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("document {id}")))
}

/// Lists documents; `scopes` empty means all scopes.
pub fn list_documents(conn: &Connection, scopes: &[String]) -> Result<Vec<DocumentRecord>> {
    let mut stmt = conn.prepare(&format!("SELECT {DOC_COLS} FROM documents ORDER BY updated_at DESC"))?;
    let all = stmt.query_map([], doc_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(if scopes.is_empty() { all } else { all.into_iter().filter(|d| scopes.contains(&d.scope)).collect() })
}

/// Removes the document, its chunks, search entries and vectors.
pub fn delete_document(conn: &Connection, id: &str) -> Result<()> {
    let n = conn.execute("DELETE FROM documents WHERE id=?1", [id])?;
    if n == 0 {
        return Err(Error::NotFound(format!("document {id}")));
    }
    Ok(())
}

pub fn full_text(conn: &Connection, document_id: &str) -> Result<String> {
    conn.query_row("SELECT text FROM document_text WHERE document_id=?1", [document_id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("document {document_id}")))
}

/// Chunks that have no vector for `model` yet, oldest first (for background embedding).
pub fn chunks_missing_embeddings(conn: &Connection, model: &str, limit: usize) -> Result<Vec<PendingChunk>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, c.text, d.title FROM chunks c JOIN documents d ON d.id=c.document_id
         WHERE NOT EXISTS (SELECT 1 FROM chunk_vectors v WHERE v.chunk_id=c.id AND v.model=?1)
         ORDER BY c.id LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![model, limit as i64], |r| {
        let text: String = r.get(1)?;
        let title: String = r.get(2)?;
        Ok(PendingChunk { chunk_id: r.get(0)?, text: chunker::embed_text(&title, &text) })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn set_chunk_embeddings(conn: &Connection, model: &str, items: &[(i64, Vec<f32>)]) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut n = 0;
    {
        let mut ins = tx.prepare("INSERT OR REPLACE INTO chunk_vectors(chunk_id,model,dim,vec) VALUES(?1,?2,?3,?4)")?;
        for (id, v) in items {
            if v.is_empty() {
                continue;
            }
            n += ins.execute(params![id, model, v.len() as i64, to_blob(v)])?;
        }
    }
    tx.commit()?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::test_conn;

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn ingest_dedupes_and_replaces() {
        let conn = test_conn();
        let o = IngestOptions::default();
        let a = ingest_text(&conn, "Notes", "Rust ownership rules.\n\nBorrowing is checked.", "global", &o).unwrap();
        let b = ingest_text(&conn, "Notes", "Rust ownership rules.\n\nBorrowing is checked.", "global", &o).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(count(&conn, "documents"), 1);
        // same text in another scope is a separate document
        let c = ingest_text(&conn, "Notes", "Rust ownership rules.\n\nBorrowing is checked.", "proj", &o).unwrap();
        assert_ne!(a.id, c.id);
        assert_eq!(list_documents(&conn, &["proj".into()]).unwrap().len(), 1);
        assert!(ingest_text(&conn, "x", "   \n ", "global", &o).is_err());
    }

    #[test]
    fn path_change_replaces_old_version_and_delete_cascades() {
        let conn = test_conn();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.md");
        std::fs::write(&p, "# T\nfirst version about apples").unwrap();
        let o = IngestOptions::default();
        let v1 = ingest_path(&conn, &p, "global", &o).unwrap();
        std::fs::write(&p, "# T\nsecond version about oranges").unwrap();
        let v2 = ingest_path(&conn, &p, "global", &o).unwrap();
        assert_ne!(v1.id, v2.id);
        assert_eq!(count(&conn, "documents"), 1);
        let apples: i64 =
            conn.query_row("SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'apples'", [], |r| r.get(0)).unwrap();
        assert_eq!(apples, 0, "old chunks must leave the search index");
        let pending = chunks_missing_embeddings(&conn, "m", 10).unwrap();
        assert_eq!(set_chunk_embeddings(&conn, "m", &[(pending[0].chunk_id, vec![1.0, 0.0])]).unwrap(), 1);
        assert!(chunks_missing_embeddings(&conn, "m", 10).unwrap().is_empty());
        delete_document(&conn, &v2.id).unwrap();
        assert_eq!(count(&conn, "chunks"), 0);
        assert_eq!(count(&conn, "chunk_vectors"), 0);
        assert_eq!(count(&conn, "document_text"), 0);
        assert!(delete_document(&conn, &v2.id).is_err());
    }
}
