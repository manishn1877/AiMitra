//! Thin Tauri wrappers over the core store: conversations, folders, branches, personas,
//! settings and memory management. No logic lives here.

use std::sync::Arc;

use aimitra_core::rag::memory::{self, Memory, MemoryFilter};
use aimitra_core::store::{
    Conversation, ConversationFilter, Folder, Message, PathItem, Persona, PersonaInput,
    SearchResult,
};
use serde_json::Value;
use tauri::State;

use crate::hub::{s, Hub};

type H<'a> = State<'a, Arc<Hub>>;

// ------------------------------------------------------------ conversations
#[tauri::command]
pub fn conv_list(hub: H, filter: Option<ConversationFilter>) -> Result<Vec<Conversation>, String> {
    hub.store
        .list_conversations(&filter.unwrap_or_default())
        .map_err(s)
}

#[tauri::command]
pub fn conv_create(
    hub: H,
    title: Option<String>,
    folder_id: Option<String>,
    project_id: Option<String>,
    persona_id: Option<String>,
) -> Result<Conversation, String> {
    hub.store
        .create_conversation(
            title.as_deref().unwrap_or(""),
            folder_id.as_deref(),
            project_id.as_deref(),
            persona_id.as_deref(),
        )
        .map_err(s)
}

#[tauri::command]
pub fn conv_get(hub: H, id: String) -> Result<Conversation, String> {
    hub.store.get_conversation(&id).map_err(s)
}

/// The current branch with sibling info for the "‹ 2/3 ›" switcher.
#[tauri::command]
pub fn conv_path(hub: H, id: String) -> Result<Vec<PathItem>, String> {
    hub.store.current_path(&id).map_err(s)
}

#[tauri::command]
pub fn conv_rename(hub: H, id: String, title: String) -> Result<(), String> {
    hub.store.rename_conversation(&id, &title).map_err(s)
}

#[tauri::command]
pub fn conv_delete(hub: H, id: String) -> Result<(), String> {
    hub.store.delete_conversation(&id).map_err(s)
}

#[tauri::command]
pub fn conv_delete_all(hub: H) -> Result<usize, String> {
    hub.store.delete_all_conversations().map_err(s)
}

#[tauri::command]
pub fn conv_set_flags(
    hub: H,
    id: String,
    pinned: Option<bool>,
    archived: Option<bool>,
) -> Result<(), String> {
    hub.store
        .set_conversation_flag(&id, pinned, archived)
        .map_err(s)
}

/// Moves a chat into a folder (`folderId` null = top level). Other links are set the same way.
#[tauri::command]
pub fn conv_move(hub: H, id: String, folder_id: Option<String>) -> Result<(), String> {
    hub.store
        .set_conversation_links(&id, Some(folder_id.as_deref()), None, None, None)
        .map_err(s)
}

#[tauri::command]
pub fn conv_set_project(hub: H, id: String, project_id: Option<String>) -> Result<(), String> {
    hub.store
        .set_conversation_links(&id, None, None, None, Some(project_id.as_deref()))
        .map_err(s)
}

#[tauri::command]
pub fn conv_set_persona(hub: H, id: String, persona_id: Option<String>) -> Result<(), String> {
    hub.store
        .set_conversation_links(&id, None, Some(persona_id.as_deref()), None, None)
        .map_err(s)
}

