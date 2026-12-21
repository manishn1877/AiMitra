//! Folders, conversations and the message tree.

use std::collections::{BTreeMap, HashSet};

use rusqlite::{params, params_from_iter, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{new_id, now_ms, Store};
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub sort: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub folder_id: Option<String>,
    pub pinned: bool,
    pub archived: bool,
    pub project_id: Option<String>,
    pub persona_id: Option<String>,
    pub model_ref: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub current_message_id: Option<String>,
    pub summary: Option<String>,
    pub summary_upto: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    pub parent_id: Option<String>,
    pub role: String,
    pub content: String,
    pub model: Option<String>,
    pub created_at: i64,
    /// timing, sources (citations), attachments, error, ...
    pub meta: Value,
}

/// One message on the current branch plus where it sits among its siblings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PathItem {
    #[serde(flatten)]
    pub message: Message,
    pub sibling_ids: Vec<String>,
    pub sibling_index: usize,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ConversationFilter {
    pub folder_id: Option<String>,
    pub project_id: Option<String>,
    pub archived: bool,
    pub pinned_only: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub conversation: Conversation,
    pub snippet: String,
}

const CONV_COLS: &str = "id,title,folder_id,pinned,archived,project_id,persona_id,model_ref,created_at,updated_at,current_message_id,summary,summary_upto";
const MSG_COLS: &str = "id,conversation_id,parent_id,role,content,model,created_at,meta";

fn conv_from_row(r: &Row) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: r.get(0)?,
        title: r.get(1)?,
        folder_id: r.get(2)?,
        pinned: r.get::<_, i64>(3)? != 0,
        archived: r.get::<_, i64>(4)? != 0,
        project_id: r.get(5)?,
        persona_id: r.get(6)?,
        model_ref: r.get(7)?,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
        current_message_id: r.get(10)?,
        summary: r.get(11)?,
        summary_upto: r.get(12)?,
    })
}

fn msg_from_row(r: &Row) -> rusqlite::Result<Message> {
    let meta: String = r.get(7)?;
    Ok(Message {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        parent_id: r.get(2)?,
        role: r.get(3)?,
        content: r.get(4)?,
        model: r.get(5)?,
        created_at: r.get(6)?,
        meta: serde_json::from_str(&meta).unwrap_or(Value::Null),
    })
}

/// Title from the first user message.
pub fn make_title(text: &str) -> String {
    let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if clean.is_empty() {
        return "New chat".into();
    }
    if clean.chars().count() > 48 {
        format!("{}…", clean.chars().take(47).collect::<String>())
    } else {
        clean
    }
}

