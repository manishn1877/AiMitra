//! Document ingestion and bookkeeping (documents, chunks, embedding queue).

use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::chunker::{self, ChunkOptions};
use super::loaders::{self, LoadedDoc, Page};
use super::settings;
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

const DOC_COLS: &str =
    "id,scope,title,kind,source_path,sha256,bytes,chunk_count,created_at,updated_at";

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
pub fn ingest_path(
    conn: &Connection,
    path: &Path,
    scope: &str,
    opts: &IngestOptions,
) -> Result<DocumentRecord> {
    let doc = loaders::load(path)?;
    let canonical = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .ok();
    ingest_loaded(conn, &doc, canonical.as_deref(), scope, opts)
}

/// What indexing a folder did. Failures are listed, never silently dropped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderReport {
    pub indexed: Vec<DocumentRecord>,
    /// (relative path, reason) for files that could not be indexed.
    pub failed: Vec<(String, String)>,
    /// Files skipped because of their type or location (not an error).
    pub skipped: u32,
    /// The walk stopped at the file limit; more files remain.
    pub truncated: bool,
}

pub const MAX_FOLDER_FILES: usize = 500;
const MAX_DEPTH: usize = 8;

/// Indexes the supported files under `root`. Symbolic links are never followed, hidden and
/// ignored folders are skipped, and at most [`MAX_FOLDER_FILES`] files are read per call.
pub fn ingest_folder(
    conn: &Connection,
    root: &Path,
    scope: &str,
    cfg: &settings::RagSettings,
) -> Result<FolderReport> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| Error::Invalid(format!("cannot open the folder: {e}")))?;
    if !root.is_dir() {
        return Err(Error::Invalid("not a folder".into()));
    }
    let opts = IngestOptions { chunk: cfg.chunk() };
    let mut report = FolderReport::default();
    let mut stack = vec![(root.clone(), 0usize)];
    let mut seen = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            report
                .failed
                .push((rel(&root, &dir), "cannot read this folder".into()));
            continue;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                report.skipped += 1;
            } else if meta.is_dir() {
                if depth + 1 > MAX_DEPTH || cfg.is_ignored_dir(&name) {
                    report.skipped += 1;
                } else {
                    stack.push((path, depth + 1));
                }
            } else if meta.is_file() {
                if !loaders::is_indexable(&name) {
                    report.skipped += 1;
                    continue;
                }
                if seen >= MAX_FOLDER_FILES {
                    report.truncated = true;
                    return Ok(report);
                }
                seen += 1;
                match loaders::load_with(&path, cfg.max_bytes()).and_then(|d| {
                    ingest_loaded(conn, &d, Some(&path.to_string_lossy()), scope, &opts)
                }) {
                    Ok(d) => report.indexed.push(d),
                    Err(err) => report.failed.push((rel(&root, &path), err.to_string())),
                }
            }
        }
    }
    Ok(report)
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Result of re-reading indexed files from disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReindexReport {
    pub updated: u32,
    pub unchanged: u32,
    /// Documents whose source file no longer exists; they are kept so the user can decide.
    pub missing: Vec<String>,
    pub failed: Vec<(String, String)>,
}

/// Re-reads documents that came from a file. Unchanged files (same hash) are left alone; changed
/// files replace the old copy. `only` limits it to one document.
pub fn reindex(
    conn: &Connection,
    only: Option<&str>,
    cfg: &settings::RagSettings,
) -> Result<ReindexReport> {
    let opts = IngestOptions { chunk: cfg.chunk() };
    let mut report = ReindexReport::default();
    for d in list_documents(conn, &[])? {
        if only.is_some_and(|id| id != d.id) {
            continue;
        }
        let Some(src) = d.source_path.clone() else {
            continue;
        };
        let path = Path::new(&src);
        if !path.exists() {
            report.missing.push(d.title.clone());
            continue;
        }
        match loaders::load_with(path, cfg.max_bytes()) {
            Ok(doc) if doc.sha256 == d.sha256 => report.unchanged += 1,
            Ok(doc) => match ingest_loaded(conn, &doc, Some(&src), &d.scope, &opts) {
                Ok(_) => report.updated += 1,
                Err(e) => report.failed.push((d.title.clone(), e.to_string())),
            },
            Err(e) => report.failed.push((d.title.clone(), e.to_string())),
        }
    }
    Ok(report)
}

