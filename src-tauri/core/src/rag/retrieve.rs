//! Hybrid retrieval (BM25 + optional vectors), citations and summarisation planning.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{params_from_iter, Connection};
use serde::{Deserialize, Serialize};

use super::chunker::{split_text, ChunkOptions};
use crate::vector::{cosine, from_blob, rrf};
use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    Hybrid,
    Keyword,
    Vector,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchQuery {
    pub text: String,
    /// Embedding of `text`, produced by `embedding_model`. Without it search is keyword-only.
    pub embedding: Option<Vec<f32>>,
    pub embedding_model: Option<String>,
    /// Empty = all scopes.
    pub scopes: Vec<String>,
    pub document_ids: Option<Vec<String>>,
    pub top_k: usize,
    /// Minimum cosine similarity for vector candidates (AnythingLLM default 0.25 is a good start).
    pub min_score: f32,
    pub mode: SearchMode,
    /// Weight of the vector list in rank fusion (0 = keyword only, 1 = vector only).
    pub hybrid_weight: f32,
}

impl Default for SearchQuery {
    fn default() -> Self {
        SearchQuery {
            text: String::new(),
            embedding: None,
            embedding_model: None,
            scopes: vec![],
            document_ids: None,
            top_k: 6,
            min_score: 0.0,
            mode: SearchMode::Hybrid,
            hybrid_weight: 0.5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub chunk_id: i64,
    pub document_id: String,
    pub document_title: String,
    pub page: Option<u32>,
    pub heading: Option<String>,
    pub text: String,
    /// Fused rank score normalised so the best hit is 1.0 (or cosine in vector mode).
    pub score: f32,
    /// Filled by [`build_context`]; 0 before that.
    pub citation: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: u32,
    pub document_id: String,
    pub title: String,
    pub page: Option<u32>,
    pub snippet: String,
}

pub const CITATION_INSTRUCTIONS: &str = "Answer using only the information in the <context> sources below. \
Cite the sources you use as [1], or [1][2] for several. Only cite ids that appear in the context, \
cite once per point, and do not repeat the <source> tags. If the context does not contain the answer, \
say that the documents do not cover it instead of guessing.";

/// Builds a MATCH expression that is safe for any user input: only alphanumeric terms, each quoted.
pub(crate) fn fts_query(text: &str) -> Option<String> {
    let mut seen = HashSet::new();
    let terms: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .filter(|t| seen.insert(t.clone()))
        .take(32)
        .map(|t| format!("\"{t}\""))
        .collect();
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" OR "))
    }
}

/// SQL fragment + params restricting `d.scope` / `d.id`.
fn filters(q: &SearchQuery, mut params: Vec<String>) -> (String, Vec<String>) {
    let mut sql = String::new();
    if !q.scopes.is_empty() {
        let ph = vec!["?"; q.scopes.len()].join(",");
        sql.push_str(&format!(" AND d.scope IN ({ph})"));
        params.extend(q.scopes.iter().cloned());
    }
    if let Some(ids) = &q.document_ids {
        if ids.is_empty() {
            sql.push_str(" AND 0");
        } else {
            let ph = vec!["?"; ids.len()].join(",");
            sql.push_str(&format!(" AND d.id IN ({ph})"));
            params.extend(ids.iter().cloned());
        }
    }
    (sql, params)
}

const CANDIDATES: usize = 100;

