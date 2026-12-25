//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// llama-server engine: detect and install (Windows)
// ============================================================================

pub const LLAMA_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest";

pub static ENGINE_INSTALLING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Where the downloaded engine lives (next to the models folder, inside AiMitra's data folder).
pub fn engine_dir(models_dir: &Path) -> PathBuf {
    models_dir.parent().unwrap_or(models_dir).join("engine")
}

/// Picks the CPU-only Windows build from a release's assets, given as (name, download url).
/// llama.cpp publishes it as `llama-<tag>-bin-win-cpu-<arch>.zip`.
pub fn pick_windows_cpu_asset(assets: &[(String, String)], arch: &str) -> Option<(String, String)> {
    let suffix = format!("-bin-win-cpu-{arch}.zip");
    assets
        .iter()
        .find(|(name, _)| name.starts_with("llama-") && name.ends_with(&suffix))
        .cloned()
}

/// GitHub publishes `sha256:<hex>` for each release file. No digest means no install.
pub fn digest_matches(published: Option<&str>, actual_hex: &str) -> bool {
    published
        .and_then(|d| d.strip_prefix("sha256:"))
        .is_some_and(|d| d.eq_ignore_ascii_case(actual_hex))
}

pub fn find_file_named(dir: &Path, file_name: &str, depth: u32) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(file_name))
            {
                return Some(path);
            }
        } else if path.is_dir() && depth > 0 {
            if let Some(found) = find_file_named(&path, file_name, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    pub installed: bool,
    pub path: Option<String>,
    /// True on systems where AiMitra can download the engine by itself.
    pub can_auto_install: bool,
}

#[tauri::command]
pub async fn check_engine(state: State<'_, Arc<AppState>>) -> Result<EngineStatus, String> {
    let found = find_llama_binary(Some(&engine_dir(&state.models_dir)));
    Ok(EngineStatus {
        installed: found.is_some(),
        path: found.map(|p| p.display().to_string()),
        can_auto_install: cfg!(target_os = "windows"),
    })
}

pub struct InstallGuard;

impl InstallGuard {
    pub fn acquire() -> Option<Self> {
        ENGINE_INSTALLING
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::SeqCst,
                std::sync::atomic::Ordering::SeqCst,
            )
            .ok()
            .map(|_| InstallGuard)
    }
}

