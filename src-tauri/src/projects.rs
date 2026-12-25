//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// Projects: several files, VS Code, and running them
// ============================================================================

pub const MAX_PROJECT_FILES: usize = 40;
pub const MAX_PROJECT_FILE_BYTES: usize = 200_000;
pub const MAX_PROJECT_TOTAL_BYTES: usize = 1_000_000;

#[derive(Debug, Clone, Deserialize)]
pub struct ProjectFile {
    pub path: String,
    pub content: String,
}

pub fn projects_root() -> PathBuf {
    dirs::document_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("AiMitra Projects")
}

/// Turns a file name from the model into a safe relative path, or None if it could escape the
/// project folder (absolute path, drive letter, `..`, odd characters).
pub fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() || normalized.len() > 120 || normalized.starts_with('/') {
        return None;
    }
    let mut path = PathBuf::new();
    for part in normalized.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(['<', '>', ':', '"', '|', '?', '*']) || part.ends_with('.')
        {
            return None;
        }
        path.push(part);
    }
    if path.as_os_str().is_empty() {
        None
    } else {
        Some(path)
    }
}

pub fn sanitize_project_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches('-');
    if cleaned.is_empty() {
        "project".to_string()
    } else {
        cleaned.chars().take(40).collect()
    }
}

pub async fn save_project_internal(
    root: &Path,
    name: &str,
    files: &[ProjectFile],
) -> Result<PathBuf, String> {
    if files.is_empty() {
        return Err("There are no files to save.".to_string());
    }
    if files.len() > MAX_PROJECT_FILES {
        return Err(format!(
            "Too many files (the limit is {MAX_PROJECT_FILES})."
        ));
    }
    let mut total = 0_usize;
    let mut planned = Vec::new();
    for file in files {
        let relative = safe_relative_path(&file.path)
            .ok_or_else(|| format!("\"{}\" is not a safe file name.", file.path))?;
        if file.content.len() > MAX_PROJECT_FILE_BYTES {
            return Err(format!("\"{}\" is too large.", file.path));
        }
        total += file.content.len();
        planned.push((relative, &file.content));
    }
    if total > MAX_PROJECT_TOTAL_BYTES {
        return Err("The project is too large to save from the chat.".to_string());
    }

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = root.join(format!("{}-{stamp}", sanitize_project_name(name)));
    for (relative, content) in planned {
        let target = dir.join(&relative);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
        tokio::fs::write(&target, content)
            .await
            .map_err(|e| format!("Could not save {}: {e}", target.display()))?;
    }
    Ok(dir)
}

/// Saves the files of a reply into a new folder under Documents/AiMitra Projects.
#[tauri::command]
pub async fn save_project(name: String, files: Vec<ProjectFile>) -> Result<String, String> {
    let root = projects_root();
    let dir = save_project_internal(&root, &name, &files).await?;
    Ok(dir.display().to_string())
}

/// Accepts only folders that AiMitra created itself.
pub fn checked_project_dir(dir: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(dir);
    let root = projects_root();
    let canon = path
        .canonicalize()
        .map_err(|_| "That project folder no longer exists.".to_string())?;
    let canon_root = root
        .canonicalize()
        .map_err(|_| "The projects folder does not exist yet.".to_string())?;
    if canon.starts_with(&canon_root) && canon.is_dir() {
        Ok(canon)
    } else {
        Err("That folder is not an AiMitra project.".to_string())
    }
}

#[tauri::command]
pub async fn open_project_in_vscode(dir: String) -> Result<String, String> {
    let path = checked_project_dir(&dir)?;
    match which::which("code") {
        Ok(code_bin) => {
            let mut cmd = tokio::process::Command::new(code_bin);
            cmd.arg(&path);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            cmd.spawn().map_err(|e| {
                format!("Saved to {} but could not start VS Code: {e}", path.display())
            })?;
            Ok(format!("Opened the project in VS Code: {}", path.display()))
        }
        Err(_) => Err(format!(
            "Saved to {}, but the `code` command was not found. In VS Code press Ctrl+Shift+P and run \"Shell Command: Install 'code' command in PATH\", then try again.",
            path.display()
        )),
    }
}

#[derive(Debug, PartialEq)]
pub enum RunPlan {
    /// Commands run one after another in the project folder. The first word of each is the program.
    Commands(Vec<Vec<String>>),
    OpenInBrowser,
}

