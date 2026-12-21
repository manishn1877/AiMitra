//! Long-term memory. Transparent by design: every memory is a visible row the user can edit,
//! disable, pin or delete; automatically suggested memories stay `pending` (never injected)
//! until the user approves them.

use std::collections::HashSet;

use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::retrieve::fts_query;
use super::{normalize_scope, now_ms, SCOPE_GLOBAL};
use crate::vector::{cosine, from_blob, rrf, to_blob};
use crate::{Error, Result};

pub const KINDS: &[&str] = &["fact", "preference", "project", "instruction"];
const MAX_LEN: usize = 2000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: String,
    pub scope: String,
    pub kind: String,
    pub content: String,
    /// "user" or "suggested"
    pub source: String,
    /// "active" or "pending"
    pub status: String,
    pub pinned: bool,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: Option<i64>,
}

const COLS: &str =
    "id,scope,kind,content,source,status,pinned,enabled,created_at,updated_at,last_used_at";

fn from_row(r: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        scope: r.get(1)?,
        kind: r.get(2)?,
        content: r.get(3)?,
        source: r.get(4)?,
        status: r.get(5)?,
        pinned: r.get::<_, i64>(6)? != 0,
        enabled: r.get::<_, i64>(7)? != 0,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        last_used_at: r.get(10)?,
    })
}

fn check(kind: &str, content: &str) -> Result<String> {
    if !KINDS.contains(&kind) {
        return Err(Error::Invalid(format!("unknown memory kind '{kind}'")));
    }
    let c = content.trim();
    if c.is_empty() {
        return Err(Error::Invalid("memory is empty".into()));
    }
    if c.chars().count() > MAX_LEN {
        return Err(Error::Invalid(format!(
            "memory is longer than {MAX_LEN} characters"
        )));
    }
    Ok(c.to_string())
}

pub fn create(
    conn: &Connection,
    scope: &str,
    kind: &str,
    content: &str,
    source: &str,
) -> Result<Memory> {
    let content = check(kind, content)?;
    let scope = normalize_scope(scope)?;
    let (source, status) = match source {
        "suggested" => ("suggested", "pending"),
        _ => ("user", "active"),
    };
    let id = uuid::Uuid::new_v4().to_string();
    let now = now_ms();
    conn.execute(
        "INSERT INTO memories(id,scope,kind,content,source,status,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?7)",
        params![id, scope, kind, content, source, status, now],
    )?;
    get(conn, &id)
}