/// Like [`ingest_path`] but with the user's retrieval settings (file-size limit and chunking).
pub fn ingest_path_with(
    conn: &Connection,
    path: &Path,
    scope: &str,
    cfg: &settings::RagSettings,
) -> Result<DocumentRecord> {
    let doc = loaders::load_with(path, cfg.max_bytes())?;
    let canonical = std::fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .ok();
    ingest_loaded(
        conn,
        &doc,
        canonical.as_deref(),
        scope,
        &IngestOptions { chunk: cfg.chunk() },
    )
}

/// Indexes pasted text (not tied to a file).
pub fn ingest_text(
    conn: &Connection,
    title: &str,
    text: &str,
    scope: &str,
    opts: &IngestOptions,
) -> Result<DocumentRecord> {
    let title = title.trim();
    let doc = LoadedDoc {
        title: if title.is_empty() {
            "Pasted text".into()
        } else {
            title.chars().take(200).collect()
        },
        kind: "text".into(),
        mime: "text/plain".into(),
        pages: vec![Page {
            number: None,
            label: None,
            text: text.to_string(),
        }],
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
    let full: String = doc
        .pages
        .iter()
        .map(|p| p.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();

    let tx = conn.unchecked_transaction()?;
    if let Some(p) = source_path {
        // A changed file at the same path replaces the old version.
        tx.execute(
            "DELETE FROM documents WHERE source_path=?1 AND scope=?2",
            params![p, scope],
        )?;
    }
    tx.execute(
        "INSERT INTO documents(id,scope,title,kind,source_path,sha256,bytes,chunk_count,created_at,updated_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
        params![id, scope, doc.title, doc.kind, source_path, doc.sha256, doc.bytes as i64, chunks.len() as i64, now],
    )?;
    tx.execute(
        "INSERT INTO document_text(document_id,text) VALUES(?1,?2)",
        params![id, full],
    )?;
    {
        let mut ins = tx.prepare(
            "INSERT INTO chunks(document_id,ord,page,start_offset,heading,text,text_hash) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        )?;
        for (i, c) in chunks.iter().enumerate() {
            let hash = hex::encode(Sha256::digest(c.text.as_bytes()));
            ins.execute(params![
                id,
                i as i64,
                c.page,
                c.start_offset as i64,
                c.heading,
                c.text,
                hash
            ])?;
        }
    }
    tx.commit()?;
    get_document(conn, &id)
}

pub fn get_document(conn: &Connection, id: &str) -> Result<DocumentRecord> {
    conn.query_row(
        &format!("SELECT {DOC_COLS} FROM documents WHERE id=?1"),
        [id],
        doc_from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("document {id}")))
}

/// Lists documents; `scopes` empty means all scopes.
pub fn list_documents(conn: &Connection, scopes: &[String]) -> Result<Vec<DocumentRecord>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {DOC_COLS} FROM documents ORDER BY updated_at DESC"
    ))?;
    let all = stmt
        .query_map([], doc_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(if scopes.is_empty() {
        all
    } else {
        all.into_iter()
            .filter(|d| scopes.contains(&d.scope))
            .collect()
    })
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
    conn.query_row(
        "SELECT text FROM document_text WHERE document_id=?1",
        [document_id],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("document {document_id}")))
}