/// Decides how to run a file, by its extension. Only fixed, known commands are ever used.
pub fn plan_run(entry: &Path) -> Option<RunPlan> {
    let file = entry.display().to_string();
    let ext = entry.extension()?.to_string_lossy().to_ascii_lowercase();
    let with_file = |program: &str, before: &[&str]| -> Vec<String> {
        let mut v = vec![program.to_string()];
        v.extend(before.iter().map(|s| s.to_string()));
        v.push(file.clone());
        v
    };
    Some(match ext.as_str() {
        "py" => RunPlan::Commands(vec![with_file("python", &[])]),
        "js" | "mjs" => RunPlan::Commands(vec![with_file("node", &[])]),
        "java" => RunPlan::Commands(vec![with_file("java", &[])]),
        "go" => RunPlan::Commands(vec![with_file("go", &["run"])]),
        "ps1" => RunPlan::Commands(vec![with_file(
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"],
        )]),
        "c" => RunPlan::Commands(vec![
            vec![
                "gcc".into(),
                file.clone(),
                "-o".into(),
                "aimitra_app.exe".into(),
            ],
            vec![".\\aimitra_app.exe".into()],
        ]),
        "cpp" | "cc" => RunPlan::Commands(vec![
            vec![
                "g++".into(),
                file.clone(),
                "-o".into(),
                "aimitra_app.exe".into(),
            ],
            vec![".\\aimitra_app.exe".into()],
        ]),
        "html" | "htm" => RunPlan::OpenInBrowser,
        _ => return None,
    })
}

pub fn install_hint(program: &str) -> &'static str {
    match program {
        "python" => "Install Python from python.org",
        "node" => "Install Node.js from nodejs.org",
        "java" => "Install a JDK (for example Temurin from adoptium.net)",
        "go" => "Install Go from go.dev",
        "gcc" | "g++" => "Install a C/C++ compiler (for example MSYS2/MinGW)",
        _ => "Install it and make sure it is on your PATH",
    }
}

pub fn project_run_script(dir: &Path, programs: &[(PathBuf, Vec<String>)], title: &str) -> String {
    let esc = |t: &str| t.replace('%', "%%");
    let mut script = format!(
        "@echo off\r\ntitle {title}\r\ncd /d \"{}\"\r\n",
        esc(&dir.display().to_string())
    );
    for (program, args) in programs {
        let mut line = format!("\"{}\"", esc(&program.display().to_string()));
        for arg in args {
            line.push_str(&format!(" \"{}\"", esc(arg)));
        }
        script.push_str(&line);
        script.push_str("\r\nif errorlevel 1 goto finished\r\n");
    }
    script.push_str(":finished\r\necho.\r\necho [AiMitra] Finished. Press any key to close this window.\r\npause >nul\r\n");
    script
}

/// Runs one file of a saved project: scripts in a console window, web pages in your browser.
#[tauri::command]
pub async fn run_project(
    state: State<'_, Arc<AppState>>,
    dir: String,
    entry: String,
) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err("Running projects is only available on Windows for now. Open the folder in VS Code instead.".to_string());
    }
    let project = checked_project_dir(&dir)?;
    let relative = safe_relative_path(&entry).ok_or("That file name is not safe.")?;
    let full = project.join(&relative);
    if !full.is_file() {
        return Err(format!(
            "{} was not found in the project.",
            relative.display()
        ));
    }
    let plan = plan_run(&relative).ok_or_else(|| {
        format!(
            "AiMitra cannot run {} files yet.",
            relative
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default()
        )
    })?;

    match plan {
        RunPlan::OpenInBrowser => {
            // Explorer takes the path as it is; `cmd /C start` would treat `&` in a name as a command.
            let mut cmd = tokio::process::Command::new("explorer");
            scrub_env(&mut cmd);
            cmd.arg(&full);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            cmd.spawn()
                .map_err(|e| format!("Could not open the browser: {e}"))?;
            Ok("Opened in your browser.".to_string())
        }
        RunPlan::Commands(commands) => {
            crate::consent::require_code_execution(
                state.settings.read().await.allow_code_execution,
            )?;
            let mut resolved = Vec::new();
            for command in commands {
                let name = command[0].clone();
                let program = if name.starts_with('.') {
                    PathBuf::from(&name)
                } else if name == "python" {
                    find_runner("python").ok_or_else(|| missing_runner_message("python"))?
                } else {
                    which::which(&name)
                        .map_err(|_| format!("`{name}` was not found. {}.", install_hint(&name)))?
                };
                resolved.push((program, command[1..].to_vec()));
            }
            let script = project.join(".aimitra-run.bat");
            tokio::fs::write(
                &script,
                project_run_script(&project, &resolved, "AiMitra - project"),
            )
            .await
            .map_err(|e| format!("Could not write the launcher: {e}"))?;
            let mut cmd = tokio::process::Command::new("cmd");
            scrub_env(&mut cmd);
            cmd.arg("/C").arg("start").arg("AiMitra").arg(&script);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            cmd.spawn()
                .map_err(|e| format!("Could not open a terminal window: {e}"))?;
            Ok("Running in a terminal window.".to_string())
        }
    }
}