pub fn get(conn: &Connection, id: &str) -> Result<Memory> {
    conn.query_row(
        &format!("SELECT {COLS} FROM memories WHERE id=?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("memory {id}")))
}

/// Edits text and/or kind. Old vectors are dropped (they no longer match the text).
pub fn update(
    conn: &Connection,
    id: &str,
    kind: Option<&str>,
    content: Option<&str>,
) -> Result<Memory> {
    let cur = get(conn, id)?;
    let kind = kind.unwrap_or(&cur.kind);
    let content = check(kind, content.unwrap_or(&cur.content))?;
    conn.execute(
        "UPDATE memories SET kind=?2, content=?3, updated_at=?4 WHERE id=?1",
        params![id, kind, content, now_ms()],
    )?;
    if content != cur.content {
        conn.execute("DELETE FROM memory_vectors WHERE memory_id=?1", [id])?;
    }
    get(conn, id)
}

fn set_flag(conn: &Connection, id: &str, col: &str, v: bool) -> Result<Memory> {
    let sql = format!("UPDATE memories SET {col}=?2, updated_at=?3 WHERE id=?1");
    if conn.execute(&sql, params![id, v as i64, now_ms()])? == 0 {
        return Err(Error::NotFound(format!("memory {id}")));
    }
    get(conn, id)
}
pub fn set_enabled(conn: &Connection, id: &str, v: bool) -> Result<Memory> {
    set_flag(conn, id, "enabled", v)
}
pub fn set_pinned(conn: &Connection, id: &str, v: bool) -> Result<Memory> {
    set_flag(conn, id, "pinned", v)
}

/// Approving a suggestion makes it active (and eligible for injection).
pub fn approve(conn: &Connection, id: &str) -> Result<Memory> {
    if conn.execute(
        "UPDATE memories SET status='active', updated_at=?2 WHERE id=?1",
        params![id, now_ms()],
    )? == 0
    {
        return Err(Error::NotFound(format!("memory {id}")));
    }
    get(conn, id)
}

pub fn delete(conn: &Connection, id: &str) -> Result<()> {
    if conn.execute("DELETE FROM memories WHERE id=?1", [id])? == 0 {
        return Err(Error::NotFound(format!("memory {id}")));
    }
    Ok(())
}

/// Rejecting a suggestion deletes it.
pub fn reject(conn: &Connection, id: &str) -> Result<()> {
    delete(conn, id)
}

pub fn delete_all(conn: &Connection, scope: Option<&str>) -> Result<usize> {
    Ok(match scope {
        Some(s) => conn.execute("DELETE FROM memories WHERE scope=?1", [s])?,
        None => conn.execute("DELETE FROM memories", [])?,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryFilter {
    pub scope: Option<String>,
    pub status: Option<String>,
    pub text: Option<String>,
}

pub fn list(conn: &Connection, f: &MemoryFilter) -> Result<Vec<Memory>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLS} FROM memories ORDER BY pinned DESC, updated_at DESC"
    ))?;
    let all = stmt
        .query_map([], from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let needle = f
        .text
        .as_deref()
        .map(str::to_lowercase)
        .filter(|t| !t.trim().is_empty());
    Ok(all
        .into_iter()
        .filter(|m| f.scope.as_deref().is_none_or(|s| m.scope == s))
        .filter(|m| f.status.as_deref().is_none_or(|s| m.status == s))
        .filter(|m| {
            needle
                .as_ref()
                .is_none_or(|n| m.content.to_lowercase().contains(n))
        })
        .collect())
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryQuery {
    pub text: String,
    pub embedding: Option<Vec<f32>>,
    pub embedding_model: Option<String>,
    /// Project scope id; global memories are always included.
    pub project: Option<String>,
    pub top_k: usize,
}

fn scope_list(project: &Option<String>) -> Vec<String> {
    let mut v = vec![SCOPE_GLOBAL.to_string()];
    if let Some(p) = project
        .as_ref()
        .filter(|p| !p.trim().is_empty() && p.as_str() != SCOPE_GLOBAL)
    {
        v.push(p.clone());
    }
    v
}

/// Active, enabled memories relevant to the query (keyword + vector fused). Pending and disabled
/// memories are never returned.
pub fn search(conn: &Connection, q: &MemoryQuery) -> Result<Vec<Memory>> {
    let top_k = if q.top_k == 0 { 5 } else { q.top_k.min(30) };
    let scopes = scope_list(&q.project);
    let ph = vec!["?"; scopes.len()].join(",");
    let base = format!("m.status='active' AND m.enabled=1 AND m.scope IN ({ph})");

    let mut kw: Vec<String> = vec![];
    if let Some(m) = fts_query(&q.text) {
        let sql = format!(
            "SELECT m.id FROM memories_fts JOIN memories m ON m.rowid = memories_fts.rowid
             WHERE memories_fts MATCH ? AND {base} ORDER BY bm25(memories_fts) LIMIT 50"
        );
        let mut p = vec![m];
        p.extend(scopes.iter().cloned());
        let mut stmt = conn.prepare(&sql)?;
        kw = stmt
            .query_map(params_from_iter(p), |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
    }
    let mut vec_ids: Vec<String> = vec![];
    if let (Some(e), Some(model)) = (&q.embedding, &q.embedding_model) {
        let sql = format!(
            "SELECT m.id, v.vec FROM memory_vectors v JOIN memories m ON m.id=v.memory_id WHERE v.model=? AND {base}"
        );
        let mut p = vec![model.clone()];
        p.extend(scopes.iter().cloned());
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(p), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?;
        let mut scored = Vec::new();
        for row in rows {
            let (id, blob) = row?;
            let s = cosine(e, &from_blob(&blob));
            if s > 0.2 {
                scored.push((id, s));
            }
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        vec_ids = scored.into_iter().take(50).map(|s| s.0).collect();
    }
    let fused = rrf(&[(0.5, kw), (0.5, vec_ids)], 60.0);
    let mut out = Vec::new();
    for (id, _) in fused.into_iter().take(top_k) {
        out.push(get(conn, &id)?);
    }
    Ok(out)
}

/// What the app should inject for a prompt: pinned memories, standing `preference` / `instruction`
/// memories (they apply to every chat; capped at 10), plus the best search matches for the rest.
pub fn relevant(conn: &Connection, q: &MemoryQuery) -> Result<Vec<Memory>> {
    let scopes = scope_list(&q.project);
    let mut out: Vec<Memory> = list(
        conn,
        &MemoryFilter {
            status: Some("active".into()),
            ..Default::default()
        },
    )?
    .into_iter()
    .filter(|m| m.enabled && scopes.contains(&m.scope))
    .filter(|m| m.pinned || matches!(m.kind.as_str(), "preference" | "instruction"))
    .take(10 + 20)
    .collect();
    let mut seen: HashSet<String> = out.iter().map(|m| m.id.clone()).collect();
    for m in search(conn, q)? {
        if seen.insert(m.id.clone()) {
            out.push(m);
        }
    }
    Ok(out)
}

/// Renders memories as a `<memory_context>` block within `budget_chars` and records their use.
pub fn inject_block(conn: &Connection, memories: &[Memory], budget_chars: usize) -> Result<String> {
    if memories.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from("<memory_context>\nThings the user asked you to remember:\n");
    let mut used = Vec::new();
    for m in memories {
        let line = format!("- [{}] {}\n", m.kind, m.content);
        if out.chars().count() + line.chars().count() + 17 > budget_chars {
            break;
        }
        out.push_str(&line);
        used.push(m.id.clone());
    }
    if used.is_empty() {
        return Ok(String::new());
    }
    out.push_str("</memory_context>");
    let now = now_ms();
    for id in used {
        conn.execute(
            "UPDATE memories SET last_used_at=?2 WHERE id=?1",
            params![id, now],
        )?;
    }
    Ok(out)
}

pub fn memories_missing_embeddings(
    conn: &Connection,
    model: &str,
    limit: usize,
) -> Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.content FROM memories m WHERE m.status='active' AND NOT EXISTS
         (SELECT 1 FROM memory_vectors v WHERE v.memory_id=m.id AND v.model=?1) LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![model, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn set_memory_embeddings(
    conn: &Connection,
    model: &str,
    items: &[(String, Vec<f32>)],
) -> Result<usize> {
    let mut n = 0;
    for (id, v) in items.iter().filter(|(_, v)| !v.is_empty()) {
        n += conn.execute(
            "INSERT OR REPLACE INTO memory_vectors(memory_id,model,dim,vec) VALUES(?1,?2,?3,?4)",
            params![id, model, v.len() as i64, to_blob(v)],
        )?;
    }
    Ok(n)
}

const TRIGGERS: &[&str] = &[
    "remember that ",
    "remember: ",
    "please remember ",
    "my name is ",
    "i prefer ",
    "i like to ",
    "i am a ",
    "i'm a ",
    "i work ",
    "i use ",
    "i live in ",
    "always ",
    "never ",
    "from now on ",
];

/// Cheap, offline heuristic: sentences that look like durable facts or preferences. The caller
/// stores them with source "suggested"; nothing is used until the user approves.
pub fn suggest_memories(user_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for s in user_text.split(['.', '!', '?', '\n']) {
        let s = s.trim();
        let low = s.to_lowercase();
        if s.chars().count() < 8 || s.chars().count() > 300 || s.contains('?') {
            continue;
        }
        if TRIGGERS.iter().any(|t| low.starts_with(t)) {
            let cleaned = ["remember that ", "please remember ", "remember: "]
                .iter()
                .find(|p| low.starts_with(*p))
                .map(|p| s[p.len()..].trim().to_string())
                .unwrap_or_else(|| s.to_string());
            if !cleaned.is_empty() && !out.contains(&cleaned) {
                out.push(cleaned);
            }
        }
    }
    out
}

pub fn export_json(conn: &Connection) -> Result<String> {
    Ok(serde_json::to_string_pretty(&list(
        conn,
        &MemoryFilter::default(),
    )?)?)
}

/// Imports memories exported by [`export_json`]; new ids are generated, exact duplicates skipped.
pub fn import_json(conn: &Connection, json: &str) -> Result<usize> {
    let items: Vec<Memory> = serde_json::from_str(json)?;
    let existing: HashSet<(String, String)> = list(conn, &MemoryFilter::default())?
        .into_iter()
        .map(|m| (m.scope, m.content))
        .collect();
    let mut n = 0;
    for m in items {
        if existing.contains(&(m.scope.clone(), m.content.trim().to_string())) {
            continue;
        }
        let created = create(conn, &m.scope, &m.kind, &m.content, "user")?;
        if m.pinned {
            set_pinned(conn, &created.id, true)?;
        }
        if !m.enabled {
            set_enabled(conn, &created.id, false)?;
        }
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::test_conn;

    #[test]
    fn crud_validation_and_fts_stay_in_sync() {
        let c = test_conn();
        let m = create(
            &c,
            "global",
            "preference",
            "I prefer tabs over spaces",
            "user",
        )
        .unwrap();
        assert_eq!(m.status, "active");
        assert!(create(&c, "global", "bogus", "x", "user").is_err());
        assert!(create(&c, "global", "fact", "  ", "user").is_err());
        let hit = search(
            &c,
            &MemoryQuery {
                text: "tabs".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(hit.len(), 1);
        update(&c, &m.id, None, Some("I prefer spaces over tabs, 4 wide")).unwrap();
        assert!(
            search(
                &c,
                &MemoryQuery {
                    text: "wide".into(),
                    ..Default::default()
                }
            )
            .unwrap()
            .len()
                == 1
        );
        delete(&c, &m.id).unwrap();
        assert!(search(
            &c,
            &MemoryQuery {
                text: "tabs".into(),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty());
        assert!(delete(&c, &m.id).is_err());
    }

    #[test]
    fn pending_and_disabled_are_never_injected() {
        let c = test_conn();
        let s = create(
            &c,
            "global",
            "fact",
            "The user owns a pet llama",
            "suggested",
        )
        .unwrap();
        assert_eq!(s.status, "pending");
        let q = MemoryQuery {
            text: "llama".into(),
            ..Default::default()
        };
        assert!(search(&c, &q).unwrap().is_empty());
        approve(&c, &s.id).unwrap();
        assert_eq!(search(&c, &q).unwrap().len(), 1);
        set_enabled(&c, &s.id, false).unwrap();
        assert!(search(&c, &q).unwrap().is_empty());
        assert!(relevant(&c, &q).unwrap().is_empty());
    }

    #[test]
    fn project_scope_is_isolated_but_global_is_shared() {
        let c = test_conn();
        create(&c, "global", "fact", "Name is Asha", "user").unwrap();
        create(
            &c,
            "proj-a",
            "project",
            "Asha's project uses Postgres",
            "user",
        )
        .unwrap();
        create(
            &c,
            "proj-b",
            "project",
            "Asha's other project uses MySQL",
            "user",
        )
        .unwrap();
        let q = MemoryQuery {
            text: "Asha".into(),
            project: Some("proj-a".into()),
            ..Default::default()
        };
        let got = search(&c, &q).unwrap();
        assert_eq!(got.len(), 2);
        assert!(got.iter().all(|m| m.scope != "proj-b"));
    }

    #[test]
    fn pinned_always_included_and_budget_respected() {
        let c = test_conn();
        let p = create(&c, "global", "instruction", "Always answer briefly", "user").unwrap();
        set_pinned(&c, &p.id, true).unwrap();
        let got = relevant(
            &c,
            &MemoryQuery {
                text: "unrelated words".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(got.len(), 1);
        let block = inject_block(&c, &got, 4000).unwrap();
        assert!(block.starts_with("<memory_context>") && block.ends_with("</memory_context>"));
        assert!(get(&c, &p.id).unwrap().last_used_at.is_some());
        assert_eq!(inject_block(&c, &got, 20).unwrap(), "");
    }

    #[test]
    fn standing_preferences_apply_without_a_keyword_match() {
        let c = test_conn();
        create(&c, "global", "preference", "Prefers short answers", "user").unwrap();
        create(&c, "global", "fact", "Owns a bicycle", "user").unwrap();
        let got = relevant(
            &c,
            &MemoryQuery {
                text: "explain ownership".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            got.len(),
            1,
            "the preference applies, the unrelated fact does not"
        );
        assert_eq!(got[0].kind, "preference");
    }

    #[test]
    fn vector_search_finds_semantic_match_and_edit_drops_vector() {
        let c = test_conn();
        let m = create(&c, "global", "fact", "Lives in Pune", "user").unwrap();
        set_memory_embeddings(&c, "e", &[(m.id.clone(), vec![0.0, 1.0])]).unwrap();
        let q = MemoryQuery {
            text: "which city".into(),
            embedding: Some(vec![0.1, 0.9]),
            embedding_model: Some("e".into()),
            ..Default::default()
        };
        assert_eq!(search(&c, &q).unwrap().len(), 1);
        update(&c, &m.id, None, Some("Lives in Mumbai")).unwrap();
        assert!(search(&c, &q).unwrap().is_empty());
        assert_eq!(memories_missing_embeddings(&c, "e", 10).unwrap().len(), 1);
    }

    #[test]
    fn suggestions_and_export_import() {
        let s = suggest_memories(
            "Hi there. Remember that I deploy on Fridays. What is Rust? My name is Ravi.",
        );
        assert_eq!(s, vec!["I deploy on Fridays", "My name is Ravi"]);
        assert!(suggest_memories("Can you always do this?").is_empty());
        let c = test_conn();
        create(&c, "global", "fact", "A", "user").unwrap();
        let p = create(&c, "proj", "project", "Pinned one", "user").unwrap();
        set_pinned(&c, &p.id, true).unwrap();
        let json = export_json(&c).unwrap();
        let d = test_conn();
        assert_eq!(import_json(&d, &json).unwrap(), 2);
        assert_eq!(import_json(&d, &json).unwrap(), 0, "duplicates skipped");
        assert!(
            list(
                &d,
                &MemoryFilter {
                    text: Some("pinned".into()),
                    ..Default::default()
                }
            )
            .unwrap()[0]
                .pinned
        );
    }
}