impl Drop for InstallGuard {
    fn drop(&mut self) {
        ENGINE_INSTALLING.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Downloads llama.cpp's official CPU build for Windows into AiMitra's data folder.
#[tauri::command]
pub async fn install_engine(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<String, String> {
    if !cfg!(target_os = "windows") {
        return Err(
            "Automatic engine install is only available on Windows. Install llama.cpp with your package manager (for example `brew install llama.cpp`), make sure `llama-server` is on your PATH, then restart AiMitra."
                .to_string(),
        );
    }
    let Some(_guard) = InstallGuard::acquire() else {
        return Err("The engine is already being installed.".to_string());
    };

    let dir = engine_dir(&state.models_dir);
    if let Some(existing) = find_llama_binary(Some(&dir)) {
        return Ok(existing.display().to_string());
    }

    let emit = |stage: &str, progress: f32| {
        let _ = app.emit(
            "engine:progress",
            serde_json::json!({ "stage": stage, "progress": progress }),
        );
    };
    emit("looking", 0.0);

    let client = Client::builder()
        .user_agent(concat!("AiMitra/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Could not create the HTTP client: {e}"))?;

    let release: serde_json::Value = client
        .get(LLAMA_LATEST_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| {
            format!(
                "Could not reach GitHub to find the engine: {e}. Check your internet connection."
            )
        })?
        .error_for_status()
        .map_err(|e| format!("GitHub did not return the engine release: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Unexpected answer from GitHub: {e}"))?;

    let assets: Vec<(String, String)> = release["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some((
                        a["name"].as_str()?.to_string(),
                        a["browser_download_url"].as_str()?.to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let (asset_name, asset_url) = pick_windows_cpu_asset(&assets, arch).ok_or_else(|| {
        format!("The latest llama.cpp release has no Windows CPU ({arch}) build. Download llama-server manually from https://github.com/ggml-org/llama.cpp/releases")
    })?;
    if !asset_url.starts_with("https://github.com/ggml-org/llama.cpp/") {
        return Err("Refusing to download the engine from an unexpected address.".to_string());
    }

    let digest = release["assets"]
        .as_array()
        .and_then(|list| list.iter().find(|a| a["name"] == asset_name.as_str()))
        .and_then(|a| a["digest"].as_str())
        .map(str::to_string);

    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Could not create the engine folder: {e}"))?;
    let zip_path = dir.join(format!("{asset_name}.part"));
    let _ = tokio::fs::remove_file(&zip_path).await;

    let response = client
        .get(&asset_url)
        .send()
        .await
        .map_err(|e| format!("Engine download failed: {e}"))?
        .error_for_status()
        .map_err(|e| format!("Engine download failed: {e}"))?;
    let total = response.content_length();
    let mut file = tokio::fs::File::create(&zip_path)
        .await
        .map_err(|e| format!("Could not write the engine file: {e}"))?;
    let mut stream = response.bytes_stream();
    let mut written: u64 = 0;
    let mut last_sent = -1.0_f32;
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), stream.next())
            .await
            .map_err(|_| "Engine download stalled: no data for 60 seconds.".to_string())?;
        let Some(chunk) = next else {
            break;
        };
        let chunk = chunk.map_err(|e| format!("Engine download interrupted: {e}"))?;
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Could not write the engine file: {e}"))?;
        written += chunk.len() as u64;
        if let Some(total) = total.filter(|t| *t > 0) {
            let progress = (written as f64 / total as f64 * 100.0) as f32;
            if progress - last_sent >= 1.0 {
                last_sent = progress;
                emit("downloading", progress.min(99.0));
            }
        }
    }
    file.flush().await.ok();
    drop(file);

    if let Some(total) = total {
        if written != total {
            let _ = tokio::fs::remove_file(&zip_path).await;
            return Err(format!(
                "Engine download incomplete: received {written} of {total} bytes. Try again."
            ));
        }
    }
    let magic = tokio::fs::read(&zip_path)
        .await
        .map(|b| b.starts_with(b"PK"))
        .unwrap_or(false);
    if !magic {
        let _ = tokio::fs::remove_file(&zip_path).await;
        return Err("The downloaded engine file is not a valid zip archive.".to_string());
    }

    let actual = sha256_of_file(zip_path.clone())
        .await
        .map_err(|e| format!("Could not verify the engine: {e:#}"))?;
    if !digest_matches(digest.as_deref(), &actual) {
        let _ = tokio::fs::remove_file(&zip_path).await;
        return Err(
            "The engine download does not match the checksum GitHub published, so it was not installed."
                .to_string(),
        );
    }

    emit("extracting", 99.0);
    let zip_final = dir.join(&asset_name);
    let _ = tokio::fs::remove_file(&zip_final).await;
    tokio::fs::rename(&zip_path, &zip_final)
        .await
        .map_err(|e| format!("Could not finish the engine file: {e}"))?;

    // PowerShell ships with Windows, so no extra unzip library is needed.
    let mut extract = tokio::process::Command::new("powershell");
    extract
        .arg("-NoProfile")
        .arg("-NonInteractive")
        .arg("-Command")
        .arg("Expand-Archive -LiteralPath $env:AIMITRA_ZIP -DestinationPath $env:AIMITRA_DEST -Force")
        .env("AIMITRA_ZIP", &zip_final)
        .env("AIMITRA_DEST", &dir);
    #[cfg(target_os = "windows")]
    {
        // CREATE_NO_WINDOW
        extract.creation_flags(0x0800_0000);
    }
    let output = extract
        .output()
        .await
        .map_err(|e| format!("Could not start PowerShell to unpack the engine: {e}"))?;
    let _ = tokio::fs::remove_file(&zip_final).await;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail: String = detail.chars().take(300).collect();
        return Err(format!("Could not unpack the engine: {detail}"));
    }

