use serde_json::json;

use super::*;
use crate::providers::{ProviderConfig, ProviderKind};

fn store() -> Store {
    Store::open_memory().unwrap()
}

fn chat(s: &Store) -> (Conversation, Message, Message) {
    let c = s.create_conversation("", None, None, None).unwrap();
    let u = s
        .add_message(
            &c.id,
            None,
            "user",
            "How do I reverse a string in Rust?",
            None,
            json!({}),
        )
        .unwrap();
    let a = s
        .add_message(
            &c.id,
            Some(&u.id),
            "assistant",
            "Use chars().rev().",
            Some("p::m"),
            json!({}),
        )
        .unwrap();
    (c, u, a)
}

#[test]
fn first_user_message_titles_the_chat_and_path_is_linear() {
    let s = store();
    let (c, u, a) = chat(&s);
    assert_eq!(
        s.get_conversation(&c.id).unwrap().title,
        "How do I reverse a string in Rust?"
    );
    let p = s.current_path(&c.id).unwrap();
    assert_eq!(
        p.iter().map(|i| i.message.id.clone()).collect::<Vec<_>>(),
        vec![u.id, a.id]
    );
    assert!(p
        .iter()
        .all(|i| i.sibling_ids.len() == 1 && i.sibling_index == 0));
}

#[test]
fn regenerate_and_edit_create_branches_that_can_be_switched() {
    let s = store();
    let (c, u, a1) = chat(&s);
    // regenerate = second assistant reply under the same user message
    let a2 = s
        .add_message(
            &c.id,
            Some(&u.id),
            "assistant",
            "Alternative answer",
            None,
            json!({}),
        )
        .unwrap();
    let p = s.current_path(&c.id).unwrap();
    assert_eq!(p[1].message.id, a2.id);
    assert_eq!((p[1].sibling_index, p[1].sibling_ids.len()), (1, 2));
    s.switch_branch(&a1.id).unwrap();
    assert_eq!(
        s.current_path(&c.id).unwrap()[1].message.content,
        "Use chars().rev()."
    );

    // edit the user message: new sibling at the root, old branch preserved
    let u2 = s
        .edit_message_as_branch(&u.id, "How do I reverse a Vec?")
        .unwrap();
    assert_eq!(u2.parent_id, None);
    let p = s.current_path(&c.id).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].sibling_index, p[0].sibling_ids.len()), (1, 2));
    // switching back to the original lands on its newest continuation (a2)
    s.switch_branch(&u.id).unwrap();
    let p = s.current_path(&c.id).unwrap();
    assert_eq!(p.last().unwrap().message.id, a2.id);
}

#[test]
fn update_in_place_and_delete_subtree() {
    let s = store();
    let (c, u, a) = chat(&s);
    s.update_message(
        &a.id,
        "Edited in place",
        Some(json!({"timing": {"tps": 12.5}})),
    )
    .unwrap();
    let m = s.get_message(&a.id).unwrap();
    assert_eq!(m.content, "Edited in place");
    assert_eq!(m.meta["timing"]["tps"], 12.5);
    s.delete_message_subtree(&a.id).unwrap();
    let p = s.current_path(&c.id).unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].message.id, u.id, "current falls back to the parent");
    assert!(s.get_message(&a.id).is_err());
    assert!(s
        .add_message(&c.id, Some("nope"), "user", "x", None, json!({}))
        .is_err());
    assert!(s
        .add_message(&c.id, None, "hacker", "x", None, json!({}))
        .is_err());
}

#[test]
fn fork_copies_only_the_path() {
    let s = store();
    let (c, u, a) = chat(&s);
    s.add_message(
        &c.id,
        Some(&u.id),
        "assistant",
        "other branch",
        None,
        json!({}),
    )
    .unwrap();
    let f = s.fork_conversation(&c.id, &a.id).unwrap();
    assert_ne!(f.id, c.id);
    let p = s.current_path(&f.id).unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[1].message.content, "Use chars().rev().");
    assert!(p.iter().all(|i| i.sibling_ids.len() == 1));
}

