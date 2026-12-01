//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// Code runner (user-initiated "Run" and "Open in VS Code" buttons)
// ============================================================================

pub const MAX_RUN_OUTPUT_BYTES: usize = 64 * 1024;
pub const MAX_RUN_CODE_BYTES: usize = 256 * 1024;
pub const RUN_TIMEOUT: Duration = Duration::from_secs(15);

#[cfg(windows)]
pub const PYTHON_CANDIDATES: &[&str] = &["python", "py"];
#[cfg(not(windows))]
pub const PYTHON_CANDIDATES: &[&str] = &["python3", "python"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
}

/// Keep in sync with `runnableLanguage` in src/lib/messageParts.ts.
pub fn normalize_language(language: &str) -> Option<&'static str> {
    match language.trim().to_ascii_lowercase().as_str() {
        "python" | "py" | "python3" => Some("python"),
        "javascript" | "js" | "node" | "mjs" => Some("javascript"),
        _ => None,
    }
}

/// Keeps secrets (API keys, tokens, passwords) from the environment out of programs that
/// AiMitra starts for the user, such as generated code, terminals and dev servers.
pub(crate) fn scrub_env(cmd: &mut tokio::process::Command) {
    for name in exec_policy::names_to_strip(std::env::vars().map(|(k, _)| k)) {
        cmd.env_remove(name);
    }
}

pub fn find_runner(language: &str) -> Option<PathBuf> {
    let candidates: &[&str] = match language {
        "python" => PYTHON_CANDIDATES,
        _ => &["node"],
    };
    candidates.iter().find_map(|name| which::which(name).ok())
}

pub fn missing_runner_message(language: &str) -> String {
    if language == "python" {
        "Python was not found. Install it from python.org (tick \"Add python.exe to PATH\"), then restart AiMitra.".to_string()
    } else {
        "Node.js was not found. Install it from nodejs.org, then restart AiMitra.".to_string()
    }
}

pub fn lossy_truncated(bytes: &[u8]) -> String {
    if bytes.len() <= MAX_RUN_OUTPUT_BYTES {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        format!(
            "{}\n... output truncated ({} bytes in total)",
            String::from_utf8_lossy(&bytes[..MAX_RUN_OUTPUT_BYTES]),
            bytes.len()
        )
    }
}

pub async fn run_code_internal(
    language: &str,
    code: &str,
    limit: Duration,
) -> Result<RunResult, String> {
    let lang = normalize_language(language).ok_or_else(|| {
        format!("Running {language} code is not supported yet. Supported: Python and JavaScript.")
    })?;
    if code.trim().is_empty() {
        return Err("There is no code to run.".to_string());
    }
    if code.len() > MAX_RUN_CODE_BYTES {
        return Err("This code is too large to run from the chat.".to_string());
    }
    let runner = find_runner(lang).ok_or_else(|| missing_runner_message(lang))?;
    let extension = if lang == "python" { "py" } else { "js" };

    let dir = std::env::temp_dir()
        .join("aimitra-run")
        .join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Could not create a temporary folder: {e}"))?;
    let file = dir.join(format!("snippet.{extension}"));
    tokio::fs::write(&file, code)
        .await
        .map_err(|e| format!("Could not write the temporary file: {e}"))?;

    let mut cmd = tokio::process::Command::new(&runner);
    scrub_env(&mut cmd);
    cmd.arg(&file)
        .current_dir(&dir)
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            return Err(format!("Could not start {}: {e}", runner.display()));
        }
    };

    // If the timeout fires, the future (and the child it owns) is dropped and
    // kill_on_drop terminates the process.
    let outcome = tokio::time::timeout(limit, child.wait_with_output()).await;
    let _ = tokio::fs::remove_dir_all(&dir).await;

    match outcome {
        Ok(Ok(output)) => Ok(RunResult {
            stdout: lossy_truncated(&output.stdout),
            stderr: lossy_truncated(&output.stderr),
            exit_code: output.status.code(),
            timed_out: false,
        }),
        Ok(Err(e)) => Err(format!("The program could not be run: {e}")),
        Err(_) => Ok(RunResult {
            stdout: String::new(),
            stderr: format!(
                "Stopped: the program was still running after {} seconds.",
                limit.as_secs()
            ),
            exit_code: None,
            timed_out: true,
        }),
    }
}

#[tauri::command]
pub async fn run_code(language: String, code: String) -> Result<RunResult, String> {
    run_code_internal(&language, &code, RUN_TIMEOUT).await
}

/// The small script that runs a snippet in its own console window and keeps the window open
/// afterwards so the output can be read. `%` is doubled because cmd.exe expands it inside scripts.
pub fn terminal_script(runner: &Path, file: &Path, title: &str) -> String {
    let esc = |p: &Path| p.display().to_string().replace('%', "%%");
    let dir = file.parent().unwrap_or(file);
    format!(
        "@echo off\r\ntitle {title}\r\ncd /d \"{}\"\r\n\"{}\" \"{}\"\r\necho.\r\necho [AiMitra] Finished. Press any key to close this window.\r\npause >nul\r\n",
        esc(dir),
        esc(runner),
        esc(file)
    )
}

/// Runs Python or JavaScript in a real console window. Programs that ask for keyboard input
/// (for example a calculator using input()) work there, which the in-app Run button cannot do.
#[tauri::command]
pub async fn run_in_terminal(language: String, code: String) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err(
            "Running in a separate terminal is only available on Windows for now. Use the Run button instead."
                .to_string(),
        );
    }
    let lang = normalize_language(&language).ok_or_else(|| {
        format!("Running {language} code is not supported yet. Supported: Python and JavaScript.")
    })?;
    if code.trim().is_empty() {
        return Err("There is no code to run.".to_string());
    }
    if code.len() > MAX_RUN_CODE_BYTES {
        return Err("This code is too large to run from the chat.".to_string());
    }
    let runner = find_runner(lang).ok_or_else(|| missing_runner_message(lang))?;
    let extension = extension_for(lang);

    let dir = std::env::temp_dir()
        .join("aimitra-run")
        .join(uuid::Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Could not create a temporary folder: {e}"))?;
    let file = dir.join(format!("snippet.{extension}"));
    tokio::fs::write(&file, &code)
        .await
        .map_err(|e| format!("Could not write the temporary file: {e}"))?;
    let script = dir.join("run.bat");
    tokio::fs::write(
        &script,
        terminal_script(&runner, &file, "AiMitra - snippet"),
    )
    .await
    .map_err(|e| format!("Could not write the launcher: {e}"))?;

    let mut cmd = tokio::process::Command::new("cmd");
    scrub_env(&mut cmd);
    cmd.arg("/C").arg("start").arg("AiMitra").arg(&script);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW for this helper only; `start` opens the visible console
    cmd.spawn()
        .map_err(|e| format!("Could not open a terminal window: {e}"))?;
    Ok("Opened in a terminal window.".to_string())
}