fn keyword_ids(conn: &Connection, q: &SearchQuery) -> Result<Vec<i64>> {
    let Some(m) = fts_query(&q.text) else {
        return Ok(vec![]);
    };
    let (f, params) = filters(q, vec![m]);
    let sql = format!(
        "SELECT c.id FROM chunks_fts JOIN chunks c ON c.id = chunks_fts.rowid
         JOIN documents d ON d.id = c.document_id
         WHERE chunks_fts MATCH ?{f} ORDER BY bm25(chunks_fts) LIMIT {CANDIDATES}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |r| r.get::<_, i64>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn vector_ids(conn: &Connection, q: &SearchQuery) -> Result<Vec<(i64, f32)>> {
    let (Some(emb), Some(model)) = (&q.embedding, &q.embedding_model) else {
        return Ok(vec![]);
    };
    let (f, params) = filters(q, vec![model.clone()]);
    let sql = format!(
        "SELECT v.chunk_id, v.vec FROM chunk_vectors v JOIN chunks c ON c.id=v.chunk_id
         JOIN documents d ON d.id=c.document_id WHERE v.model=?{f}"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(params), |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
    })?;
    let mut scored: Vec<(i64, f32)> = Vec::new();
    for row in rows {
        let (id, blob) = row?;
        let s = cosine(emb, &from_blob(&blob));
        if s >= q.min_score {
            scored.push((id, s));
        }
    }
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(CANDIDATES);
    Ok(scored)
}

fn load_hit(conn: &Connection, id: i64, score: f32) -> Result<(Hit, String)> {
    Ok(conn.query_row(
        "SELECT c.document_id, d.title, c.page, c.heading, c.text, c.text_hash FROM chunks c
         JOIN documents d ON d.id=c.document_id WHERE c.id=?1",
        [id],
        |r| {
            Ok((
                Hit {
                    chunk_id: id,
                    document_id: r.get(0)?,
                    document_title: r.get(1)?,
                    page: r.get(2)?,
                    heading: r.get(3)?,
                    text: r.get(4)?,
                    score,
                    citation: 0,
                },
                r.get::<_, String>(5)?,
            ))
        },
    )?)
}

pub fn search(conn: &Connection, q: &SearchQuery) -> Result<Vec<Hit>> {
    let top_k = q.top_k.clamp(1, 50);
    let use_vec =
        q.mode != SearchMode::Keyword && q.embedding.is_some() && q.embedding_model.is_some();
    let use_kw = q.mode != SearchMode::Vector || !use_vec;

    let kw = if use_kw {
        keyword_ids(conn, q)?
    } else {
        vec![]
    };
    let vec = if use_vec {
        vector_ids(conn, q)?
    } else {
        vec![]
    };

    // (chunk id, score)
    let ranked: Vec<(i64, f32)> = if use_vec && !use_kw {
        vec.clone()
    } else {
        let w = q.hybrid_weight.clamp(0.0, 1.0);
        let lists = vec![
            (1.0 - w, kw.clone()),
            (w, vec.iter().map(|(i, _)| *i).collect::<Vec<_>>()),
        ];
        let fused = rrf(&lists, 60.0);
        let best = fused.first().map(|f| f.1).unwrap_or(1.0).max(f32::EPSILON);
        fused.into_iter().map(|(i, s)| (i, s / best)).collect()
    };

    let mut seen_hash: HashSet<String> = HashSet::new();
    let mut hits = Vec::new();
    for (id, score) in ranked {
        let (hit, hash) = load_hit(conn, id, score)?;
        if seen_hash.insert(hash) {
            hits.push(hit);
            if hits.len() >= top_k {
                break;
            }
        }
    }
    Ok(hits)
}

/// Renders hits as `<source>` blocks and assigns conversation-persistent citation numbers:
/// a document keeps its number for the whole chat; a new document gets max+1.
pub fn build_context(hits: &[Hit], citations: &mut BTreeMap<String, u32>) -> (String, Vec<Source>) {
    let mut out = String::from("<context>\n");
    let mut sources: Vec<Source> = Vec::new();
    let mut by_doc: HashMap<String, usize> = HashMap::new();
    for h in hits {
        let next = citations.values().copied().max().unwrap_or(0) + 1;
        let id = *citations.entry(h.document_id.clone()).or_insert(next);
        let title = h.document_title.replace('"', "'");
        let page = h.page.map(|p| format!(" page=\"{p}\"")).unwrap_or_default();
        out.push_str(&format!(
            "<source id=\"{id}\" title=\"{title}\"{page}>\n{}\n</source>\n",
            h.text
        ));
        if !by_doc.contains_key(&h.document_id) {
            by_doc.insert(h.document_id.clone(), sources.len());
            sources.push(Source {
                id,
                document_id: h.document_id.clone(),
                title: h.document_title.clone(),
                page: h.page,
                snippet: h.text.chars().take(240).collect(),
            });
        }
    }
    out.push_str("</context>");
    (out, sources)
}

/// Citation numbers used in an answer (`[1]`, `[2#4]`), sorted and unique.
pub fn parse_citations(answer: &str) -> Vec<u32> {
    let b = answer.as_bytes();
    let mut out = std::collections::BTreeSet::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'[' {
            let mut j = i + 1;
            let start = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > start {
                let mut k = j;
                if k < b.len() && b[k] == b'#' {
                    k += 1;
                    while k < b.len() && b[k].is_ascii_digit() {
                        k += 1;
                    }
                }
                if k < b.len() && b[k] == b']' {
                    if let Ok(n) = answer[start..j].parse::<u32>() {
                        out.insert(n);
                    }
                }
            }
        }
        i += 1;
    }
    out.into_iter().collect()
}