impl Store {
    // ------------------------------------------------------------ folders
    pub fn create_folder(&self, name: &str, parent_id: Option<&str>) -> Result<Folder> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(Error::Invalid("folder name must be 1-80 characters".into()));
        }
        let c = self.conn.lock();
        let id = new_id();
        let now = now_ms();
        let sort: i64 = c.query_row("SELECT COALESCE(max(sort),0)+1 FROM folders", [], |r| {
            r.get(0)
        })?;
        c.execute(
            "INSERT INTO folders(id,name,parent_id,sort,created_at) VALUES(?1,?2,?3,?4,?5)",
            params![id, name, parent_id, sort, now],
        )?;
        Ok(Folder {
            id,
            name: name.into(),
            parent_id: parent_id.map(String::from),
            sort,
            created_at: now,
        })
    }

    pub fn rename_folder(&self, id: &str, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("folder name is empty".into()));
        }
        if self
            .conn
            .lock()
            .execute("UPDATE folders SET name=?2 WHERE id=?1", params![id, name])?
            == 0
        {
            return Err(Error::NotFound(format!("folder {id}")));
        }
        Ok(())
    }

    /// Deleting a folder keeps its chats (they move to the top level).
    pub fn delete_folder(&self, id: &str) -> Result<()> {
        if self
            .conn
            .lock()
            .execute("DELETE FROM folders WHERE id=?1", [id])?
            == 0
        {
            return Err(Error::NotFound(format!("folder {id}")));
        }
        Ok(())
    }

    pub fn list_folders(&self) -> Result<Vec<Folder>> {
        let c = self.conn.lock();
        let mut s =
            c.prepare("SELECT id,name,parent_id,sort,created_at FROM folders ORDER BY sort, name")?;
        let rows = s.query_map([], |r| {
            Ok(Folder {
                id: r.get(0)?,
                name: r.get(1)?,
                parent_id: r.get(2)?,
                sort: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------- conversations
    pub fn create_conversation(
        &self,
        title: &str,
        folder_id: Option<&str>,
        project_id: Option<&str>,
        persona_id: Option<&str>,
    ) -> Result<Conversation> {
        let id = new_id();
        let now = now_ms();
        let title = if title.trim().is_empty() {
            "New chat".to_string()
        } else {
            title.trim().chars().take(80).collect()
        };
        self.conn.lock().execute(
            "INSERT INTO conversations(id,title,folder_id,project_id,persona_id,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)",
            params![id, title, folder_id, project_id, persona_id, now],
        )?;
        self.get_conversation(&id)
    }

    pub fn get_conversation(&self, id: &str) -> Result<Conversation> {
        self.conn
            .lock()
            .query_row(
                &format!("SELECT {CONV_COLS} FROM conversations WHERE id=?1"),
                [id],
                conv_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("conversation {id}")))
    }

    pub fn list_conversations(&self, f: &ConversationFilter) -> Result<Vec<Conversation>> {
        let c = self.conn.lock();
        let mut sql = format!("SELECT {CONV_COLS} FROM conversations WHERE archived=?");
        let mut p: Vec<String> = vec![(f.archived as i64).to_string()];
        if let Some(fid) = &f.folder_id {
            sql.push_str(" AND folder_id=?");
            p.push(fid.clone());
        }
        if let Some(pid) = &f.project_id {
            sql.push_str(" AND project_id=?");
            p.push(pid.clone());
        }
        if f.pinned_only {
            sql.push_str(" AND pinned=1");
        }
        sql.push_str(" ORDER BY pinned DESC, updated_at DESC");
        let mut s = c.prepare(&sql)?;
        let rows = s.query_map(params_from_iter(p), conv_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn rename_conversation(&self, id: &str, title: &str) -> Result<()> {
        let t: String = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(80)
            .collect();
        if t.is_empty() {
            return Err(Error::Invalid("title is empty".into()));
        }
        self.touch_set(id, "title", &t)
    }

    fn touch_set(&self, id: &str, col: &str, v: &str) -> Result<()> {
        let n = self.conn.lock().execute(
            &format!("UPDATE conversations SET {col}=?2 WHERE id=?1"),
            params![id, v],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("conversation {id}")));
        }
        Ok(())
    }

    pub fn set_conversation_flag(
        &self,
        id: &str,
        pinned: Option<bool>,
        archived: Option<bool>,
    ) -> Result<()> {
        let c = self.conn.lock();
        if let Some(p) = pinned {
            c.execute(
                "UPDATE conversations SET pinned=?2 WHERE id=?1",
                params![id, p as i64],
            )?;
        }
        if let Some(a) = archived {
            c.execute(
                "UPDATE conversations SET archived=?2 WHERE id=?1",
                params![id, a as i64],
            )?;
        }
        Ok(())
    }

    /// `None` clears the value.
    pub fn set_conversation_links(
        &self,
        id: &str,
        folder_id: Option<Option<&str>>,
        persona_id: Option<Option<&str>>,
        model_ref: Option<Option<&str>>,
        project_id: Option<Option<&str>>,
    ) -> Result<()> {
        let c = self.conn.lock();
        for (col, v) in [
            ("folder_id", folder_id),
            ("persona_id", persona_id),
            ("model_ref", model_ref),
            ("project_id", project_id),
        ] {
            if let Some(v) = v {
                c.execute(
                    &format!("UPDATE conversations SET {col}=?2 WHERE id=?1"),
                    params![id, v],
                )?;
            }
        }
        Ok(())
    }

    pub fn delete_conversation(&self, id: &str) -> Result<()> {
        if self
            .conn
            .lock()
            .execute("DELETE FROM conversations WHERE id=?1", [id])?
            == 0
        {
            return Err(Error::NotFound(format!("conversation {id}")));
        }
        Ok(())
    }

    pub fn delete_all_conversations(&self) -> Result<usize> {
        Ok(self.conn.lock().execute("DELETE FROM conversations", [])?)
    }

    // -------------------------------------------------------- message tree
    /// Adds a message under `parent_id` (None = a new root) and makes it the current leaf.
    /// Regenerating a reply = adding another assistant message under the same user message.
    pub fn add_message(
        &self,
        conversation_id: &str,
        parent_id: Option<&str>,
        role: &str,
        content: &str,
        model: Option<&str>,
        meta: Value,
    ) -> Result<Message> {
        if !matches!(role, "user" | "assistant" | "system" | "tool") {
            return Err(Error::Invalid(format!("unknown role '{role}'")));
        }
        let c = self.conn.lock();
        if let Some(p) = parent_id {
            let ok: Option<String> = c
                .query_row(
                    "SELECT id FROM messages WHERE id=?1 AND conversation_id=?2",
                    params![p, conversation_id],
                    |r| r.get(0),
                )
                .optional()?;
            if ok.is_none() {
                return Err(Error::NotFound(format!("parent message {p}")));
            }
        }
        let id = new_id();
        let now = now_ms();
        c.execute(
            "INSERT INTO messages(id,conversation_id,parent_id,role,content,model,created_at,meta) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![id, conversation_id, parent_id, role, content, model, now, meta.to_string()],
        )?;
        let n = c.execute(
            "UPDATE conversations SET current_message_id=?2, updated_at=?3 WHERE id=?1",
            params![conversation_id, id, now],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("conversation {conversation_id}")));
        }
        // first user message names an untitled chat
        if role == "user" {
            c.execute(
                "UPDATE conversations SET title=?2 WHERE id=?1 AND title='New chat'",
                params![conversation_id, make_title(content)],
            )?;
        }
        Ok(Message {
            id,
            conversation_id: conversation_id.into(),
            parent_id: parent_id.map(String::from),
            role: role.into(),
            content: content.into(),
            model: model.map(String::from),
            created_at: now,
            meta,
        })
    }

    pub fn get_message(&self, id: &str) -> Result<Message> {
        self.conn
            .lock()
            .query_row(
                &format!("SELECT {MSG_COLS} FROM messages WHERE id=?1"),
                [id],
                msg_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("message {id}")))
    }

    /// In-place update (streaming finish, "save without resend"). Does not create a branch.
    pub fn update_message(&self, id: &str, content: &str, meta: Option<Value>) -> Result<()> {
        let c = self.conn.lock();
        let n = c.execute(
            "UPDATE messages SET content=?2 WHERE id=?1",
            params![id, content],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("message {id}")));
        }
        if let Some(m) = meta {
            c.execute(
                "UPDATE messages SET meta=?2 WHERE id=?1",
                params![id, m.to_string()],
            )?;
        }
        Ok(())
    }

    /// Edit-and-resend: the edited text becomes a *sibling* of the original (same parent), so
    /// the old branch is kept and can be switched back to.
    pub fn edit_message_as_branch(&self, id: &str, content: &str) -> Result<Message> {
        let old = self.get_message(id)?;
        self.add_message(
            &old.conversation_id,
            old.parent_id.as_deref(),
            &old.role,
            content,
            old.model.as_deref(),
            old.meta.clone(),
        )
    }

    fn children_of(
        c: &rusqlite::Connection,
        conv: &str,
        parent: Option<&str>,
    ) -> Result<Vec<String>> {
        let sql = match parent {
            Some(_) => "SELECT id FROM messages WHERE conversation_id=?1 AND parent_id=?2 ORDER BY created_at, rowid",
            None => "SELECT id FROM messages WHERE conversation_id=?1 AND parent_id IS NULL AND ?2 IS NULL ORDER BY created_at, rowid",
        };
        let mut s = c.prepare(sql)?;
        let rows = s.query_map(params![conv, parent], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The current branch from the root to the current leaf, with sibling info for the UI's
    /// "< 2 / 3 >" switcher. Cycle-safe.
    pub fn current_path(&self, conversation_id: &str) -> Result<Vec<PathItem>> {
        let conv = self.get_conversation(conversation_id)?;
        let c = self.conn.lock();
        let mut chain: Vec<Message> = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = conv.current_message_id.clone();
        while let Some(id) = cur {
            if !seen.insert(id.clone()) {
                break;
            }
            let m = c
                .query_row(
                    &format!("SELECT {MSG_COLS} FROM messages WHERE id=?1"),
                    [&id],
                    msg_from_row,
                )
                .optional()?;
            let Some(m) = m else { break };
            cur = m.parent_id.clone();
            chain.push(m);
        }
        chain.reverse();
        let mut out = Vec::with_capacity(chain.len());
        for m in chain {
            let sibling_ids = Self::children_of(&c, conversation_id, m.parent_id.as_deref())?;
            let sibling_index = sibling_ids.iter().position(|s| *s == m.id).unwrap_or(0);
            out.push(PathItem {
                message: m,
                sibling_ids,
                sibling_index,
            });
        }
        Ok(out)
    }

    /// Messages from the root down to `message_id` (inclusive), oldest first.
    pub fn path_to(&self, message_id: &str) -> Result<Vec<Message>> {
        let c = self.conn.lock();
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = Some(message_id.to_string());
        while let Some(id) = cur {
            if !seen.insert(id.clone()) {
                break;
            }
            let m = c
                .query_row(
                    &format!("SELECT {MSG_COLS} FROM messages WHERE id=?1"),
                    [&id],
                    msg_from_row,
                )
                .optional()?
                .ok_or_else(|| Error::NotFound(format!("message {id}")))?;
            cur = m.parent_id.clone();
            chain.push(m);
        }
        chain.reverse();
        Ok(chain)
    }

    /// Makes `message_id` current, descending to the last child at each level so the newest
    /// continuation of that branch is shown.
    pub fn switch_branch(&self, message_id: &str) -> Result<()> {
        let m = self.get_message(message_id)?;
        let c = self.conn.lock();
        let mut cur = m.id.clone();
        let mut seen = HashSet::new();
        while seen.insert(cur.clone()) {
            let kids = Self::children_of(&c, &m.conversation_id, Some(&cur))?;
            match kids.last() {
                Some(k) => cur = k.clone(),
                None => break,
            }
        }
        c.execute(
            "UPDATE conversations SET current_message_id=?2 WHERE id=?1",
            params![m.conversation_id, cur],
        )?;
        Ok(())
    }

    /// Deletes a message and everything below it. If the current leaf was removed, the
    /// parent becomes current.
    pub fn delete_message_subtree(&self, id: &str) -> Result<()> {
        let m = self.get_message(id)?;
        let c = self.conn.lock();
        let mut stack = vec![m.id.clone()];
        let mut all = Vec::new();
        while let Some(x) = stack.pop() {
            if all.contains(&x) {
                continue;
            }
            stack.extend(Self::children_of(&c, &m.conversation_id, Some(&x))?);
            all.push(x);
        }
        for x in &all {
            c.execute("DELETE FROM messages WHERE id=?1", [x])?;
        }
        let cur: Option<String> = c.query_row(
            "SELECT current_message_id FROM conversations WHERE id=?1",
            [&m.conversation_id],
            |r| r.get(0),
        )?;
        if cur.is_some_and(|cur| all.contains(&cur)) {
            c.execute(
                "UPDATE conversations SET current_message_id=?2 WHERE id=?1",
                params![m.conversation_id, m.parent_id],
            )?;
        }
        Ok(())
    }

    /// Copies the path root → `message_id` into a new conversation (Open WebUI "fork").
    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<Conversation> {
        let src = self.get_conversation(conversation_id)?;
        let mut chain = Vec::new();
        {
            let c = self.conn.lock();
            let mut cur = Some(message_id.to_string());
            let mut seen = HashSet::new();
            while let Some(id) = cur {
                if !seen.insert(id.clone()) {
                    break;
                }
                let m: Message = c
                    .query_row(
                        &format!(
                            "SELECT {MSG_COLS} FROM messages WHERE id=?1 AND conversation_id=?2"
                        ),
                        params![id, conversation_id],
                        msg_from_row,
                    )
                    .optional()?
                    .ok_or_else(|| Error::NotFound(format!("message {id}")))?;
                cur = m.parent_id.clone();
                chain.push(m);
            }
        }
        chain.reverse();
        let new = self.create_conversation(
            &format!("{} (fork)", src.title.chars().take(60).collect::<String>()),
            src.folder_id.as_deref(),
            src.project_id.as_deref(),
            src.persona_id.as_deref(),
        )?;
        let mut parent: Option<String> = None;
        for m in chain {
            let added = self.add_message(
                &new.id,
                parent.as_deref(),
                &m.role,
                &m.content,
                m.model.as_deref(),
                m.meta,
            )?;
            parent = Some(added.id);
        }
        self.get_conversation(&new.id)
    }

    // ---------------------------------------------------- summary & citations
    /// Non-destructive compaction: everything up to `upto_message_id` stays visible in the UI but
    /// is sent to the model as `summary` instead.
    pub fn set_summary(&self, id: &str, summary: &str, upto_message_id: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE conversations SET summary=?2, summary_upto=?3 WHERE id=?1",
            params![id, summary, upto_message_id],
        )?;
        Ok(())
    }

    pub fn clear_summary(&self, id: &str) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE conversations SET summary=NULL, summary_upto=NULL WHERE id=?1",
            [id],
        )?;
        Ok(())
    }

    /// document id → citation number, persistent for the whole chat.
    pub fn get_citations(&self, id: &str) -> Result<BTreeMap<String, u32>> {
        let s: String = self
            .conn
            .lock()
            .query_row(
                "SELECT citations FROM conversations WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        Ok(serde_json::from_str(&s).unwrap_or_default())
    }

    pub fn set_citations(&self, id: &str, map: &BTreeMap<String, u32>) -> Result<()> {
        self.conn.lock().execute(
            "UPDATE conversations SET citations=?2 WHERE id=?1",
            params![id, serde_json::to_string(map)?],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------- search
    /// Searches titles and message text. Operators (Open WebUI style): `folder:name`,
    /// `pinned:true`, `archived:true`; everything else is matched as words.
    pub fn search_conversations(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>> {
        let mut words: Vec<&str> = Vec::new();
        let (mut folder, mut pinned, mut archived) = (None::<String>, false, false);
        for tok in query.split_whitespace() {
            if let Some(v) = tok.strip_prefix("folder:") {
                folder = Some(v.to_lowercase());
            } else if let Some(v) = tok.strip_prefix("pinned:") {
                pinned = v.eq_ignore_ascii_case("true");
            } else if let Some(v) = tok.strip_prefix("archived:") {
                archived = v.eq_ignore_ascii_case("true");
            } else {
                words.push(tok);
            }
        }
        let folders = self.list_folders()?;
        let folder_id = match &folder {
            Some(name) => match folders.iter().find(|f| f.name.to_lowercase() == *name) {
                Some(f) => Some(f.id.clone()),
                None => return Ok(vec![]),
            },
            None => None,
        };
        let candidates = self.list_conversations(&ConversationFilter {
            folder_id,
            archived,
            pinned_only: pinned,
            ..Default::default()
        })?;
        let text = words.join(" ");
        let limit = limit.clamp(1, 200);
        let Some(fts) = crate::rag::fts_query_public(&text) else {
            return Ok(candidates
                .into_iter()
                .take(limit)
                .map(|c| SearchResult {
                    snippet: String::new(),
                    conversation: c,
                })
                .collect());
        };
        // conversation id -> best snippet from message text
        let mut snippets: BTreeMap<String, String> = BTreeMap::new();
        {
            let c = self.conn.lock();
            let mut s = c.prepare(
                "SELECT m.conversation_id, snippet(messages_fts, 0, '', '', '…', 12) FROM messages_fts
                 JOIN messages m ON m.rowid = messages_fts.rowid WHERE messages_fts MATCH ?1 ORDER BY bm25(messages_fts) LIMIT 500",
            )?;
            let rows = s.query_map([&fts], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for r in rows {
                let (cid, snip) = r?;
                snippets.entry(cid).or_insert(snip);
            }
        }
        let needles: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
        let mut out = Vec::new();
        for conv in candidates {
            let title_hit = needles
                .iter()
                .any(|n| conv.title.to_lowercase().contains(n));
            if let Some(snip) = snippets.get(&conv.id) {
                out.push(SearchResult {
                    snippet: snip.clone(),
                    conversation: conv,
                });
            } else if title_hit {
                out.push(SearchResult {
                    snippet: String::new(),
                    conversation: conv,
                });
            }
            if out.len() >= limit {
                break;
            }
        }
        Ok(out)
    }

    // -------------------------------------------------------------- export
    /// Markdown of the current branch.
    pub fn export_markdown(&self, id: &str) -> Result<String> {
        let conv = self.get_conversation(id)?;
        let mut out = format!("# {}\n\n", conv.title);
        for item in self.current_path(id)? {
            let who = match item.message.role.as_str() {
                "user" => "You",
                "assistant" => "AiMitra",
                other => other,
            };
            out.push_str(&format!("## {who}\n\n{}\n\n", item.message.content));
        }
        Ok(out)
    }

    /// Complete tree as JSON (all branches), re-importable with [`Store::import_json`].
    pub fn export_json(&self, id: &str) -> Result<String> {
        let conv = self.get_conversation(id)?;
        let c = self.conn.lock();
        let mut s = c.prepare(&format!(
            "SELECT {MSG_COLS} FROM messages WHERE conversation_id=?1 ORDER BY created_at, rowid"
        ))?;
        let msgs: Vec<Message> = s
            .query_map([id], msg_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(serde_json::to_string_pretty(
            &json!({ "version": 1, "conversation": conv, "messages": msgs }),
        )?)
    }

    pub fn import_json(&self, json_text: &str) -> Result<Conversation> {
        let v: Value = serde_json::from_str(json_text)?;
        let conv: Conversation = serde_json::from_value(v["conversation"].clone())
            .map_err(|e| Error::Invalid(format!("not an AiMitra export: {e}")))?;
        let msgs: Vec<Message> = serde_json::from_value(v["messages"].clone())
            .map_err(|e| Error::Invalid(format!("bad messages: {e}")))?;
        let new = self.create_conversation(&conv.title, None, None, None)?;
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        let mut last = None;
        for m in msgs {
            let parent = m.parent_id.as_ref().and_then(|p| map.get(p)).cloned();
            let added = self.add_message(
                &new.id,
                parent.as_deref(),
                &m.role,
                &m.content,
                m.model.as_deref(),
                m.meta,
            )?;
            if conv.current_message_id.as_deref() == Some(m.id.as_str()) {
                last = Some(added.id.clone());
            }
            map.insert(m.id, added.id);
        }
        if let Some(l) = last {
            self.conn.lock().execute(
                "UPDATE conversations SET current_message_id=?2 WHERE id=?1",
                params![new.id, l],
            )?;
        }
        self.get_conversation(&new.id)
    }

    /// One-time import of chats saved by AiMitra ≤ 0.3 in the browser's localStorage:
    /// `[{id,title,createdAt,updatedAt,messages:[{role,content,timestamp,timing?}]}]`.
    /// Conversations whose id already exists are skipped, so it is safe to run twice.
    pub fn import_legacy(&self, legacy: &Value) -> Result<usize> {
        let list = legacy
            .as_array()
            .ok_or_else(|| Error::Invalid("expected a list of conversations".into()))?;
        let mut n = 0;
        for item in list {
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            {
                let c = self.conn.lock();
                let exists: i64 = c.query_row(
                    "SELECT count(*) FROM conversations WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )?;
                if exists > 0 {
                    continue;
                }
                let created = item["createdAt"].as_i64().unwrap_or_else(now_ms);
                let updated = item["updatedAt"].as_i64().unwrap_or(created);
                let title = item["title"].as_str().unwrap_or("Imported chat");
                c.execute(
                    "INSERT INTO conversations(id,title,created_at,updated_at) VALUES(?1,?2,?3,?4)",
                    params![id, title, created, updated],
                )?;
            }
            let mut parent: Option<String> = None;
            for m in item["messages"].as_array().into_iter().flatten() {
                let role = m["role"].as_str().unwrap_or("user");
                let content = m["content"].as_str().unwrap_or("");
                let meta = m
                    .get("timing")
                    .map(|t| json!({ "timing": t }))
                    .unwrap_or_else(|| json!({}));
                let added = self.add_message(id, parent.as_deref(), role, content, None, meta)?;
                if let Some(ts) = m["timestamp"].as_i64() {
                    self.conn.lock().execute(
                        "UPDATE messages SET created_at=?2 WHERE id=?1",
                        params![added.id, ts],
                    )?;
                }
                parent = Some(added.id);
            }
            if let Some(u) = item["updatedAt"].as_i64() {
                self.conn.lock().execute(
                    "UPDATE conversations SET updated_at=?2 WHERE id=?1",
                    params![id, u],
                )?;
            }
            n += 1;
        }
        Ok(n)
    }
}