#[tauri::command]
pub fn conv_search(
    hub: H,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<SearchResult>, String> {
    hub.store
        .search_conversations(&query, limit.unwrap_or(40))
        .map_err(s)
}

#[tauri::command]
pub fn conv_fork(hub: H, id: String, message_id: String) -> Result<Conversation, String> {
    hub.store.fork_conversation(&id, &message_id).map_err(s)
}

#[tauri::command]
pub fn conv_switch_branch(hub: H, message_id: String) -> Result<(), String> {
    hub.store.switch_branch(&message_id).map_err(s)
}

#[tauri::command]
pub fn message_update(hub: H, id: String, content: String) -> Result<(), String> {
    hub.store.update_message(&id, &content, None).map_err(s)
}

#[tauri::command]
pub fn message_delete(hub: H, id: String) -> Result<(), String> {
    hub.store.delete_message_subtree(&id).map_err(s)
}

/// Adds an assistant note (for example the output of "run code after each reply") under the
/// current end of the conversation. Notes are marked in `meta` so the UI can style them.
#[tauri::command]
pub fn message_append_note(
    hub: H,
    conversation_id: String,
    content: String,
) -> Result<Message, String> {
    let conv = hub.store.get_conversation(&conversation_id).map_err(s)?;
    hub.store
        .add_message(
            &conversation_id,
            conv.current_message_id.as_deref(),
            "assistant",
            &content,
            Some("aimitra"),
            serde_json::json!({ "note": true }),
        )
        .map_err(s)
}

#[tauri::command]
pub fn message_get(hub: H, id: String) -> Result<Message, String> {
    hub.store.get_message(&id).map_err(s)
}

/// `format`: "markdown" (current branch) or "json" (all branches, re-importable).
#[tauri::command]
pub fn conv_export(hub: H, id: String, format: String) -> Result<String, String> {
    match format.as_str() {
        "json" => hub.store.export_json(&id).map_err(s),
        _ => hub.store.export_markdown(&id).map_err(s),
    }
}

#[tauri::command]
pub fn conv_import_json(hub: H, json_text: String) -> Result<Conversation, String> {
    hub.store.import_json(&json_text).map_err(s)
}

/// One-time import of chats the older version kept in the browser's localStorage.
#[tauri::command]
pub fn conv_import_legacy(hub: H, conversations: Value) -> Result<usize, String> {
    hub.store.import_legacy(&conversations).map_err(s)
}

// ----------------------------------------------------------------- folders
#[tauri::command]
pub fn folder_list(hub: H) -> Result<Vec<Folder>, String> {
    hub.store.list_folders().map_err(s)
}
#[tauri::command]
pub fn folder_create(hub: H, name: String, parent_id: Option<String>) -> Result<Folder, String> {
    hub.store
        .create_folder(&name, parent_id.as_deref())
        .map_err(s)
}
#[tauri::command]
pub fn folder_rename(hub: H, id: String, name: String) -> Result<(), String> {
    hub.store.rename_folder(&id, &name).map_err(s)
}
#[tauri::command]
pub fn folder_delete(hub: H, id: String) -> Result<(), String> {
    hub.store.delete_folder(&id).map_err(s)
}

// ---------------------------------------------------- personas & settings
#[tauri::command]
pub fn persona_list(hub: H) -> Result<Vec<Persona>, String> {
    hub.store.list_personas().map_err(s)
}
#[tauri::command]
pub fn persona_save(hub: H, persona: PersonaInput) -> Result<Persona, String> {
    hub.store.save_persona(&persona).map_err(s)
}
#[tauri::command]
pub fn persona_delete(hub: H, id: String) -> Result<(), String> {
    hub.store.delete_persona(&id).map_err(s)
}

#[tauri::command]
pub fn setting_get(hub: H, key: String) -> Result<Option<Value>, String> {
    hub.store.get_setting(&key).map_err(s)
}
#[tauri::command]
pub fn setting_set(hub: H, key: String, value: Value) -> Result<(), String> {
    hub.store.set_setting(&key, &value).map_err(s)
}

// ------------------------------------------------------------------ memory
#[tauri::command]
pub fn memory_list(hub: H, filter: Option<MemoryFilter>) -> Result<Vec<Memory>, String> {
    hub.store
        .with_conn(|c| memory::list(c, &filter.unwrap_or_default()))
        .map_err(s)
}
#[tauri::command]
pub fn memory_create(
    hub: H,
    content: String,
    kind: Option<String>,
    scope: Option<String>,
) -> Result<Memory, String> {
    hub.store
        .with_conn(|c| {
            memory::create(
                c,
                scope.as_deref().unwrap_or("global"),
                kind.as_deref().unwrap_or("fact"),
                &content,
                "user",
            )
        })
        .map_err(s)
}
#[tauri::command]
pub fn memory_update(
    hub: H,
    id: String,
    content: Option<String>,
    kind: Option<String>,
) -> Result<Memory, String> {
    hub.store
        .with_conn(|c| memory::update(c, &id, kind.as_deref(), content.as_deref()))
        .map_err(s)
}
#[tauri::command]
pub fn memory_delete(hub: H, id: String) -> Result<(), String> {
    hub.store.with_conn(|c| memory::delete(c, &id)).map_err(s)
}
#[tauri::command]
pub fn memory_delete_all(hub: H, scope: Option<String>) -> Result<usize, String> {
    hub.store
        .with_conn(|c| memory::delete_all(c, scope.as_deref()))
        .map_err(s)
}
#[tauri::command]
pub fn memory_approve(hub: H, id: String) -> Result<Memory, String> {
    hub.store.with_conn(|c| memory::approve(c, &id)).map_err(s)
}
#[tauri::command]
pub fn memory_reject(hub: H, id: String) -> Result<(), String> {
    hub.store.with_conn(|c| memory::reject(c, &id)).map_err(s)
}
#[tauri::command]
pub fn memory_set_enabled(hub: H, id: String, enabled: bool) -> Result<Memory, String> {
    hub.store
        .with_conn(|c| memory::set_enabled(c, &id, enabled))
        .map_err(s)
}
#[tauri::command]
pub fn memory_set_pinned(hub: H, id: String, pinned: bool) -> Result<Memory, String> {
    hub.store
        .with_conn(|c| memory::set_pinned(c, &id, pinned))
        .map_err(s)
}
#[tauri::command]
pub fn memory_export(hub: H) -> Result<String, String> {
    hub.store.with_conn(memory::export_json).map_err(s)
}
#[tauri::command]
pub fn memory_import(hub: H, json_text: String) -> Result<usize, String> {
    hub.store
        .with_conn(|c| memory::import_json(c, &json_text))
        .map_err(s)
}