    let binary = find_llama_binary(Some(&dir)).ok_or_else(|| {
        "The engine was unpacked but llama-server.exe was not inside. Download it manually from https://github.com/ggml-org/llama.cpp/releases".to_string()
    })?;
    emit("done", 100.0);
    info!("Engine installed at {}", binary.display());
    Ok(binary.display().to_string())
}

pub fn find_llama_binary(engine_dir: Option<&Path>) -> Option<PathBuf> {
    // The engine AiMitra downloaded itself comes first.
    if let Some(dir) = engine_dir {
        if let Some(found) = find_file_named(dir, "llama-server.exe", 3)
            .or_else(|| find_file_named(dir, "llama-server", 3))
        {
            return Some(found);
        }
    }

    // Check common locations
    let candidates = vec![
        "llama-server",
        "llama-server.exe",
        "C:/Program Files/llama.cpp/llama-server.exe",
        "/usr/local/bin/llama-server",
    ];

    for candidate in candidates {
        let path = PathBuf::from(candidate);
        if path.exists() {
            return Some(path);
        }
        // Also check in PATH
        if let Ok(resolved_path) = which::which(candidate) {
            return Some(resolved_path);
        }
    }

    None
}

pub fn parse_tokens_per_second(line: &str) -> Option<f32> {
    // Parse lines like: "llama_perf_context_print:        eval time =  1234.56 ms / 512 tokens =  415.23 tok/s"
    if let Some(idx) = line.find("tok/s") {
        let before = &line[..idx];
        if let Some(last_space) = before.rfind(' ') {
            let num_str = &before[last_space + 1..];
            return num_str.parse().ok();
        }
    }
    None
}

pub fn detect_gpu() -> Option<String> {
    // Simplified GPU detection
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        if let Ok(output) = Command::new("wmic")
            .args(["path", "win32_VideoController", "get", "name"])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(1) {
                let line = line.trim();
                if !line.is_empty() && !line.contains("Microsoft") {
                    return Some(line.to_string());
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        if let Ok(output) = Command::new("lspci").args(["-nn"]).output() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                if line.to_lowercase().contains("vga")
                    || line.to_lowercase().contains("3d")
                    || line.to_lowercase().contains("nvidia")
                    || line.to_lowercase().contains("amd")
                {
                    return Some(line.trim().to_string());
                }
            }
        }
    }
    None
}

pub async fn save_settings_to_disk(
    _state: &Arc<AppState>,
    settings: &Settings,
) -> Result<(), String> {
    let config_dir = dirs::config_dir().ok_or("No config dir")?.join("aimitra");
    std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    let settings_path = config_dir.join("settings.json");
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    write_atomic(&settings_path, &json).await
}

/// Writes beside the file and renames, so a crash cannot leave half a settings file.
pub async fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, contents)
        .await
        .map_err(|e| e.to_string())?;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|e| e.to_string())
}

pub async fn load_settings_from_disk(state: &Arc<AppState>) -> Result<(), String> {
    let config_dir = dirs::config_dir().ok_or("No config dir")?.join("aimitra");
    let settings_path = config_dir.join("settings.json");
    if settings_path.exists() {
        let json = tokio::fs::read_to_string(settings_path)
            .await
            .map_err(|e| e.to_string())?;
        let settings: Settings = match serde_json::from_str(&json) {
            Ok(settings) => settings,
            Err(e) => {
                // Keep the damaged file for the user; the next save would otherwise replace it.
                let backup = config_dir.join("settings.json.corrupt");
                let _ = tokio::fs::copy(config_dir.join("settings.json"), backup).await;
                return Err(e.to_string());
            }
        };
        *state.settings.write().await = settings;
    }
    Ok(())
}

pub async fn restart_api_server(state: &State<'_, Arc<AppState>>, port: u16) -> Result<(), String> {
    stop_api_server(state).await?;

    if !state.settings.read().await.enable_api {
        return Ok(());
    }

    let state_clone = state.inner().clone();
    let handle = tauri::async_runtime::spawn(async move {
        run_api_server(state_clone, port).await;
    });

    *state.api_server.lock() = Some(handle);
    Ok(())
}

pub async fn stop_api_server(state: &Arc<AppState>) -> Result<(), String> {
    let mut guard = state.api_server.lock();
    if let Some(handle) = guard.take() {
        handle.abort();
    }
    Ok(())
}