#[test]
fn delete_cascades_messages_and_search_index() {
    let s = store();
    let (c, _, _) = chat(&s);
    assert_eq!(s.search_conversations("reverse", 10).unwrap().len(), 1);
    s.delete_conversation(&c.id).unwrap();
    assert!(s.search_conversations("reverse", 10).unwrap().is_empty());
    let n: i64 = s
        .with_conn(|c| {
            Ok(
                c.query_row("SELECT count(*) FROM messages", [], |r| r.get(0))
                    .unwrap(),
            )
        })
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn search_by_text_title_and_operators() {
    let s = store();
    let f = s.create_folder("Work", None).unwrap();
    let a = s
        .create_conversation("Quarterly planning", Some(&f.id), None, None)
        .unwrap();
    s.add_message(
        &a.id,
        None,
        "user",
        "Draft the roadmap for Kubernetes migration",
        None,
        json!({}),
    )
    .unwrap();
    let (b, _, _) = chat(&s);
    s.set_conversation_flag(&b.id, Some(true), None).unwrap();

    let r = s.search_conversations("kubernetes", 10).unwrap();
    assert_eq!(r.len(), 1);
    assert!(r[0].snippet.to_lowercase().contains("kubernetes"));
    assert_eq!(
        s.search_conversations("quarterly", 10).unwrap().len(),
        1,
        "title match"
    );
    assert_eq!(s.search_conversations("folder:work", 10).unwrap().len(), 1);
    assert_eq!(
        s.search_conversations("folder:work reverse", 10)
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        s.search_conversations("folder:missing", 10).unwrap().len(),
        0
    );
    assert_eq!(
        s.search_conversations("pinned:true", 10).unwrap()[0]
            .conversation
            .id,
        b.id
    );
    for hostile in ["\"", "*", "NEAR(", "a AND", "'; DROP TABLE messages;--"] {
        assert!(s.search_conversations(hostile, 10).is_ok(), "{hostile}");
    }
}

#[test]
fn folders_keep_chats_when_deleted() {
    let s = store();
    let f = s.create_folder("  Ideas ", None).unwrap();
    assert_eq!(f.name, "Ideas");
    assert!(s.create_folder("   ", None).is_err());
    let c = s.create_conversation("x", Some(&f.id), None, None).unwrap();
    s.delete_folder(&f.id).unwrap();
    assert_eq!(s.get_conversation(&c.id).unwrap().folder_id, None);
    assert!(s.delete_folder(&f.id).is_err());
}

#[test]
fn list_filters_and_order() {
    let s = store();
    let a = s
        .create_conversation("a", None, Some("proj"), None)
        .unwrap();
    let b = s.create_conversation("b", None, None, None).unwrap();
    s.set_conversation_flag(&a.id, Some(true), None).unwrap();
    let all = s
        .list_conversations(&ConversationFilter::default())
        .unwrap();
    assert_eq!(all[0].id, a.id, "pinned first");
    assert_eq!(
        s.list_conversations(&ConversationFilter {
            project_id: Some("proj".into()),
            ..Default::default()
        })
        .unwrap()
        .len(),
        1
    );
    s.set_conversation_flag(&b.id, None, Some(true)).unwrap();
    assert_eq!(
        s.list_conversations(&ConversationFilter::default())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        s.list_conversations(&ConversationFilter {
            archived: true,
            ..Default::default()
        })
        .unwrap()
        .len(),
        1
    );
    s.rename_conversation(&a.id, "  New   name ").unwrap();
    assert_eq!(s.get_conversation(&a.id).unwrap().title, "New name");
    assert!(s.rename_conversation(&a.id, "  ").is_err());
}

#[test]
fn export_markdown_json_roundtrip_keeps_all_branches() {
    let s = store();
    let (c, u, _) = chat(&s);
    s.add_message(&c.id, Some(&u.id), "assistant", "second", None, json!({}))
        .unwrap();
    let md = s.export_markdown(&c.id).unwrap();
    assert!(
        md.starts_with("# How do I reverse")
            && md.contains("## You")
            && md.contains("## AiMitra")
            && md.contains("second")
    );
    let j = s.export_json(&c.id).unwrap();
    let imported = s.import_json(&j).unwrap();
    let p = s.current_path(&imported.id).unwrap();
    assert_eq!(p.last().unwrap().message.content, "second");
    assert_eq!(p[1].sibling_ids.len(), 2, "both branches survive");
    assert!(s.import_json("{\"nope\":1}").is_err());
}

#[test]
fn legacy_localstorage_import_is_idempotent() {
    let s = store();
    let legacy = json!([{
        "id": "old-1", "title": "Old chat", "createdAt": 1000, "updatedAt": 2000,
        "messages": [
            {"id":"m1","role":"user","content":"hello","timestamp":1000},
            {"id":"m2","role":"assistant","content":"hi","timestamp":1500,"timing":{"tokens_per_second":9.0}}
        ]
    }]);
    assert_eq!(s.import_legacy(&legacy).unwrap(), 1);
    assert_eq!(s.import_legacy(&legacy).unwrap(), 0);
    let c = s.get_conversation("old-1").unwrap();
    assert_eq!((c.title.as_str(), c.updated_at), ("Old chat", 2000));
    let p = s.current_path("old-1").unwrap();
    assert_eq!(p.len(), 2);
    assert_eq!(p[1].message.meta["timing"]["tokens_per_second"], 9.0);
    assert_eq!(p[0].message.created_at, 1000);
    assert!(s.import_legacy(&json!({"x":1})).is_err());
}

#[test]
fn summary_watermark_and_citation_map_persist() {
    let s = store();
    let (c, u, _) = chat(&s);
    s.set_summary(&c.id, "We discussed reversing strings.", &u.id)
        .unwrap();
    let got = s.get_conversation(&c.id).unwrap();
    assert_eq!(got.summary_upto.as_deref(), Some(u.id.as_str()));
    s.clear_summary(&c.id).unwrap();
    assert!(s.get_conversation(&c.id).unwrap().summary.is_none());
    let mut m = std::collections::BTreeMap::new();
    m.insert("doc-1".to_string(), 1u32);
    s.set_citations(&c.id, &m).unwrap();
    assert_eq!(s.get_citations(&c.id).unwrap(), m);
}

#[test]
fn personas_providers_settings() {
    let s = store();
    let p = s
        .save_persona(&PersonaInput {
            name: "Reviewer".into(),
            system_prompt: "Be strict.".into(),
            params: json!({"temperature": 0.2}),
            ..Default::default()
        })
        .unwrap();
    let p2 = s
        .save_persona(&PersonaInput {
            id: Some(p.id.clone()),
            name: "Reviewer 2".into(),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(p2.id, p.id);
    assert_eq!(s.list_personas().unwrap().len(), 1);
    assert!(s.save_persona(&PersonaInput::default()).is_err());
    let c = s.create_conversation("x", None, None, Some(&p.id)).unwrap();
    s.delete_persona(&p.id).unwrap();
    assert_eq!(s.get_conversation(&c.id).unwrap().persona_id, None);

    let mut cfg = ProviderConfig::presets()
        .into_iter()
        .next()
        .expect("presets exist");
    cfg.api_key = Some("sk-secret-value".into());
    s.save_provider(&cfg).unwrap();
    let back = s.list_providers().unwrap();
    assert_eq!(back.len(), 1);
    assert!(
        back[0].api_key.is_none(),
        "keys are never written to the database"
    );
    let raw: String = s
        .with_conn(|c| {
            Ok(c.query_row(
                "SELECT group_concat(id||name||kind||base_url||extra_headers) FROM providers",
                [],
                |r| r.get(0),
            )
            .unwrap())
        })
        .unwrap();
    assert!(!raw.contains("sk-secret-value"));
    let mut bad = cfg.clone();
    bad.base_url = "file:///etc/passwd".into();
    assert!(s.save_provider(&bad).is_err());
    bad.kind = ProviderKind::Ollama;
    bad.base_url = "nonsense".into();
    assert!(s.save_provider(&bad).is_err());

    s.set_setting("theme", &json!("dark")).unwrap();
    s.set_setting("theme", &json!("light")).unwrap();
    assert_eq!(s.get_setting("theme").unwrap().unwrap(), json!("light"));
    assert!(s.get_setting("missing").unwrap().is_none());
}

#[test]
fn data_survives_reopen_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/aimitra.db");
    let id = {
        let s = Store::open(&path).unwrap();
        chat(&s).0.id
    };
    let s = Store::open(&path).unwrap();
    assert_eq!(s.current_path(&id).unwrap().len(), 2);
}

#[test]
fn rag_tables_share_the_database_and_tool_log_persists() {
    use crate::mcp::{LogDecision, LogSink, ToolLogEntry};
    let s = store();
    let doc = s
        .with_conn(|c| {
            crate::rag::index::ingest_text(
                c,
                "Notes",
                "alpha beta gamma",
                "global",
                &Default::default(),
            )
        })
        .unwrap();
    assert_eq!(doc.chunk_count, 1);
    let m = s
        .with_conn(|c| crate::rag::memory::create(c, "global", "fact", "likes tea", "user"))
        .unwrap();
    assert_eq!(m.status, "active");
    s.record(&ToolLogEntry {
        id: 1,
        ts: 5,
        server: "s".into(),
        tool: "t".into(),
        args_preview: "{}".into(),
        decision: LogDecision::AllowOnce,
        ok: true,
        duration_ms: 3,
        result_preview: "ok".into(),
    });
    let l = s.tool_log_recent(10).unwrap();
    assert_eq!(l[0]["decision"], "allow_once");
}

#[test]
fn path_to_walks_from_root() {
    let s = store();
    let (c, u, a) = chat(&s);
    let other = s
        .add_message(&c.id, Some(&u.id), "assistant", "alt", None, json!({}))
        .unwrap();
    let p = s.path_to(&a.id).unwrap();
    assert_eq!(
        p.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
        vec![u.id.clone(), a.id]
    );
    assert_eq!(s.path_to(&other.id).unwrap().len(), 2);
    assert!(s.path_to("nope").is_err());
}
