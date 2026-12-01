//! Tauri commands for the Workspace tab: project list, explorer, editor, snapshots, diff, Git and
//! the dev server. File logic lives in `workspace.rs`; this file only checks the project folder,
//! moves blocking work off the async runtime and manages the dev-server process.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use serde::Serialize;
use tauri::{Emitter, State};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Notify;

use crate::workspace::{self, DevPlan, DiffLine, Entry, GitStatus, SnapshotInfo};
use crate::{checked_project_dir, projects_root, scrub_env, AppState};

const AUTO_SNAPSHOT_GAP_MS: u64 = 120_000;
const MAX_LOG_LINE: usize = 2000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectEntry {
    name: String,
    path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotChange {
    path: String,
    kind: String,
}

/// Runs blocking file or process work without stalling the UI.
async fn blocking<T, F>(work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| format!("Background task failed: {e}"))?
}

/// Projects AiMitra created, newest first.
#[tauri::command]
pub async fn ws_list_projects() -> Result<Vec<ProjectEntry>, String> {
    blocking(|| {
        let root = projects_root();
        let mut items = Vec::new();
        if let Ok(read) = std::fs::read_dir(&root) {
            for item in read.flatten() {
                let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
                    continue;
                };
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    let modified = meta.modified().ok();
                    items.push((
                        modified,
                        ProjectEntry {
                            name: item.file_name().to_string_lossy().into_owned(),
                            path: item.path().display().to_string(),
                        },
                    ));
                }
            }
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.0));
        Ok(items.into_iter().map(|(_, p)| p).collect())
    })
    .await
}

#[tauri::command]
pub async fn ws_list_dir(dir: String, rel: String) -> Result<Vec<Entry>, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::list_dir(&root, &rel)).await
}

#[tauri::command]
pub async fn ws_read_file(dir: String, rel: String) -> Result<String, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::read_text(&root, &rel)).await
}

/// Saves a file. An automatic snapshot is taken first (at most once every two minutes) so a bad
/// edit can always be undone.
#[tauri::command]
pub async fn ws_write_file(dir: String, rel: String, content: String) -> Result<(), String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || {
        // Auto-snapshot is best effort: a project too large to snapshot must still be editable.
        let _ = workspace::snapshot_auto(&root, "before edit", AUTO_SNAPSHOT_GAP_MS);
        workspace::write_text(&root, &rel, &content)
    })
    .await
}

#[tauri::command]
pub async fn ws_create_file(dir: String, rel: String) -> Result<(), String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::create_file(&root, &rel)).await
}

#[tauri::command]
pub async fn ws_create_dir(dir: String, rel: String) -> Result<(), String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::create_dir(&root, &rel)).await
}

#[tauri::command]
pub async fn ws_rename(dir: String, from: String, to: String) -> Result<(), String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || {
        let _ = workspace::snapshot_auto(&root, "before rename", AUTO_SNAPSHOT_GAP_MS);
        workspace::rename(&root, &from, &to)
    })
    .await
}

/// Moves a file to the project's trash folder; nothing is permanently deleted.
#[tauri::command]
pub async fn ws_trash(dir: String, rel: String) -> Result<String, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::trash(&root, &rel)).await
}

#[tauri::command]
pub async fn ws_snapshot_create(dir: String, label: String) -> Result<SnapshotInfo, String> {
    let root = checked_project_dir(&dir)?;
    let label = if label.trim().is_empty() {
        "manual snapshot".to_string()
    } else {
        label
    };
    blocking(move || workspace::snapshot_create(&root, &label)).await
}

#[tauri::command]
pub async fn ws_snapshot_list(dir: String) -> Result<Vec<SnapshotInfo>, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::snapshot_list(&root)).await
}

#[tauri::command]
pub async fn ws_snapshot_restore(dir: String, id: String) -> Result<usize, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::snapshot_restore(&root, &id)).await
}

#[tauri::command]
pub async fn ws_snapshot_changes(dir: String, id: String) -> Result<Vec<SnapshotChange>, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || {
        Ok(workspace::snapshot_changes(&root, &id)?
            .into_iter()
            .map(|(path, kind)| SnapshotChange { path, kind })
            .collect())
    })
    .await
}

/// Diff of the file on disk against Git's HEAD (`against` = "head") or a snapshot id.
#[tauri::command]
pub async fn ws_diff(dir: String, rel: String, against: String) -> Result<Vec<DiffLine>, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || {
        let old = if against == "head" {
            workspace::git_head_text(&root, &rel)?
        } else {
            workspace::snapshot_read(&root, &against, &rel).unwrap_or_default()
        };
        let new = workspace::read_text(&root, &rel).unwrap_or_default();
        Ok(workspace::diff_lines(&old, &new, 3))
    })
    .await
}