/// Splits long text into segments of at most about `budget_chars` for a map-reduce summary:
/// summarise each segment, then summarise the summaries.
pub fn map_reduce_plan(text: &str, budget_chars: usize) -> Vec<String> {
    let size = budget_chars.max(200);
    split_text(text, ChunkOptions { size, overlap: 0 })
        .into_iter()
        .map(|(_, t)| t)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rag::index::{ingest_text, set_chunk_embeddings, IngestOptions};
    use crate::rag::test_conn;

    fn seed(conn: &Connection) {
        let o = IngestOptions::default();
        ingest_text(
            conn,
            "Rust book",
            "Ownership and borrowing keep Rust memory safe without a garbage collector.",
            "global",
            &o,
        )
        .unwrap();
        ingest_text(
            conn,
            "Cooking",
            "Simmer the tomato sauce slowly with basil and garlic.",
            "global",
            &o,
        )
        .unwrap();
        ingest_text(
            conn,
            "Project doc",
            "The deployment pipeline uses Docker containers.",
            "proj-1",
            &o,
        )
        .unwrap();
    }

    #[test]
    fn keyword_search_ranks_and_filters_scope() {
        let conn = test_conn();
        seed(&conn);
        let q = SearchQuery {
            text: "how does borrowing work".into(),
            mode: SearchMode::Keyword,
            ..Default::default()
        };
        let hits = search(&conn, &q).unwrap();
        assert_eq!(hits[0].document_title, "Rust book");
        let q = SearchQuery {
            text: "docker".into(),
            scopes: vec!["global".into()],
            ..Default::default()
        };
        assert!(
            search(&conn, &q).unwrap().is_empty(),
            "other scope must not leak"
        );
        let q = SearchQuery {
            text: "docker".into(),
            scopes: vec!["proj-1".into()],
            ..Default::default()
        };
        assert_eq!(search(&conn, &q).unwrap().len(), 1);
    }

    #[test]
    fn hostile_query_text_is_safe() {
        let conn = test_conn();
        seed(&conn);
        for t in [
            "\"",
            "*",
            "NEAR(",
            "a AND",
            "-x",
            "col:foo",
            "'; DROP TABLE chunks;--",
            "",
            "   ",
        ] {
            let q = SearchQuery {
                text: t.into(),
                ..Default::default()
            };
            assert!(search(&conn, &q).is_ok(), "query {t:?} must not error");
        }
        assert_eq!(fts_query("***"), None);
        assert_eq!(
            fts_query("Hello, hello World").unwrap(),
            "\"hello\" OR \"world\""
        );
    }

    #[test]
    fn vector_and_hybrid_use_embeddings_when_present() {
        let conn = test_conn();
        seed(&conn);
        let ids: Vec<i64> = conn
            .prepare("SELECT id FROM chunks ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        // chunk 2 (cooking) is "semantically" closest to the query vector although it shares no words
        set_chunk_embeddings(
            &conn,
            "m",
            &[
                (ids[0], vec![1.0, 0.0]),
                (ids[1], vec![0.0, 1.0]),
                (ids[2], vec![0.7, 0.7]),
            ],
        )
        .unwrap();
        let base = SearchQuery {
            text: "dinner recipe".into(),
            embedding: Some(vec![0.0, 1.0]),
            embedding_model: Some("m".into()),
            ..Default::default()
        };
        let v = search(
            &conn,
            &SearchQuery {
                mode: SearchMode::Vector,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(v[0].document_title, "Cooking");
        assert!((v[0].score - 1.0).abs() < 1e-5);
        let h = search(&conn, &base).unwrap();
        assert_eq!(h[0].document_title, "Cooking");
        let strict = search(
            &conn,
            &SearchQuery {
                mode: SearchMode::Vector,
                min_score: 0.9,
                ..base.clone()
            },
        )
        .unwrap();
        assert_eq!(strict.len(), 1);
        // a different embedding model never mixes in
        let other = search(
            &conn,
            &SearchQuery {
                mode: SearchMode::Vector,
                embedding_model: Some("zzz".into()),
                ..base
            },
        )
        .unwrap();
        assert!(other.is_empty());
    }

    #[test]
    fn citations_are_stable_across_turns() {
        let conn = test_conn();
        seed(&conn);
        let mut map = BTreeMap::new();
        let a = search(
            &conn,
            &SearchQuery {
                text: "tomato basil".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let (ctx, src) = build_context(&a, &mut map);
        assert!(ctx.contains("<source id=\"1\" title=\"Cooking\">"));
        assert_eq!(src[0].id, 1);
        let b = search(
            &conn,
            &SearchQuery {
                text: "borrowing docker tomato".into(),
                top_k: 6,
                ..Default::default()
            },
        )
        .unwrap();
        let (_, src2) = build_context(&b, &mut map);
        let cooking = src2.iter().find(|s| s.title == "Cooking").unwrap();
        assert_eq!(cooking.id, 1, "same document keeps its number");
        assert!(src2
            .iter()
            .filter(|s| s.title != "Cooking")
            .all(|s| s.id >= 2));
    }

    #[test]
    fn parse_citations_and_plan() {
        assert_eq!(
            parse_citations("see [2] and [1][3#4], not [x] or [ 5 ] or [7"),
            vec![1, 2, 3]
        );
        let text = "para one.\n\n".repeat(200);
        let plan = map_reduce_plan(&text, 500);
        assert!(plan.len() > 2 && plan.iter().all(|p| p.chars().count() <= 500));
    }
}
