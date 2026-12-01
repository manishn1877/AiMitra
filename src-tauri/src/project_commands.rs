//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// Project intelligence (project-aware chat)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummaryDto {
    pub root: String,
    pub name: String,
    pub files: usize,
    pub chunks: usize,
    pub bytes: u64,
    pub languages: Vec<(String, usize)>,
    pub frameworks: Vec<String>,
    pub key_files: Vec<String>,
    pub skipped: usize,
    pub truncated: bool,
}

impl From<project_index::Summary> for ProjectSummaryDto {
    fn from(s: project_index::Summary) -> Self {
        Self {
            root: s.root,
            name: s.name,
            files: s.files,
            chunks: s.chunks,
            bytes: s.bytes,
            languages: s.languages,
            frameworks: s.frameworks,
            key_files: s.key_files,
            skipped: s.skipped,
            truncated: s.truncated,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectContextDto {
    /// Text to add to the question: overview plus relevant code with line numbers.
    pub context: String,
    /// The "path:start-end" references that were included.
    pub references: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRefreshDto {
    pub summary: ProjectSummaryDto,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

/// Scans the chosen folder (never the whole drive) and keeps the index in memory.
#[tauri::command]
pub async fn index_project(
    state: State<'_, Arc<AppState>>,
    dir: String,
) -> Result<ProjectSummaryDto, String> {
    let path = PathBuf::from(dir);
    let index = tokio::task::spawn_blocking(move || project_index::ProjectIndex::build(&path))
        .await
        .map_err(|e| format!("Indexing stopped unexpectedly: {e}"))??;
    let summary = ProjectSummaryDto::from(index.summary());
    *state.project.lock() = Some(index);
    Ok(summary)
}

/// Picks up added, changed and removed files without rebuilding everything.
#[tauri::command]
pub async fn refresh_project(state: State<'_, Arc<AppState>>) -> Result<ProjectRefreshDto, String> {
    let state_arc = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let mut guard = state_arc.project.lock();
        let index = guard.as_mut().ok_or("No project folder is selected.")?;
        let stats = index.refresh();
        Ok(ProjectRefreshDto {
            summary: index.summary().into(),
            added: stats.added,
            changed: stats.changed,
            removed: stats.removed,
        })
    })
    .await
    .map_err(|e| format!("Refreshing stopped unexpectedly: {e}"))?
}

/// The code from the project that is relevant to a question (empty when no project is selected).
#[tauri::command]
pub async fn project_context(
    state: State<'_, Arc<AppState>>,
    query: String,
    max_chars: Option<usize>,
) -> Result<Option<ProjectContextDto>, String> {
    let limit = max_chars.unwrap_or(6000).clamp(1500, 20_000);
    let guard = state.project.lock();
    Ok(guard.as_ref().map(|index| {
        let (context, references) = index.context_for(&query, limit);
        ProjectContextDto {
            context,
            references,
        }
    }))
}

#[tauri::command]
pub async fn clear_project(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    *state.project.lock() = None;
    Ok(())
}

pub fn extension_for(language: &str) -> &'static str {
    match language.trim().to_ascii_lowercase().as_str() {
        "python" | "py" | "python3" => "py",
        "javascript" | "js" | "node" | "mjs" => "js",
        "typescript" | "ts" => "ts",
        "tsx" => "tsx",
        "jsx" => "jsx",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "rust" | "rs" => "rs",
        "go" => "go",
        "java" => "java",
        "c" => "c",
        "cpp" | "c++" => "cpp",
        "csharp" | "cs" => "cs",
        "bash" | "sh" | "shell" => "sh",
        "powershell" | "ps1" => "ps1",
        "sql" => "sql",
        "yaml" | "yml" => "yml",
        _ => "txt",
    }
}

#[tauri::command]
pub async fn open_in_editor(language: String, code: String) -> Result<String, String> {
    if code.trim().is_empty() {
        return Err("There is no code to open.".to_string());
    }
    let dir = dirs::document_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("AiMitra Snippets");
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("snippet-{stamp}.{}", extension_for(&language)));
    tokio::fs::write(&path, code)
        .await
        .map_err(|e| format!("Could not save the file: {e}"))?;

    match which::which("code") {
        Ok(code_bin) => {
            let mut cmd = tokio::process::Command::new(code_bin);
            cmd.arg(&path);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
            cmd.spawn().map_err(|e| {
                format!("Saved {} but could not start VS Code: {e}", path.display())
            })?;
            Ok(format!("Opened in VS Code: {}", path.display()))
        }
        Err(_) => Ok(format!(
            "VS Code (the \"code\" command) was not found, so the file was only saved: {}",
            path.display()
        )),
    }
}