/// Diff between the current file and text that has NOT been written yet (used to show the user
/// what Agent Mode wants to change before they approve it).
#[tauri::command]
pub async fn ws_preview_write(
    dir: String,
    rel: String,
    content: String,
) -> Result<Vec<DiffLine>, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || {
        let old = workspace::read_text(&root, &rel).unwrap_or_default();
        Ok(workspace::diff_lines(&old, &content, 3))
    })
    .await
}

#[tauri::command]
pub async fn ws_git_status(dir: String) -> Result<GitStatus, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::git_status(&root)).await
}

#[tauri::command]
pub async fn ws_git_init(dir: String) -> Result<(), String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::git_init(&root)).await
}

#[tauri::command]
pub async fn ws_git_commit(dir: String, message: String) -> Result<String, String> {
    let root = checked_project_dir(&dir)?;
    blocking(move || workspace::git_commit(&root, &message)).await
}

// -------------------------------------------------------------------------------------------
// Dev server
// -------------------------------------------------------------------------------------------

/// The one dev server AiMitra runs at a time.
pub struct DevServer {
    stop: Arc<Notify>,
    /// Process id of the running command (0 until it has started); used to kill it on quit.
    #[cfg_attr(not(windows), allow(dead_code))]
    pid: Arc<AtomicU32>,
    dir: String,
}

#[derive(Clone, Serialize)]
struct DevLog {
    line: String,
}

#[derive(Clone, Serialize)]
struct DevUrl {
    url: String,
}

#[derive(Clone, Serialize)]
struct DevExit {
    code: Option<i32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DevStatus {
    running: bool,
    dir: Option<String>,
}

fn free_local_port() -> Result<u16, String> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("Could not find a free port: {e}"))
}

fn resolve_program(plan: &DevPlan) -> Result<PathBuf, String> {
    if plan.program == "python" {
        crate::find_runner("python").ok_or_else(|| crate::missing_runner_message("python"))
    } else {
        which::which(&plan.program).map_err(|_| {
            "npm was not found. Install Node.js from nodejs.org, then restart AiMitra.".to_string()
        })
    }
}

#[cfg(windows)]
async fn kill_tree(pid: Option<u32>) {
    if let Some(pid) = pid {
        let mut cmd = tokio::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
        cmd.creation_flags(0x0800_0000);
        let _ = cmd.output().await;
    }
}

#[cfg(not(windows))]
async fn kill_tree(_pid: Option<u32>) {}

fn spawn_logger<R>(app: tauri::AppHandle, reader: R)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tauri::async_runtime::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        while let Ok(Some(mut line)) = lines.next_line().await {
            line.truncate(MAX_LOG_LINE);
            if let Some(url) = workspace::extract_local_url(&line) {
                let _ = app.emit("devserver:url", DevUrl { url });
            }
            let _ = app.emit("devserver:log", DevLog { line });
        }
    });
}