/// True for the host names a local client uses to reach this server. Anything else (for example a
/// web page that points its own domain at 127.0.0.1, "DNS rebinding") is refused.
pub fn host_is_loopback(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host)
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

/// The local API is for programs on this computer, not for web pages. Browsers always add an
/// Origin header to cross-site requests, so any request that has one is refused, and the Host
/// header must be a loopback name.
pub async fn guard_local_only(request: Request, next: Next) -> Response {
    let host_ok = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(host_is_loopback);
    if !host_ok || request.headers().contains_key(header::ORIGIN) {
        return (
            StatusCode::FORBIDDEN,
            "The AiMitra local API cannot be used from web pages.",
        )
            .into_response();
    }
    next.run(request).await
}

pub fn api_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/v1/completions", post(completions_handler))
        .route("/v1/models", get(models_handler))
        .layer(axum::middleware::from_fn(guard_local_only))
        .with_state(state)
}

pub async fn run_api_server(state: Arc<AppState>, port: u16) {
    let app = api_router(state);

    let addr = format!("127.0.0.1:{}", port);
    info!("Starting API server on {}", addr);

    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            error!("Failed to bind API server: {}", e);
            return;
        }
    };

    if let Err(e) = axum::serve(listener, app).await {
        error!("API server error: {}", e);
    }
}

pub async fn health_check() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

pub async fn completions_handler(
    AxumState(state): AxumState<Arc<AppState>>,
    Json(req): Json<CompletionRequest>,
) -> impl IntoResponse {
    let settings = state.settings.read().await.clone();
    let port = settings.port.saturating_add(1);

    let client = Client::new();
    let url = format!("http://127.0.0.1:{}/completion", port);

    let payload = serde_json::json!({
        "prompt": req.prompt,
        "n_predict": req.max_tokens.unwrap_or(settings.max_tokens),
        "temperature": req.temperature.unwrap_or(settings.temperature),
        "top_p": req.top_p.unwrap_or(settings.top_p),
        "stop": req.stop.unwrap_or_default(),
        "stream": req.stream.unwrap_or(false),
    });

    match client.post(&url).json(&payload).send().await {
        Ok(resp) => {
            let status = resp.status();
            let headers = resp.headers().clone();

            // Check if streaming response
            let is_streaming = headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .map(|ct| ct.contains("text/event-stream"))
                .unwrap_or(false);

            if is_streaming {
                // Stream the response body
                let stream = resp.bytes_stream();
                let mut response_builder = Response::builder().status(status);

                // Copy relevant headers
                for (key, value) in headers.iter() {
                    if key == "content-type" || key == "cache-control" || key == "connection" {
                        response_builder = response_builder.header(key, value);
                    }
                }

                response_builder
                    .body(Body::from_stream(stream))
                    .unwrap_or_else(|_| {
                        (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Failed to create streaming response",
                        )
                            .into_response()
                    })
            } else {
                // Non-streaming: buffer and return
                let body = resp.bytes().await.unwrap_or_default();
                let response_builder = Response::builder().status(status);
                response_builder.body(Body::from(body)).unwrap_or_else(|_| {
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Failed to create response",
                    )
                        .into_response()
                })
            }
        }
        Err(e) => {
            let response = Response::builder().status(StatusCode::BAD_GATEWAY);
            response
                .body(Body::from(e.to_string()))
                .unwrap_or_else(|_| {
                    (StatusCode::INTERNAL_SERVER_ERROR, "Gateway error").into_response()
                })
        }
    }
}

pub async fn models_handler(AxumState(state): AxumState<Arc<AppState>>) -> impl IntoResponse {
    let models = get_model_registry();
    let downloaded = list_downloaded_models_internal(&state)
        .await
        .unwrap_or_default();

    let model_list: Vec<serde_json::Value> = models
        .into_iter()
        .map(|m| {
            serde_json::json!({
                "id": m.id,
                "object": "model",
                "owned_by": "local",
                "downloaded": downloaded.contains(&m.id),
            })
        })
        .collect();

    Json(serde_json::json!({ "object": "list", "data": model_list }))
}
