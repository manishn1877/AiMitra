//! Offline installation: put a model or the engine in place from a file or folder the user
//! already has (for example copied from a USB stick), so no internet connection is needed.

use super::*;

use crate::offline_files::{copy_dir_recursive, has_zip_magic, registry_match};

/// An engine folder is normally 50-150 MB in a few dozen files; these limits only stop the wrong
/// folder (such as a whole drive) from being copied.
const ENGINE_MAX_FILES: usize = 600;
const ENGINE_MAX_BYTES: u64 = 800 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedModel {
    pub model_id: String,
    pub name: String,
    /// SHA-256 of the imported file, so it can be compared with the sender's checksum.
    pub sha256: String,
    pub already_installed: bool,
}

/// Copies a `.gguf` file chosen by the user into the models folder. Only files whose name matches
/// a model in AiMitra's list are accepted, so the app knows its settings (context size, RAM).
#[tauri::command]
pub async fn import_model_file(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<ImportedModel, String> {
    let src = PathBuf::from(&path);
    let file_name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("Choose a model file.")?;
    if !file_name.to_ascii_lowercase().ends_with(".gguf") {
        return Err("Choose a .gguf model file.".to_string());
    }

    let registry = get_model_registry();
    let names: Vec<String> = registry.iter().map(|m| m.filename.clone()).collect();
    let Some(matched) = registry_match(&file_name, &names) else {
        return Err(format!(
            "AiMitra does not know the file \"{file_name}\". It can import: {}. (Keep the original file name.)",
            names.join(", ")
        ));
    };
    let model = registry
        .iter()
        .find(|m| &m.filename == matched)
        .cloned()
        .ok_or("Unknown model.")?;

    let dest = state.models_dir.join(&model.filename);
    if is_valid_gguf_file(&dest) {
        let sha256 = sha256_of_file(dest.clone())
            .await
            .map_err(|e| e.to_string())?;
        return Ok(ImportedModel {
            model_id: model.id,
            name: model.name,
            sha256,
            already_installed: true,
        });
    }

    if !state.active_downloads.lock().insert(model.id.clone()) {
        return Err("This model is already being downloaded or imported.".to_string());
    }
    let _guard = DownloadGuard {
        state: state.inner().clone(),
        model_id: model.id.clone(),
    };

    let part = state.models_dir.join(format!("{}.part", model.filename));
    let models_dir = state.models_dir.clone();
    let (src2, part2, min_bytes) = (
        src.clone(),
        part.clone(),
        (f64::from(model.size_gb) * 1e9 * 0.8) as u64,
    );
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let meta = std::fs::metadata(&src2).map_err(|_| "That file could not be opened.".to_string())?;
        if !meta.is_file() {
            return Err("That is not a file.".to_string());
        }
        if meta.len() < min_bytes {
            return Err(format!(
                "That file is only {} MB, much smaller than this model should be. The copy may be incomplete.",
                meta.len() / 1_000_000
            ));
        }
        std::fs::create_dir_all(&models_dir)
            .map_err(|e| format!("Could not prepare the models folder: {e}"))?;
        std::fs::copy(&src2, &part2).map_err(|e| format!("Could not copy the file: {e}"))?;
        if !is_valid_gguf_file(&part2) {
            let _ = std::fs::remove_file(&part2);
            return Err("That file is not a valid GGUF model.".to_string());
        }
        Ok(())
    })
    .await
    .map_err(|e| format!("Import failed: {e}"))??;

    let sha256 = sha256_of_file(part.clone())
        .await
        .map_err(|e| e.to_string())?;
    if !model.sha256.is_empty() && !model.sha256.eq_ignore_ascii_case(&sha256) {
        let _ = std::fs::remove_file(&part);
        return Err(
            "The file's checksum does not match the expected one, so it was not installed. Get a fresh copy."
                .to_string(),
        );
    }
    std::fs::rename(&part, &dest).map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("Could not finish the import: {e}")
    })?;

    let _ = app.emit(
        "model:download_complete",
        serde_json::json!({ "modelId": model.id, "success": true }),
    );
    Ok(ImportedModel {
        model_id: model.id,
        name: model.name,
        sha256,
        already_installed: false,
    })
}

/// Installs the llama.cpp engine from a `.zip` (Windows), from `llama-server.exe` itself, or from
/// a folder that contains it, instead of downloading it.
#[tauri::command]
pub async fn install_engine_from_file(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<String, String> {
    let Some(_guard) = InstallGuard::acquire() else {
        return Err("The engine is already being installed.".to_string());
    };
    let src = PathBuf::from(&path);
    let dir = engine_dir(&state.models_dir);
    let emit = |stage: &str, progress: f32| {
        let _ = app.emit(
            "engine:progress",
            serde_json::json!({ "stage": stage, "progress": progress }),
        );
    };
    emit("extracting", 50.0);

    install_engine_inner(src, dir.clone()).await?;
    let binary = find_llama_binary(Some(&dir)).ok_or(
        "The files were copied but llama-server was not found inside. Choose the llama.cpp download for Windows (CPU).",
    )?;
    emit("done", 100.0);
    Ok(binary.display().to_string())
}

async fn install_engine_inner(src: PathBuf, dir: PathBuf) -> Result<(), String> {
    let meta = std::fs::metadata(&src)
        .map_err(|_| "That file or folder could not be opened.".to_string())?;

    if meta.is_dir() {
        let binary = find_file_named(&src, "llama-server.exe", 3)
            .or_else(|| find_file_named(&src, "llama-server", 3))
            .ok_or("llama-server was not found in that folder.")?;
        let source_dir = binary.parent().map(Path::to_path_buf).unwrap_or(src);
        return tokio::task::spawn_blocking(move || {
            copy_dir_recursive(&source_dir, &dir, ENGINE_MAX_FILES, ENGINE_MAX_BYTES).map(|_| ())
        })
        .await
        .map_err(|e| format!("Install failed: {e}"))?;
    }

    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name == "llama-server.exe" || name == "llama-server" {
        let source_dir = src
            .parent()
            .map(Path::to_path_buf)
            .ok_or("Invalid file location.")?;
        return tokio::task::spawn_blocking(move || {
            copy_dir_recursive(&source_dir, &dir, ENGINE_MAX_FILES, ENGINE_MAX_BYTES).map(|_| ())
        })
        .await
        .map_err(|e| format!("Install failed: {e}"))?;
    }

    if !has_zip_magic(&src) {
        return Err(
            "Choose the engine .zip file, llama-server.exe, or the folder that contains it."
                .to_string(),
        );
    }
    if !cfg!(target_os = "windows") {
        return Err("Unpacking a zip here is only supported on Windows. Unpack it yourself and choose the folder.".to_string());
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not prepare the engine folder: {e}"))?;
    let mut extract = tokio::process::Command::new("powershell");
    extract
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-Command")
        .arg("Expand-Archive -LiteralPath $env:AIMITRA_ZIP -DestinationPath $env:AIMITRA_DEST -Force")
        .env("AIMITRA_ZIP", &src)
        .env("AIMITRA_DEST", &dir);
    #[cfg(target_os = "windows")]
    {
        extract.creation_flags(0x0800_0000);
    }
    let output = extract
        .output()
        .await
        .map_err(|e| format!("Could not start PowerShell to unpack the engine: {e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail: String = detail.chars().take(300).collect();
        return Err(format!("Could not unpack the engine: {detail}"));
    }
    Ok(())
}