/// Runs a fixed command to completion while streaming its output (used for `npm install`).
async fn run_streamed(
    app: &tauri::AppHandle,
    program: PathBuf,
    args: Vec<String>,
    cwd: PathBuf,
    stop: Arc<Notify>,
) -> Result<bool, String> {
    let mut cmd = tokio::process::Command::new(program);
    scrub_env(&mut cmd);
    cmd.args(&args)
        .current_dir(&cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start the command: {e}"))?;
    let pid = child.id();
    if let Some(out) = child.stdout.take() {
        spawn_logger(app.clone(), out);
    }
    if let Some(err) = child.stderr.take() {
        spawn_logger(app.clone(), err);
    }
    tokio::select! {
        status = child.wait() => Ok(status.map(|s| s.success()).unwrap_or(false)),
        _ = stop.notified() => {
            kill_tree(pid).await;
            let _ = child.start_kill();
            let _ = child.wait().await;
            Ok(false)
        }
    }
}

/// Starts the project's dev server (fixed commands only: `npm run dev`, `npm start` or Python's
/// static server). Output is streamed as `devserver:log`; the first local URL as `devserver:url`.
#[tauri::command]
pub async fn ws_dev_start(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    dir: String,
    install: bool,
) -> Result<String, String> {
    let root = checked_project_dir(&dir)?;
    if state.dev_server.lock().is_some() {
        return Err("A dev server is already running. Stop it first.".to_string());
    }
    let plan = {
        let root = root.clone();
        blocking(move || Ok(workspace::detect_dev_plan(&root))).await?
    }
    .ok_or("AiMitra could not find how to serve this project (no package.json scripts and no index.html).")?;
    let program = resolve_program(&plan)?;
    let stop = Arc::new(Notify::new());
    let pid_slot = Arc::new(AtomicU32::new(0));
    {
        let mut slot = state.dev_server.lock();
        if slot.is_some() {
            return Err("A dev server is already running. Stop it first.".to_string());
        }
        *slot = Some(DevServer {
            stop: stop.clone(),
            pid: pid_slot.clone(),
            dir: dir.clone(),
        });
    }

    let mut args = plan.args.clone();
    if plan.needs_port {
        let port = match free_local_port() {
            Ok(p) => p,
            Err(e) => {
                state.dev_server.lock().take();
                return Err(e);
            }
        };
        args.insert(0, "-u".to_string());
        args.push(port.to_string());
        args.push("--bind".to_string());
        args.push("127.0.0.1".to_string());
    }

    let state_arc = state.inner().clone();
    let app2 = app.clone();
    let label = plan.label.clone();
    tauri::async_runtime::spawn(async move {
        let finish = |code: Option<i32>| {
            state_arc.dev_server.lock().take();
            let _ = app2.emit("devserver:exit", DevExit { code });
        };
        if install && plan.program == "npm" {
            let _ = app2.emit(
                "devserver:log",
                DevLog {
                    line: "> npm install".to_string(),
                },
            );
            match run_streamed(
                &app2,
                program.clone(),
                vec!["install".to_string()],
                root.clone(),
                stop.clone(),
            )
            .await
            {
                Ok(true) => {}
                Ok(false) => return finish(None),
                Err(e) => {
                    let _ = app2.emit("devserver:log", DevLog { line: e });
                    return finish(None);
                }
            }
        }
        let _ = app2.emit(
            "devserver:log",
            DevLog {
                line: format!("> {}", plan.label),
            },
        );
        let mut cmd = tokio::process::Command::new(&program);
        scrub_env(&mut cmd);
        cmd.args(&args)
            .current_dir(&root)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = app2.emit(
                    "devserver:log",
                    DevLog {
                        line: format!("Could not start: {e}"),
                    },
                );
                return finish(None);
            }
        };
        let pid = child.id();
        pid_slot.store(pid.unwrap_or(0), Ordering::SeqCst);
        if let Some(out) = child.stdout.take() {
            spawn_logger(app2.clone(), out);
        }
        if let Some(err) = child.stderr.take() {
            spawn_logger(app2.clone(), err);
        }
        let code = tokio::select! {
            status = child.wait() => status.ok().and_then(|s| s.code()),
            _ = stop.notified() => {
                kill_tree(pid).await;
                let _ = child.start_kill();
                let _ = child.wait().await;
                None
            }
        };
        finish(code);
    });
    Ok(format!("Starting {label} ..."))
}

#[tauri::command]
pub async fn ws_dev_stop(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let stop = state.dev_server.lock().as_ref().map(|s| s.stop.clone());
    if let Some(stop) = stop {
        stop.notify_one();
    }
    Ok(())
}

#[tauri::command]
pub async fn ws_dev_status(state: State<'_, Arc<AppState>>) -> Result<DevStatus, String> {
    let guard = state.dev_server.lock();
    Ok(DevStatus {
        running: guard.is_some(),
        dir: guard.as_ref().map(|s| s.dir.clone()),
    })
}

/// Called when AiMitra quits so no dev server is left running.
pub fn stop_dev_server(state: &AppState) {
    if let Some(server) = state.dev_server.lock().as_ref() {
        server.stop.notify_one();
        // The async task may not get time to run before the process exits, so kill directly.
        #[cfg(windows)]
        {
            let pid = server.pid.load(Ordering::SeqCst);
            if pid != 0 {
                let mut cmd = std::process::Command::new("taskkill");
                cmd.args(["/PID", &pid.to_string(), "/T", "/F"]);
                std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
                let _ = cmd.output();
            }
        }
    }
}

/// Opens a local dev-server address in the default browser. Only loopback http URLs are allowed.
#[tauri::command]
pub async fn ws_open_url(url: String) -> Result<(), String> {
    let safe = workspace::extract_local_url(&url)
        .filter(|u| *u == url)
        .ok_or("Only local (localhost) addresses can be opened from here.")?;
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", "start", "", &safe]);
        c.creation_flags(0x0800_0000);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = tokio::process::Command::new("open");
        c.arg(&safe);
        c
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("xdg-open");
        c.arg(&safe);
        c
    };
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not open the browser: {e}"))
}