/// Chunks that have no vector for `model` yet, oldest first (for background embedding).
pub fn chunks_missing_embeddings(
    conn: &Connection,
    model: &str,
    limit: usize,
) -> Result<Vec<PendingChunk>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, c.text, d.title FROM chunks c JOIN documents d ON d.id=c.document_id
         WHERE NOT EXISTS (SELECT 1 FROM chunk_vectors v WHERE v.chunk_id=c.id AND v.model=?1)
         ORDER BY c.id LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![model, limit as i64], |r| {
        let text: String = r.get(1)?;
        let title: String = r.get(2)?;
        Ok(PendingChunk {
            chunk_id: r.get(0)?,
            text: chunker::embed_text(&title, &text),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn set_chunk_embeddings(
    conn: &Connection,
    model: &str,
    items: &[(i64, Vec<f32>)],
) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let mut n = 0;
    {
        let mut ins = tx.prepare(
            "INSERT OR REPLACE INTO chunk_vectors(chunk_id,model,dim,vec) VALUES(?1,?2,?3,?4)",
        )?;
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
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    fn write(root: &std::path::Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn folder_indexing_skips_ignored_hidden_binary_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "README.md", "# Title\n\nProject overview text.");
        write(r, "src/lib.rs", "pub fn answer() -> u32 { 42 }");
        write(r, "node_modules/dep/index.js", "module.exports = 1");
        write(r, ".git/config", "[core]");
        write(r, "secrets/keys.txt", "do not index me");
        write(r, "logo.png", "not really a png");
        write(
            r,
            "notes.unknownext",
            "unknown extensions are skipped in folders",
        );
        write(r, "huge.txt", &"x".repeat(2 * 1024 * 1024));
        #[cfg(unix)]
        std::os::unix::fs::symlink("/etc/hostname", r.join("link.txt")).unwrap();
        let conn = test_conn();
        let cfg = settings::RagSettings {
            max_file_mb: 1,
            ignored_dirs: vec!["secrets".into()],
            ..Default::default()
        }
        .normalized();
        let rep = ingest_folder(&conn, r, "global", &cfg).unwrap();
        let mut titles: Vec<_> = rep.indexed.iter().map(|d| d.title.as_str()).collect();
        titles.sort();
        assert_eq!(titles, ["README.md", "lib.rs"]);
        assert_eq!(rep.failed.len(), 1, "{:?}", rep.failed);
        assert_eq!(rep.failed[0].0, "huge.txt");
        assert!(rep.failed[0].1.contains("too large"));
        assert!(rep.skipped >= 5, "skipped {}", rep.skipped);
        assert!(!rep.truncated);
        assert_eq!(count(&conn, "documents"), 2);
    }

    #[test]
    fn folder_indexing_refuses_files_and_missing_folders() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "a.txt", "hello");
        let conn = test_conn();
        let cfg = settings::RagSettings::default();
        assert!(ingest_folder(&conn, &dir.path().join("a.txt"), "global", &cfg).is_err());
        assert!(ingest_folder(&conn, &dir.path().join("nope"), "global", &cfg).is_err());
    }

    #[test]
    fn reindex_updates_changed_files_and_reports_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let r = dir.path();
        write(r, "a.md", "alpha version one");
        write(r, "b.md", "bravo stays the same");
        write(r, "c.md", "charlie will vanish");
        let conn = test_conn();
        let cfg = settings::RagSettings::default();
        ingest_folder(&conn, r, "global", &cfg).unwrap();
        write(r, "a.md", "alpha version two, now longer");
        std::fs::remove_file(r.join("c.md")).unwrap();
        let rep = reindex(&conn, None, &cfg).unwrap();
        assert_eq!((rep.updated, rep.unchanged), (1, 1));
        assert_eq!(rep.missing, ["c.md"]);
        assert!(rep.failed.is_empty());
        // the old text is gone, the new text is searchable, the missing file's document is kept
        assert_eq!(count(&conn, "documents"), 3);
        let hits: i64 = conn
            .query_row(
                "SELECT count(*) FROM chunks WHERE text LIKE '%version two%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let old: i64 = conn
            .query_row(
                "SELECT count(*) FROM chunks WHERE text LIKE '%version one%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((hits, old), (1, 0));
    }

    #[test]
    fn ingest_dedupes_and_replaces() {
        let conn = test_conn();
        let o = IngestOptions::default();
        let a = ingest_text(
            &conn,
            "Notes",
            "Rust ownership rules.\n\nBorrowing is checked.",
            "global",
            &o,
        )
        .unwrap();
        let b = ingest_text(
            &conn,
            "Notes",
            "Rust ownership rules.\n\nBorrowing is checked.",
            "global",
            &o,
        )
        .unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(count(&conn, "documents"), 1);
        // same text in another scope is a separate document
        let c = ingest_text(
            &conn,
            "Notes",
            "Rust ownership rules.\n\nBorrowing is checked.",
            "proj",
            &o,
        )
        .unwrap();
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
        let apples: i64 = conn
            .query_row(
                "SELECT count(*) FROM chunks_fts WHERE chunks_fts MATCH 'apples'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(apples, 0, "old chunks must leave the search index");
        let pending = chunks_missing_embeddings(&conn, "m", 10).unwrap();
        assert_eq!(
            set_chunk_embeddings(&conn, "m", &[(pending[0].chunk_id, vec![1.0, 0.0])]).unwrap(),
            1
        );
        assert!(chunks_missing_embeddings(&conn, "m", 10)
            .unwrap()
            .is_empty());
        delete_document(&conn, &v2.id).unwrap();
        assert_eq!(count(&conn, "chunks"), 0);
        assert_eq!(count(&conn, "chunk_vectors"), 0);
        assert_eq!(count(&conn, "document_text"), 0);
        assert!(delete_document(&conn, &v2.id).is_err());
    }
}
