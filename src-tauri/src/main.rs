#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
mod exec_policy;
mod project_index;
mod workspace;
mod workspace_commands;

use axum::{
    body::Body,
    extract::{Request, State as AxumState},
    http::{header, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use dirs::data_dir;
use futures::StreamExt;
use parking_lot::Mutex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sysinfo::System;
use tauri::{Emitter, Manager, State};
use tokio::io::AsyncWriteExt;
use tokio::sync::{broadcast, mpsc, Notify, RwLock};
use tokio::time::interval;
use tracing::{debug, error, info, warn};

// ============================================================================
// Types & State
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    model: String,
    #[serde(alias = "context_length")]
    context_length: u32,
    temperature: f32,
    #[serde(alias = "top_p")]
    top_p: f32,
    #[serde(alias = "max_tokens")]
    max_tokens: u32,
    threads: u32,
    #[serde(alias = "gpu_layers")]
    gpu_layers: u32,
    #[serde(alias = "batch_size")]
    batch_size: u32,
    theme: String,
    #[serde(alias = "auto_scroll")]
    auto_scroll: bool,
    #[serde(alias = "show_timing")]
    show_timing: bool,
    port: u16,
    #[serde(alias = "enable_api")]
    enable_api: bool,
    // Thermal/Performance Management
    #[serde(alias = "power_profile")]
    power_profile: String,
    #[serde(alias = "auto_unload_idle_minutes")]
    auto_unload_idle_minutes: u32,
    #[serde(alias = "unload_on_minimize")]
    unload_on_minimize: bool,
    #[serde(alias = "max_cpu_percent")]
    max_cpu_percent: u32,
    #[serde(alias = "thermal_throttle_enabled")]
    thermal_throttle_enabled: bool,
    #[serde(alias = "low_ram_mode")]
    low_ram_mode: bool,
    #[serde(alias = "quantize_kv_cache")]
    quantize_kv_cache: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            model: String::new(),
            context_length: 4096,
            temperature: 0.2,
            top_p: 0.95,
            max_tokens: 2048,
            threads: 0,
            gpu_layers: 0,
            batch_size: 512,
            theme: "system".to_string(),
            auto_scroll: true,
            show_timing: true,
            port: 11434,
            enable_api: true,
            // Thermal defaults - laptop-friendly
            power_profile: "balanced".to_string(),
            auto_unload_idle_minutes: 10,
            unload_on_minimize: true,
            max_cpu_percent: 80, // Default cap at 80% to prevent overheating
            thermal_throttle_enabled: true,
            low_ram_mode: false,
            quantize_kv_cache: true, // Enabled by default for RAM savings
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelInfo {
    id: String,
    name: String,
    description: String,
    #[serde(alias = "size_gb")]
    size_gb: f32,
    #[serde(alias = "ram_required_gb")]
    ram_required_gb: f32,
    url: String,
    mirrors: Vec<String>,
    sha256: String,
    filename: String,
    #[serde(alias = "context_length")]
    context_length: u32,
    tags: Vec<String>,
    recommended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CompletionRequest {
    prompt: String,
    #[serde(alias = "max_tokens")]
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    #[serde(alias = "top_p")]
    top_p: Option<f32>,
    stop: Option<Vec<String>>,
    stream: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemStats {
    #[serde(alias = "ram_used")]
    ram_used: u64,
    #[serde(alias = "ram_total")]
    ram_total: u64,
    #[serde(alias = "cpu_usage")]
    cpu_usage: f32,
    #[serde(alias = "cpu_temperature")]
    cpu_temperature: Option<f32>,
    #[serde(alias = "model_loaded")]
    model_loaded: bool,
    #[serde(alias = "model_name")]
    model_name: Option<String>,
    #[serde(alias = "tokens_per_second")]
    tokens_per_second: Option<f32>,
    #[serde(alias = "power_profile")]
    power_profile: String,
    #[serde(alias = "thermal_state")]
    thermal_state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfo {
    #[serde(alias = "ram_gb")]
    ram_gb: u64,
    #[serde(alias = "cpu_cores")]
    cpu_cores: usize,
    gpu: String,
}

#[derive(Debug)]
struct ModelState {
    current_model: Option<String>,
    model_path: Option<PathBuf>,
    llama_process: Option<tokio::process::Child>,
    sender: Option<mpsc::UnboundedSender<String>>,
    context_length: u32,
}

// Global state
struct AppState {
    settings: RwLock<Settings>,
    model_state: parking_lot::Mutex<ModelState>,
    models_dir: PathBuf,
    download_tx: broadcast::Sender<(String, f32)>, // (model_id, progress)
    active_downloads: parking_lot::Mutex<std::collections::HashSet<String>>,
    api_server: parking_lot::Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    system: parking_lot::Mutex<System>,
    last_tokens_per_second: RwLock<Option<f32>>,
    last_model_activity: RwLock<Instant>,
    thermal_monitor: parking_lot::Mutex<Option<tauri::async_runtime::JoinHandle<()>>>, // Thermal monitoring task
    idle_timer: parking_lot::Mutex<Option<tauri::async_runtime::JoinHandle<()>>>, // Auto-unload timer
    /// Stop handle of the reply being generated (only one at a time).
    generation: parking_lot::Mutex<Option<Arc<Notify>>>,
    /// Greater than zero while a reply is streaming; idle/minimize unloading must not run then.
    active_generations: AtomicUsize,
    /// Serialises load_model so two clicks cannot start two llama-server processes.
    load_lock: tokio::sync::Mutex<()>,
    /// The project folder the user chose for project-aware chat.
    project: parking_lot::Mutex<Option<project_index::ProjectIndex>>,
    /// The dev server started from the Workspace tab (only one at a time).
    dev_server: parking_lot::Mutex<Option<workspace_commands::DevServer>>,
}

impl AppState {
    fn new(models_dir: PathBuf) -> Result<Self, String> {
        // Bounded channels to prevent memory leaks
        let (download_tx, _) = broadcast::channel(16);

        // sysinfo 0.40 returns an error on operating systems it does not support.
        let system = System::new_all()
            .map_err(|e| format!("System information is not available on this OS: {e:?}"))?;

        Ok(Self {
            settings: RwLock::new(Settings::default()),
            model_state: Mutex::new(ModelState {
                current_model: None,
                model_path: None,
                llama_process: None,
                sender: None,
                context_length: 0,
            }),
            models_dir,
            download_tx,
            active_downloads: Mutex::new(std::collections::HashSet::new()),
            api_server: Mutex::new(None),
            system: parking_lot::Mutex::new(system),
            last_tokens_per_second: RwLock::new(None),
            last_model_activity: RwLock::new(Instant::now()),
            thermal_monitor: Mutex::new(None),
            idle_timer: Mutex::new(None),
            generation: Mutex::new(None),
            active_generations: AtomicUsize::new(0),
            load_lock: tokio::sync::Mutex::new(()),
            project: Mutex::new(None),
            dev_server: Mutex::new(None),
        })
    }
}

// ============================================================================
// Model Registry
// ============================================================================

fn get_model_registry() -> Vec<ModelInfo> {
    // Every URL here was checked against the public Hugging Face file listing
    // (no login needed). Do not add third-party proxy mirrors: llama.cpp parses
    // these files, so they must come from the origin repository.
    vec![
        ModelInfo {
            id: "qwen2.5-coder-1.5b".to_string(),
            name: "Qwen2.5 Coder 1.5B".to_string(),
            description: "Fast, efficient code model from Alibaba (Apache-2.0). Great for Python, JS, TS, Java.".to_string(),
            size_gb: 1.12,
            ram_required_gb: 3.0,
            url: "https://huggingface.co/Qwen/Qwen2.5-Coder-1.5B-Instruct-GGUF/resolve/main/qwen2.5-coder-1.5b-instruct-q4_k_m.gguf".to_string(),
            mirrors: vec![],
            sha256: String::new(),
            filename: "qwen2.5-coder-1.5b-instruct-q4_k_m.gguf".to_string(),
            context_length: 32768,
            tags: vec!["code".to_string(), "fast".to_string(), "low-ram".to_string()],
            recommended: true,
        },
        ModelInfo {
            id: "deepseek-coder-1.3b".to_string(),
            name: "DeepSeek Coder 1.3B".to_string(),
            description: "Strong code completion from DeepSeek (community GGUF by TheBloke, DeepSeek license).".to_string(),
            size_gb: 0.87,
            ram_required_gb: 2.5,
            url: "https://huggingface.co/TheBloke/deepseek-coder-1.3b-instruct-GGUF/resolve/main/deepseek-coder-1.3b-instruct.Q4_K_M.gguf".to_string(),
            mirrors: vec![],
            sha256: String::new(),
            filename: "deepseek-coder-1.3b-instruct.Q4_K_M.gguf".to_string(),
            context_length: 16384,
            tags: vec!["code".to_string(), "infilling".to_string(), "low-ram".to_string()],
            recommended: true,
        },
        ModelInfo {
            id: "phi-3-mini".to_string(),
            name: "Phi-3 Mini 4K".to_string(),
            description: "Microsoft's small general-purpose model (4-bit GGUF from the official repo).".to_string(),
            size_gb: 2.39,
            ram_required_gb: 4.0,
            url: "https://huggingface.co/microsoft/Phi-3-mini-4k-instruct-gguf/resolve/main/Phi-3-mini-4k-instruct-q4.gguf".to_string(),
            mirrors: vec![],
            sha256: String::new(),
            filename: "Phi-3-mini-4k-instruct-q4.gguf".to_string(),
            context_length: 4096,
            tags: vec!["reasoning".to_string(), "chat".to_string(), "general".to_string()],
            recommended: true,
        },
    ]
}

// ============================================================================
// Tauri Commands
// ============================================================================

#[tauri::command]
async fn get_settings(state: State<'_, Arc<AppState>>) -> Result<Settings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
async fn save_settings(state: State<'_, Arc<AppState>>, settings: Settings) -> Result<(), String> {
    *state.settings.write().await = settings.clone();

    // Restart API server if port changed
    if settings.enable_api {
        restart_api_server(&state, settings.port).await?;
    } else {
        stop_api_server(&state).await?;
    }

    // Save to disk
    save_settings_to_disk(state.inner(), &settings).await?;

    Ok(())
}

#[tauri::command]
async fn get_system_info(state: State<'_, Arc<AppState>>) -> Result<SystemInfo, String> {
    let mut sys = state.system.lock();
    sys.refresh_memory();
    sys.refresh_cpu_usage();

    let ram_gb = sys.total_memory() / 1024 / 1024 / 1024;
    let cpu_cores = sys.cpus().len();

    // Try to detect GPU (simplified)
    let gpu = detect_gpu().unwrap_or_else(|| "None detected".to_string());

    Ok(SystemInfo {
        ram_gb,
        cpu_cores,
        gpu,
    })
}

#[tauri::command]
async fn get_system_stats(state: State<'_, Arc<AppState>>) -> Result<SystemStats, String> {
    let state_arc = state.inner().clone();

    // Drop all locks before any await to keep the future Send.
    let (ram_used, ram_total, cpu_usage, cpu_temperature) = {
        let mut sys = state_arc.system.lock();
        sys.refresh_memory();
        sys.refresh_cpu_usage();
        (
            sys.used_memory(),
            sys.total_memory(),
            sys.global_cpu_usage(),
            get_cpu_temperature(),
        )
    };

    let (model_loaded, model_name) = {
        let model_state = state_arc.model_state.lock();
        (
            model_state.current_model.is_some(),
            model_state.current_model.clone(),
        )
    };

    let tokens_per_second = *state_arc.last_tokens_per_second.read().await;
    let settings = state_arc.settings.read().await.clone();
    let thermal_state = determine_thermal_state(cpu_temperature.unwrap_or(0.0), cpu_usage);

    Ok(SystemStats {
        ram_used,
        ram_total,
        cpu_usage,
        cpu_temperature,
        model_loaded,
        model_name,
        tokens_per_second,
        power_profile: settings.power_profile,
        thermal_state,
    })
}

#[tauri::command]
async fn check_internet(_state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    match reqwest::get("https://huggingface.co").await {
        Ok(resp) => Ok(resp.status().is_success()),
        Err(_) => Ok(false),
    }
}

#[tauri::command]
async fn get_system_theme(_state: State<'_, Arc<AppState>>) -> Result<String, String> {
    // Simplified - in real app, use system theme detection
    Ok("light".to_string())
}

#[tauri::command]
async fn list_downloaded_models(state: State<'_, Arc<AppState>>) -> Result<Vec<String>, String> {
    list_downloaded_models_internal(state.inner()).await
}

async fn list_downloaded_models_internal(state: &Arc<AppState>) -> Result<Vec<String>, String> {
    let mut models = Vec::new();
    if state.models_dir.exists() {
        for entry in std::fs::read_dir(&state.models_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "gguf") && is_valid_gguf_file(&path) {
                if let Some(model) = get_model_registry().iter().find(|model| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy() == model.filename)
                }) {
                    models.push(model.id.clone());
                }
            }
        }
    }
    Ok(models)
}

#[tauri::command]
async fn download_model(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> Result<(), String> {
    // URLs and filenames always come from the built-in registry, never from the
    // webview, so a bad caller cannot choose where a file is written.
    let model = get_model_registry()
        .into_iter()
        .find(|m| m.id == model_id)
        .ok_or("Unknown model. It is not in the built-in model list.")?;
    let mut urls = vec![model.url.clone()];
    urls.extend(model.mirrors.iter().cloned());
    let filename = model.filename.clone();
    let expected_sha256 = model.sha256.clone();

    if !state.active_downloads.lock().insert(model_id.clone()) {
        return Err("This model is already downloading.".to_string());
    }
    let guard = DownloadGuard {
        state: state.inner().clone(),
        model_id: model_id.clone(),
    };

    let models_dir = state.models_dir.clone();
    let download_tx = state.download_tx.clone();
    let mut progress_rx = download_tx.subscribe();
    let app_handle = app.clone();
    let started_id = model_id.clone();
    app.emit(
        "model:download_started",
        serde_json::json!({ "modelId": started_id }),
    )
    .map_err(|e| format!("Could not start download UI: {e}"))?;

    tokio::spawn(async move {
        let _guard = guard;
        let download = download_model_internal(
            &models_dir,
            &model_id,
            &urls,
            &filename,
            &expected_sha256,
            &download_tx,
        );
        tokio::pin!(download);

        loop {
            tokio::select! {
                result = &mut download => {
                    match result {
                        Ok(()) => {
                            let _ = app_handle.emit("model:download_progress", serde_json::json!({
                                "modelId": model_id, "progress": 100.0
                            }));
                            let _ = app_handle.emit("model:download_complete", serde_json::json!({
                                "modelId": model_id, "success": true
                            }));
                        }
                        Err(err) => {
                            error!("Download failed for {}: {:#}", model_id, err);
                            let _ = app_handle.emit("model:download_error", serde_json::json!({
                                "modelId": model_id, "error": format!("{err:#}")
                            }));
                            let _ = app_handle.emit("model:download_complete", serde_json::json!({
                                "modelId": model_id, "success": false
                            }));
                        }
                    }
                    break;
                }
                event = progress_rx.recv() => {
                    match event {
                        Ok((event_model_id, progress)) if event_model_id == model_id && progress >= 0.0 => {
                            let _ = app_handle.emit("model:download_progress", serde_json::json!({
                                "modelId": event_model_id, "progress": progress
                            }));
                        }
                        Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        }
    });

    Ok(())
}

/// Releases the "already downloading" marker even if the download task panics.
struct DownloadGuard {
    state: Arc<AppState>,
    model_id: String,
}

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        self.state.active_downloads.lock().remove(&self.model_id);
    }
}

fn is_valid_gguf_file(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if metadata.len() < 1024 * 1024 {
        return false;
    }

    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic).is_ok() && &magic == b"GGUF"
}

/// Downloads are written to `<name>.part` and only renamed to `<name>` after
/// every check passes, so a half-finished file can never look like a model.
fn partial_path(final_path: &Path) -> PathBuf {
    let mut name = final_path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

async fn download_model_internal(
    models_dir: &Path,
    model_id: &str,
    urls: &[String],
    filename: &str,
    expected_sha256: &str,
    download_tx: &broadcast::Sender<(String, f32)>,
) -> Result<()> {
    std::fs::create_dir_all(models_dir).context("Create models dir")?;

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .context("Create HTTP client")?;
    let file_path = models_dir.join(filename);

    // Try each URL (primary + mirrors) until one works
    let mut last_error = None;
    for (idx, url) in urls.iter().enumerate() {
        info!("Trying download source {}: {}", idx + 1, url);
        let _ = download_tx.send((model_id.to_string(), -2.0 - idx as f32)); // Signal which source

        match try_download_from_url(
            &client,
            url,
            &file_path,
            expected_sha256,
            model_id,
            download_tx,
        )
        .await
        {
            Ok(()) => {
                info!("Download complete from source {}: {}", idx + 1, model_id);
                let _ = download_tx.send((model_id.to_string(), 100.0));
                return Ok(());
            }
            Err(e) => {
                warn!("Download source {} failed: {:#}", idx + 1, e);
                last_error = Some(e);
                // A failed attempt never touches an already-installed model file;
                // its partial file was removed by try_download_from_url.
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    }

    Err(last_error.unwrap_or_else(|| anyhow::anyhow!("All download sources failed")))
}

const MAX_DOWNLOAD_ATTEMPTS: u32 = 3;

/// A failure that is worth retrying and that keeps the partial file so the download can resume
/// (network drop, stalled connection, server busy). Everything else deletes the partial file.
#[derive(Debug)]
struct TransientDownloadError(String);

impl std::fmt::Display for TransientDownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TransientDownloadError {}

fn transient(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(TransientDownloadError(message.into()))
}

fn is_transient(err: &anyhow::Error) -> bool {
    err.is::<TransientDownloadError>()
}

/// Hugging Face sends the SHA-256 of a file in the `x-linked-etag` header.
fn parse_linked_etag(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let value = headers.get("x-linked-etag")?.to_str().ok()?;
    let value = value.trim().trim_start_matches("W/").trim_matches('"');
    (value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| value.to_ascii_lowercase())
}

/// Best effort: asks the origin (without following the redirect to the CDN) for the file's SHA-256.
async fn server_sha256_hint(url: &str) -> Option<String> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    let response = client.head(url).send().await.ok()?;
    parse_linked_etag(response.headers())
}

/// "bytes 100-199/1000" -> 1000
fn parse_content_range_total(value: &str) -> Option<u64> {
    value.rsplit_once('/')?.1.trim().parse().ok()
}

async fn sha256_of_file(path: PathBuf) -> Result<String> {
    tokio::task::spawn_blocking(move || {
        let mut file = std::fs::File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 1 << 20];
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        Ok::<_, std::io::Error>(hex::encode(hasher.finalize()))
    })
    .await
    .context("Checksum task failed")?
    .context("Could not read the file to verify it")
}

async fn try_download_from_url(
    client: &Client,
    url: &str,
    file_path: &Path,
    expected_sha256: &str,
    model_id: &str,
    download_tx: &broadcast::Sender<(String, f32)>,
) -> Result<()> {
    let part_path = partial_path(file_path);

    let mut attempt = 0;
    loop {
        attempt += 1;
        match download_to_part(
            client,
            url,
            &part_path,
            expected_sha256,
            model_id,
            download_tx,
        )
        .await
        {
            Ok(()) => break,
            Err(err) if is_transient(&err) => {
                // Keep the partial file: the next attempt (or the next click) resumes from it.
                if attempt >= MAX_DOWNLOAD_ATTEMPTS {
                    return Err(err.context(format!(
                        "Download interrupted after {attempt} attempts. Press download again to resume where it stopped"
                    )));
                }
                warn!("Download attempt {attempt} interrupted: {err:#}. Retrying.");
                tokio::time::sleep(Duration::from_secs(2 * u64::from(attempt))).await;
            }
            Err(err) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(err);
            }
        }
    }

    if let Err(err) = tokio::fs::rename(&part_path, file_path).await {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(anyhow::Error::new(err).context(
            "Could not move the finished download into place. Is the model currently in use?",
        ));
    }
    Ok(())
}

/// Downloads into `part_path`, continuing from the bytes already there when the server supports it.
async fn download_to_part(
    client: &Client,
    url: &str,
    part_path: &Path,
    expected_sha256: &str,
    model_id: &str,
    download_tx: &broadcast::Sender<(String, f32)>,
) -> Result<()> {
    use reqwest::header::{CONTENT_RANGE, RANGE};

    let mut offset = tokio::fs::metadata(part_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    let send = |from: u64| {
        let mut request = client.get(url);
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        request.send()
    };
    let mut response = send(offset)
        .await
        .map_err(|e| transient(format!("Request failed for {url}: {e}")))?;

    if response.status().as_u16() == 416 {
        // The partial file no longer matches the server's file: start again from zero.
        let _ = tokio::fs::remove_file(part_path).await;
        offset = 0;
        response = send(0)
            .await
            .map_err(|e| transient(format!("Request failed for {url}: {e}")))?;
    }

    let status = response.status();
    if !status.is_success() {
        if status.is_server_error() || matches!(status.as_u16(), 408 | 429) {
            return Err(transient(format!(
                "Download server returned HTTP {status} for {url}"
            )));
        }
        let hint = if matches!(status.as_u16(), 401 | 403 | 404) {
            " (the file is missing or requires a login)"
        } else {
            ""
        };
        anyhow::bail!("Download server returned HTTP {status}{hint} for {url}");
    }

    // 206 = the server continues after `offset`; 200 = it ignored the range, so start over.
    let resuming = status.as_u16() == 206 && offset > 0;
    if !resuming {
        offset = 0;
    }
    let expected_len = if resuming {
        response
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
            .or_else(|| response.content_length().map(|l| l + offset))
    } else {
        response.content_length()
    };

    let mut file = if resuming {
        tokio::fs::OpenOptions::new()
            .append(true)
            .open(part_path)
            .await
            .context("Open partial download file")?
    } else {
        tokio::fs::File::create(part_path)
            .await
            .context("Create partial download file")?
    };
    let mut written: u64 = offset;
    let mut last_sent = -1.0_f32;
    let mut stream = response.bytes_stream();

    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), stream.next())
            .await
            .map_err(|_| transient("Download stalled: no data received for 60 seconds"))?;
        let Some(chunk) = next else {
            break;
        };
        let chunk =
            chunk.map_err(|e| transient(format!("Connection lost while downloading: {e}")))?;
        file.write_all(&chunk).await.context("Write chunk")?;
        written += chunk.len() as u64;

        if let Some(total) = expected_len.filter(|t| *t > 0) {
            let progress = (written as f64 / total as f64 * 100.0) as f32;
            if progress - last_sent >= 0.5 {
                last_sent = progress;
                let _ = download_tx.send((model_id.to_string(), progress.min(99.9)));
            }
        }
    }

    file.flush().await.context("Flush file")?;
    file.sync_all().await.context("Sync file")?;
    drop(file);

    if let Some(expected) = expected_len {
        if written != expected {
            return Err(transient(format!(
                "Download incomplete: received {written} of {expected} bytes"
            )));
        }
    }

    // A successful HTTP response can still contain an error page or text body.
    // GGUF files start with the four-byte "GGUF" magic and are much larger than 1 MiB.
    if !is_valid_gguf_file(part_path) {
        anyhow::bail!(
            "Downloaded response is not a valid GGUF model (missing GGUF header or file is too small). The server may have returned an error page."
        );
    }

    // Verify the checksum from the registry, or else the one the origin server publishes.
    let expected = if expected_sha256.is_empty() {
        server_sha256_hint(url).await.unwrap_or_default()
    } else {
        expected_sha256.to_string()
    };
    if !expected.is_empty() {
        let actual = sha256_of_file(part_path.to_path_buf()).await?;
        if !actual.eq_ignore_ascii_case(&expected) {
            anyhow::bail!("Checksum mismatch: expected {expected}, got {actual}");
        }
    }

    Ok(())
}

#[tauri::command]
async fn delete_model(state: State<'_, Arc<AppState>>, model_id: String) -> Result<(), String> {
    let state_arc = state.inner().clone();

    // Find actual filename
    let registry = get_model_registry();
    let model_info = registry
        .iter()
        .find(|m| m.id == model_id)
        .ok_or("Model not in registry")?;
    let file_path = state_arc.models_dir.join(&model_info.filename);

    // Unload if currently loaded
    let is_loaded = {
        let ms = state_arc.model_state.lock();
        ms.current_model.as_deref() == Some(&model_id)
    };
    if is_loaded {
        unload_model_internal(state_arc.clone()).await?;
    }

    // Delete file
    if file_path.exists() {
        std::fs::remove_file(&file_path).map_err(|e| e.to_string())?;
        Ok(())
    } else {
        Err("Model file not found on disk".to_string())
    }
}

#[tauri::command]
async fn load_model(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    model_id: String,
) -> Result<(), String> {
    // Extract Arc early to avoid Send issues
    let state_arc = state.inner().clone();

    // Only one load at a time; a second click waits and then reloads cleanly.
    let _load_guard = state_arc.load_lock.lock().await;
    if state_arc.active_generations.load(Ordering::SeqCst) > 0 {
        return Err("A reply is being generated. Press Stop before switching models.".to_string());
    }

    // Unload current model first
    unload_model_internal(state_arc.clone()).await?;

    // Find model file - get path without holding lock
    let registry = get_model_registry();
    let model_info = registry
        .iter()
        .find(|m| m.id == model_id)
        .ok_or("Model not in registry")?;
    let model_path = state_arc.models_dir.join(&model_info.filename);

    if !model_path.exists() {
        return Err("Model file not found. Download it first.".to_string());
    }
    if !is_valid_gguf_file(&model_path) {
        return Err(
            "This model file is incomplete or invalid. Delete it and download the model again."
                .to_string(),
        );
    }

    // Get settings - clone to avoid holding lock across await
    let settings = state_arc.settings.read().await.clone();

    // Keep llama.cpp separate from AiMitra's API server (API: settings.port, llama: settings.port + 1).
    let llama_port = settings
        .port
        .checked_add(1)
        .ok_or("API port cannot be 65535 because llama-server uses the next port")?;

    // Start llama.cpp server process
    let (tx, _rx) = mpsc::unbounded_channel::<String>();

    let llama_bin = find_llama_binary(Some(&engine_dir(&state_arc.models_dir))).ok_or(
        "The AI engine (llama-server) is not installed yet. Use \"Install engine\" in AiMitra, or put llama-server on your PATH.",
    )?;

    let context = effective_context(
        settings.context_length,
        model_info.context_length,
        settings.low_ram_mode,
    );
    let threads = resolve_threads(settings.threads);

    let mut cmd = tokio::process::Command::new(&llama_bin);
    cmd.arg("-m")
        .arg(&model_path)
        .arg("-c")
        .arg(context.to_string())
        .arg("-np")
        .arg("1")
        .arg("--temp")
        .arg(settings.temperature.to_string())
        .arg("--top-p")
        .arg(settings.top_p.to_string())
        .arg("-t")
        .arg(threads.to_string())
        .arg("-ngl")
        .arg(settings.gpu_layers.to_string())
        .arg("-b")
        .arg(settings.batch_size.to_string())
        .arg("--port")
        .arg(llama_port.to_string())
        .arg("--host")
        .arg("127.0.0.1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .stdin(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start llama-server: {}", e))?;
    let _child_pid = child.id();

    // Monitor stdout/stderr
    if let Some(stdout) = child.stdout.take() {
        let state_arc_stdout = state_arc.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                debug!("llama-server: {}", line);
                if line.contains("tokens per second") || line.contains("tok/s") {
                    if let Some(tps) = parse_tokens_per_second(&line) {
                        *state_arc_stdout.last_tokens_per_second.write().await = Some(tps);
                    }
                }
            }
        });
    }

    if let Some(stderr) = child.stderr.take() {
        let _state_arc_stderr = state_arc.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let reader = BufReader::new(stderr);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                debug!("llama-server: {}", line);
            }
        });
    }

    // Wait until llama-server reports that the model is actually ready.
    // llama.cpp returns HTTP 503 while a model is loading; that is not success.
    let client = Client::new();
    let test_url = format!("http://127.0.0.1:{}/health", llama_port);
    let deadline = Instant::now() + Duration::from_secs(90);
    let mut healthy = false;
    let mut last_health_error = "No health response received".to_string();

    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("Could not check llama-server process: {e}"))?
        {
            return Err(format!(
                "llama-server exited before the model became ready (process status: {status}). The model may be incompatible or your PC may not have enough free RAM."
            ));
        }

        match client
            .get(&test_url)
            .timeout(Duration::from_secs(3))
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => {
                healthy = true;
                break;
            }
            Ok(response) => {
                last_health_error = format!("Health endpoint returned HTTP {}", response.status());
            }
            Err(error) => {
                last_health_error = error.to_string();
            }
        }

        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    if !healthy {
        child.kill().await.ok();
        return Err(format!(
            "llama-server did not finish loading within 90 seconds. {last_health_error}. Check that the GGUF model is complete and that enough RAM is available."
        ));
    }

    // Reset the idle timer after the model is ready.
    *state_arc.last_model_activity.write().await = Instant::now();

    // Update state - acquire lock only for state update
    {
        let mut model_state = state_arc.model_state.lock();
        model_state.current_model = Some(model_id.clone());
        model_state.model_path = Some(model_path);
        model_state.llama_process = Some(child);
        model_state.sender = Some(tx);
        model_state.context_length = context;
    }

    let _ = app.emit("model:loaded", serde_json::json!({ "modelId": model_id }));
    info!(
        "Model loaded: {} (context {}, threads {})",
        model_id, context, threads
    );
    Ok(())
}

#[tauri::command]
async fn unload_model(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    unload_model_internal(state.inner().clone()).await
}

async fn unload_model_internal(state_arc: Arc<AppState>) -> Result<(), String> {
    // Kill the llama process first (if any), releasing the lock before the await.
    let process = {
        let mut model_state = state_arc.model_state.lock();
        model_state.llama_process.take()
    };
    if let Some(mut process) = process {
        process.kill().await.ok();
    }

    {
        let mut model_state = state_arc.model_state.lock();
        model_state.current_model = None;
        model_state.model_path = None;
        model_state.sender = None;
        model_state.context_length = 0;
    }
    *state_arc.last_tokens_per_second.write().await = None;

    info!("Model unloaded");
    Ok(())
}

// ============================================================================
// Chat streaming
// ============================================================================

const CHAT_SYSTEM_PROMPT: &str =
    "You are AiMitra, a concise local coding assistant running on the user's own computer. \
Give correct, runnable code in fenced code blocks that start with the language name. \
When a task needs several files, put every file in its own code block and write the file name \
after the language on the opening fence, for example ```html index.html or ```python app.py. \
Keep explanations short unless the user asks for more detail.";

/// One message sent to the model. Only "user" and "assistant" roles are accepted from the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ChatTurn {
    role: String,
    content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatResult {
    text: String,
    tokens: u32,
    generation_ms: u64,
    tokens_per_second: f32,
    stopped: bool,
}

#[derive(Debug, PartialEq)]
enum SseEvent {
    Token(String),
    Done,
    Ignore,
}

/// Parses one line of llama-server's OpenAI-style event stream. The second value is the
/// server's own tokens/second figure, which it sends with the last chunk.
fn parse_sse_line(line: &str) -> (SseEvent, Option<f32>) {
    let Some(data) = line.trim().strip_prefix("data:") else {
        return (SseEvent::Ignore, None);
    };
    let data = data.trim();
    if data == "[DONE]" {
        return (SseEvent::Done, None);
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
        return (SseEvent::Ignore, None);
    };
    let tps = value["timings"]["predicted_per_second"]
        .as_f64()
        .map(|v| v as f32);
    let event = value["choices"][0]["delta"]["content"]
        .as_str()
        .filter(|text| !text.is_empty())
        .map(|text| SseEvent::Token(text.to_string()))
        .unwrap_or(SseEvent::Ignore);
    (event, tps)
}

/// Splits complete lines off the front of a byte buffer. Working on bytes (not text) means a
/// multi-byte character that is split across two network chunks is never corrupted.
fn drain_lines(buffer: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
        let raw: Vec<u8> = buffer.drain(..=pos).collect();
        lines.push(String::from_utf8_lossy(&raw).trim_end().to_string());
    }
    lines
}

/// Some chat templates reject two messages from the same role in a row (for example when an
/// earlier answer failed). Join them instead.
fn merge_consecutive_roles(messages: &[ChatTurn]) -> Vec<ChatTurn> {
    let mut merged: Vec<ChatTurn> = Vec::new();
    for message in messages {
        match merged.last_mut() {
            Some(last) if last.role == message.role => {
                last.content.push_str("\n\n");
                last.content.push_str(&message.content);
            }
            _ => merged.push(message.clone()),
        }
    }
    merged
}

/// Keeps the newest messages that fit in `budget_chars`. If the newest message alone is too
/// large it is cut (the question comes first, attached files last, so the question survives).
fn trim_history(messages: &[ChatTurn], budget_chars: usize) -> Vec<ChatTurn> {
    let mut kept: Vec<ChatTurn> = Vec::new();
    let mut used = 0_usize;
    for message in messages.iter().rev() {
        let len = message.content.chars().count();
        if kept.is_empty() && len > budget_chars {
            let head: String = message.content.chars().take(budget_chars).collect();
            kept.push(ChatTurn {
                role: message.role.clone(),
                content: format!("{head}\n[... cut to fit the model's context window]"),
            });
            break;
        }
        if used + len > budget_chars {
            break;
        }
        used += len;
        kept.push(message.clone());
    }
    kept.reverse();
    kept
}

/// Roughly 3 characters per token for code, leaving about a third of the window for the answer.
fn history_char_budget(context_tokens: u32) -> usize {
    if context_tokens == 0 {
        return 4000;
    }
    ((context_tokens as usize) * 3 * 65 / 100).max(1500)
}

/// The context window actually requested from llama-server. Small PCs get a smaller window,
/// because the KV cache grows with it.
fn effective_context(user_setting: u32, model_max: u32, low_ram_mode: bool) -> u32 {
    let mut context = user_setting.min(model_max);
    if context < 512 {
        context = 512;
    }
    if low_ram_mode {
        context = context.min(2048);
    }
    context
}

/// "Auto" (0) uses roughly the physical core count: llama.cpp is fastest when it does not
/// compete with hyper-threads, and the UI stays responsive.
fn resolve_threads(configured: u32) -> usize {
    if configured > 0 {
        return configured as usize;
    }
    let logical = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    if logical <= 2 {
        logical
    } else if logical >= 8 {
        logical / 2
    } else {
        logical - 1
    }
}

struct StreamOutcome {
    text: String,
    chunks: u32,
    server_tps: Option<f32>,
    stopped: bool,
}

#[derive(Debug)]
enum StreamError {
    /// Could not reach llama-server (it probably exited).
    Unreachable(String),
    /// llama-server answered with an error.
    Server(String),
}

/// Sends the request and forwards tokens to `on_token` until the model finishes or `stop` fires.
/// Dropping the response closes the connection, which makes llama-server stop generating.
async fn stream_chat_core(
    client: &Client,
    url: &str,
    payload: &serde_json::Value,
    stop: &Notify,
    mut on_token: impl FnMut(&str),
) -> Result<StreamOutcome, StreamError> {
    let response = client
        .post(url)
        .json(payload)
        .send()
        .await
        .map_err(|e| StreamError::Unreachable(e.to_string()))?;

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let body: String = body.chars().take(400).collect();
        return Err(StreamError::Server(format!("HTTP {status}: {body}")));
    }

    let mut stream = response.bytes_stream();
    let mut buffer: Vec<u8> = Vec::new();
    let mut outcome = StreamOutcome {
        text: String::new(),
        chunks: 0,
        server_tps: None,
        stopped: false,
    };

    'read: loop {
        tokio::select! {
            _ = stop.notified() => {
                outcome.stopped = true;
                break 'read;
            }
            next = stream.next() => {
                let Some(chunk) = next else {
                    break 'read;
                };
                let chunk = chunk.map_err(|e| {
                    StreamError::Unreachable(format!("the connection to the model was lost: {e}"))
                })?;
                buffer.extend_from_slice(&chunk);
                for line in drain_lines(&mut buffer) {
                    let (event, tps) = parse_sse_line(&line);
                    if tps.is_some() {
                        outcome.server_tps = tps;
                    }
                    match event {
                        SseEvent::Token(token) => {
                            outcome.chunks += 1;
                            outcome.text.push_str(&token);
                            on_token(&token);
                        }
                        SseEvent::Done => break 'read,
                        SseEvent::Ignore => {}
                    }
                }
            }
        }
    }
    Ok(outcome)
}

/// Marks a reply as "in progress" so idle/minimize unloading leaves the model alone, and holds
/// the handle that the Stop button uses.
struct GenerationGuard {
    state: Arc<AppState>,
    stop: Arc<Notify>,
}

impl GenerationGuard {
    fn start(state: &Arc<AppState>) -> Result<(Self, Arc<Notify>), String> {
        let mut slot = state.generation.lock();
        if slot.is_some() {
            return Err("A reply is already being generated. Press Stop first.".to_string());
        }
        let stop = Arc::new(Notify::new());
        *slot = Some(stop.clone());
        drop(slot);
        state.active_generations.fetch_add(1, Ordering::SeqCst);
        Ok((
            Self {
                state: state.clone(),
                stop: stop.clone(),
            },
            stop,
        ))
    }
}

impl Drop for GenerationGuard {
    fn drop(&mut self) {
        self.state.active_generations.fetch_sub(1, Ordering::SeqCst);
        let mut slot = self.state.generation.lock();
        if slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &self.stop))
        {
            *slot = None;
        }
    }
}

#[tauri::command]
async fn chat_stream(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    request_id: String,
    messages: Vec<ChatTurn>,
) -> Result<ChatResult, String> {
    let state_arc = state.inner().clone();

    let (model_loaded, context_tokens) = {
        let model_state = state_arc.model_state.lock();
        (
            model_state.current_model.is_some(),
            model_state.context_length,
        )
    };
    if !model_loaded {
        return Err(
            "No model is loaded. Pick a model from the list below the message box, or download one in Models."
                .to_string(),
        );
    }

    let cleaned: Vec<ChatTurn> = messages
        .into_iter()
        .filter(|m| (m.role == "user" || m.role == "assistant") && !m.content.trim().is_empty())
        .collect();
    if cleaned.is_empty() {
        return Err("There is no message to send.".to_string());
    }

    let settings = state_arc.settings.read().await.clone();
    let port = settings
        .port
        .checked_add(1)
        .ok_or("API port cannot be 65535 because llama-server uses the next port")?;

    let mut turns = vec![ChatTurn {
        role: "system".to_string(),
        content: CHAT_SYSTEM_PROMPT.to_string(),
    }];
    turns.extend(trim_history(
        &merge_consecutive_roles(&cleaned),
        history_char_budget(context_tokens),
    ));

    let payload = serde_json::json!({
        "messages": turns,
        "stream": true,
        "temperature": settings.temperature,
        "top_p": settings.top_p,
        "max_tokens": settings.max_tokens,
    });
    let url = format!("http://127.0.0.1:{port}/v1/chat/completions");

    let (_guard, stop) = GenerationGuard::start(&state_arc)?;
    *state_arc.last_model_activity.write().await = Instant::now();

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("Could not create the HTTP client: {e}"))?;

    let started = Instant::now();
    let mut last_touch = Instant::now();
    let touch_state = state_arc.clone();
    let token_app = app.clone();
    let token_request_id = request_id.clone();
    let outcome = stream_chat_core(&client, &url, &payload, &stop, |text: &str| {
        let _ = token_app.emit(
            "chat:token",
            serde_json::json!({ "requestId": token_request_id, "text": text }),
        );
        // Keep the idle timer fresh while tokens are flowing (at most once a second).
        if last_touch.elapsed() >= Duration::from_secs(1) {
            last_touch = Instant::now();
            if let Ok(mut activity) = touch_state.last_model_activity.try_write() {
                *activity = Instant::now();
            }
        }
    })
    .await;

    match outcome {
        Ok(outcome) => {
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let tokens_per_second = outcome.server_tps.unwrap_or_else(|| {
                if elapsed_ms > 0 {
                    outcome.chunks as f32 / (elapsed_ms as f32 / 1000.0)
                } else {
                    0.0
                }
            });
            *state_arc.last_tokens_per_second.write().await = Some(tokens_per_second);
            *state_arc.last_model_activity.write().await = Instant::now();
            Ok(ChatResult {
                text: outcome.text,
                tokens: outcome.chunks,
                generation_ms: elapsed_ms,
                tokens_per_second,
                stopped: outcome.stopped,
            })
        }
        Err(StreamError::Server(detail)) => Err(format!(
            "The model could not answer ({detail}). If the conversation is very long, start a new chat."
        )),
        Err(StreamError::Unreachable(detail)) => {
            // llama-server is gone: do not keep showing a model that is not running.
            unload_model_internal(state_arc.clone()).await.ok();
            let _ = app.emit(
                "model:unloaded",
                serde_json::json!({ "reason": "crashed" }),
            );
            Err(format!(
                "The model server is not responding ({detail}). The model was unloaded; select it again to restart it."
            ))
        }
    }
}

#[tauri::command]
async fn stop_chat(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let current = state.generation.lock().clone();
    if let Some(stop) = current {
        stop.notify_one();
    }
    Ok(())
}

#[tauri::command]
async fn get_active_model(state: State<'_, Arc<AppState>>) -> Result<Option<String>, String> {
    Ok(state.model_state.lock().current_model.clone())
}

// ============================================================================
// Attaching files to a message
// ============================================================================

const MAX_ATTACH_BYTES: u64 = 200_000;
const MAX_ATTACH_CHARS: usize = 60_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AttachedFile {
    name: String,
    content: String,
    truncated: bool,
    size_bytes: u64,
}

async fn read_text_file_internal(path: &Path) -> Result<AttachedFile, String> {
    use tokio::io::AsyncReadExt;

    let metadata = tokio::fs::metadata(path)
        .await
        .map_err(|e| format!("Could not open the file: {e}"))?;
    if !metadata.is_file() {
        return Err("That is not a file.".to_string());
    }
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("Could not open the file: {e}"))?;
    let mut bytes = Vec::new();
    file.take(MAX_ATTACH_BYTES)
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| format!("Could not read the file: {e}"))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("This looks like a binary file, so it cannot be attached.".to_string());
    }

    let mut content = String::from_utf8_lossy(&bytes).into_owned();
    let mut truncated = metadata.len() > MAX_ATTACH_BYTES;
    if content.chars().count() > MAX_ATTACH_CHARS {
        content = content.chars().take(MAX_ATTACH_CHARS).collect();
        truncated = true;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    Ok(AttachedFile {
        name,
        content,
        truncated,
        size_bytes: metadata.len(),
    })
}

/// Reads a text file the user picked in the native file dialog so it can be added to a message.
#[tauri::command]
async fn read_text_file(path: String) -> Result<AttachedFile, String> {
    read_text_file_internal(Path::new(&path)).await
}

// ============================================================================
// Helpers
// ============================================================================

// ============================================================================
// llama-server engine: detect and install (Windows)
// ============================================================================

const LLAMA_LATEST_RELEASE_API: &str =
    "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest";

static ENGINE_INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Where the downloaded engine lives (next to the models folder, inside AiMitra's data folder).
fn engine_dir(models_dir: &Path) -> PathBuf {
    models_dir.parent().unwrap_or(models_dir).join("engine")
}

/// Picks the CPU-only Windows build from a release's assets, given as (name, download url).
/// llama.cpp publishes it as `llama-<tag>-bin-win-cpu-<arch>.zip`.
fn pick_windows_cpu_asset(assets: &[(String, String)], arch: &str) -> Option<(String, String)> {
    let suffix = format!("-bin-win-cpu-{arch}.zip");
    assets
        .iter()
        .find(|(name, _)| name.starts_with("llama-") && name.ends_with(&suffix))
        .cloned()
}

fn find_file_named(dir: &Path, file_name: &str, depth: u32) -> Option<PathBuf> {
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
struct EngineStatus {
    installed: bool,
    path: Option<String>,
    /// True on systems where AiMitra can download the engine by itself.
    can_auto_install: bool,
}

#[tauri::command]
async fn check_engine(state: State<'_, Arc<AppState>>) -> Result<EngineStatus, String> {
    let found = find_llama_binary(Some(&engine_dir(&state.models_dir)));
    Ok(EngineStatus {
        installed: found.is_some(),
        path: found.map(|p| p.display().to_string()),
        can_auto_install: cfg!(target_os = "windows"),
    })
}

struct InstallGuard;

impl InstallGuard {
    fn acquire() -> Option<Self> {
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
async fn install_engine(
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

fn find_llama_binary(engine_dir: Option<&Path>) -> Option<PathBuf> {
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
        "./llama.cpp/build/bin/llama-server",
        "./llama.cpp/build/bin/Release/llama-server.exe",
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

fn parse_tokens_per_second(line: &str) -> Option<f32> {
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

fn detect_gpu() -> Option<String> {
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

async fn save_settings_to_disk(_state: &Arc<AppState>, settings: &Settings) -> Result<(), String> {
    let config_dir = dirs::config_dir().ok_or("No config dir")?.join("aimitra");
    std::fs::create_dir_all(&config_dir).map_err(|e| e.to_string())?;
    let settings_path = config_dir.join("settings.json");
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    tokio::fs::write(settings_path, json)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn load_settings_from_disk(state: &Arc<AppState>) -> Result<(), String> {
    let config_dir = dirs::config_dir().ok_or("No config dir")?.join("aimitra");
    let settings_path = config_dir.join("settings.json");
    if settings_path.exists() {
        let json = tokio::fs::read_to_string(settings_path)
            .await
            .map_err(|e| e.to_string())?;
        let settings: Settings = serde_json::from_str(&json).map_err(|e| e.to_string())?;
        *state.settings.write().await = settings;
    }
    Ok(())
}

async fn restart_api_server(state: &State<'_, Arc<AppState>>, port: u16) -> Result<(), String> {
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

async fn stop_api_server(state: &Arc<AppState>) -> Result<(), String> {
    let mut guard = state.api_server.lock();
    if let Some(handle) = guard.take() {
        handle.abort();
    }
    Ok(())
}

/// True for the host names a local client uses to reach this server. Anything else (for example a
/// web page that points its own domain at 127.0.0.1, "DNS rebinding") is refused.
fn host_is_loopback(host: &str) -> bool {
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
async fn guard_local_only(request: Request, next: Next) -> Response {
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

fn api_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health_check))
        .route("/v1/completions", post(completions_handler))
        .route("/v1/models", get(models_handler))
        .layer(axum::middleware::from_fn(guard_local_only))
        .with_state(state)
}

async fn run_api_server(state: Arc<AppState>, port: u16) {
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

async fn health_check() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn completions_handler(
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

async fn models_handler(AxumState(state): AxumState<Arc<AppState>>) -> impl IntoResponse {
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

// ============================================================================
// Code runner (user-initiated "Run" and "Open in VS Code" buttons)
// ============================================================================

const MAX_RUN_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_RUN_CODE_BYTES: usize = 256 * 1024;
const RUN_TIMEOUT: Duration = Duration::from_secs(15);

#[cfg(windows)]
const PYTHON_CANDIDATES: &[&str] = &["python", "py"];
#[cfg(not(windows))]
const PYTHON_CANDIDATES: &[&str] = &["python3", "python"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunResult {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    timed_out: bool,
}

/// Keep in sync with `runnableLanguage` in src/lib/messageParts.ts.
fn normalize_language(language: &str) -> Option<&'static str> {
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

fn find_runner(language: &str) -> Option<PathBuf> {
    let candidates: &[&str] = match language {
        "python" => PYTHON_CANDIDATES,
        _ => &["node"],
    };
    candidates.iter().find_map(|name| which::which(name).ok())
}

fn missing_runner_message(language: &str) -> String {
    if language == "python" {
        "Python was not found. Install it from python.org (tick \"Add python.exe to PATH\"), then restart AiMitra.".to_string()
    } else {
        "Node.js was not found. Install it from nodejs.org, then restart AiMitra.".to_string()
    }
}

fn lossy_truncated(bytes: &[u8]) -> String {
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

async fn run_code_internal(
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
async fn run_code(language: String, code: String) -> Result<RunResult, String> {
    run_code_internal(&language, &code, RUN_TIMEOUT).await
}

/// The small script that runs a snippet in its own console window and keeps the window open
/// afterwards so the output can be read. `%` is doubled because cmd.exe expands it inside scripts.
fn terminal_script(runner: &Path, file: &Path, title: &str) -> String {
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
async fn run_in_terminal(language: String, code: String) -> Result<String, String> {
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

// ============================================================================
// Projects: several files, VS Code, and running them
// ============================================================================

const MAX_PROJECT_FILES: usize = 40;
const MAX_PROJECT_FILE_BYTES: usize = 200_000;
const MAX_PROJECT_TOTAL_BYTES: usize = 1_000_000;

#[derive(Debug, Clone, Deserialize)]
struct ProjectFile {
    path: String,
    content: String,
}

fn projects_root() -> PathBuf {
    dirs::document_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("AiMitra Projects")
}

/// Turns a file name from the model into a safe relative path, or None if it could escape the
/// project folder (absolute path, drive letter, `..`, odd characters).
fn safe_relative_path(raw: &str) -> Option<PathBuf> {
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

fn sanitize_project_name(name: &str) -> String {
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

async fn save_project_internal(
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
async fn save_project(name: String, files: Vec<ProjectFile>) -> Result<String, String> {
    let root = projects_root();
    let dir = save_project_internal(&root, &name, &files).await?;
    Ok(dir.display().to_string())
}

/// Accepts only folders that AiMitra created itself.
fn checked_project_dir(dir: &str) -> Result<PathBuf, String> {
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
async fn open_project_in_vscode(dir: String) -> Result<String, String> {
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
enum RunPlan {
    /// Commands run one after another in the project folder. The first word of each is the program.
    Commands(Vec<Vec<String>>),
    OpenInBrowser,
}

/// Decides how to run a file, by its extension. Only fixed, known commands are ever used.
fn plan_run(entry: &Path) -> Option<RunPlan> {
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

fn install_hint(program: &str) -> &'static str {
    match program {
        "python" => "Install Python from python.org",
        "node" => "Install Node.js from nodejs.org",
        "java" => "Install a JDK (for example Temurin from adoptium.net)",
        "go" => "Install Go from go.dev",
        "gcc" | "g++" => "Install a C/C++ compiler (for example MSYS2/MinGW)",
        _ => "Install it and make sure it is on your PATH",
    }
}

fn project_run_script(dir: &Path, programs: &[(PathBuf, Vec<String>)], title: &str) -> String {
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
async fn run_project(dir: String, entry: String) -> Result<String, String> {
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
            let mut cmd = tokio::process::Command::new("cmd");
            scrub_env(&mut cmd);
            cmd.arg("/C").arg("start").arg("").arg(&full);
            #[cfg(windows)]
            cmd.creation_flags(0x0800_0000);
            cmd.spawn()
                .map_err(|e| format!("Could not open the browser: {e}"))?;
            Ok("Opened in your browser.".to_string())
        }
        RunPlan::Commands(commands) => {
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

// ============================================================================
// Project intelligence (project-aware chat)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectSummaryDto {
    root: String,
    name: String,
    files: usize,
    chunks: usize,
    bytes: u64,
    languages: Vec<(String, usize)>,
    frameworks: Vec<String>,
    key_files: Vec<String>,
    skipped: usize,
    truncated: bool,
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
struct ProjectContextDto {
    /// Text to add to the question: overview plus relevant code with line numbers.
    context: String,
    /// The "path:start-end" references that were included.
    references: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectRefreshDto {
    summary: ProjectSummaryDto,
    added: usize,
    changed: usize,
    removed: usize,
}

/// Scans the chosen folder (never the whole drive) and keeps the index in memory.
#[tauri::command]
async fn index_project(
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
async fn refresh_project(state: State<'_, Arc<AppState>>) -> Result<ProjectRefreshDto, String> {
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
async fn project_context(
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
async fn clear_project(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    *state.project.lock() = None;
    Ok(())
}

fn extension_for(language: &str) -> &'static str {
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
async fn open_in_editor(language: String, code: String) -> Result<String, String> {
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

// ============================================================================
// Thermal & Power Management
// ============================================================================

async fn thermal_monitor_loop(state: Arc<AppState>, handle: tauri::AppHandle) {
    let mut interval = interval(Duration::from_secs(5)); // Check every 5 seconds
                                                         // Note: a full idle timer with accurate wall-clock tracking can be added later.
                                                         // The idle_monitor_loop handles auto-unload based on generation activity.
    loop {
        interval.tick().await;

        // Get current settings
        let settings = state.settings.read().await.clone();
        if !settings.thermal_throttle_enabled {
            continue;
        }

        // Check CPU temperature and usage
        let (cpu_usage, cpu_temp) = {
            let mut sys = state.system.lock();
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            (sys.global_cpu_usage(), get_cpu_temperature().unwrap_or(0.0))
        };

        // Determine thermal state
        let thermal_state = determine_thermal_state(cpu_temp, cpu_usage);
        let power_profile = settings.power_profile.clone();

        // Apply thermal throttling if needed
        if thermal_state == "throttling" || thermal_state == "hot" {
            apply_thermal_throttle(&state, &settings, thermal_state.clone()).await;
            // Under thermal load, treat as active to avoid conflicting idle unload logic.
        } else {
            // Check for idle state (no generation activity)
            // Track generation activity (future: use for finer-grained idle timing)
            let _ = *state.last_tokens_per_second.read().await;
        }

        // Emit thermal state to frontend
        let _ = handle.emit(
            "thermal:state",
            serde_json::json!({
                "thermal_state": thermal_state,
                "cpu_temp": cpu_temp,
                "cpu_usage": cpu_usage,
                "power_profile": power_profile,
            }),
        );
    }
}

async fn idle_monitor_loop(state: Arc<AppState>, app: tauri::AppHandle) {
    let mut interval = interval(Duration::from_secs(30));

    loop {
        interval.tick().await;

        // Never unload while a reply is streaming.
        if state.active_generations.load(Ordering::SeqCst) > 0 {
            continue;
        }

        let settings = state.settings.read().await.clone();
        if settings.auto_unload_idle_minutes == 0 {
            continue;
        }

        let idle_limit = Duration::from_secs(settings.auto_unload_idle_minutes as u64 * 60);
        let idle_for = state.last_model_activity.read().await.elapsed();
        if idle_for < idle_limit {
            continue;
        }

        let process = {
            let mut model_state = state.model_state.lock();
            if state.active_generations.load(Ordering::SeqCst) > 0 {
                continue;
            }
            if model_state.current_model.is_none() {
                None
            } else {
                info!(
                    "Auto-unloading model after {} minutes of inactivity",
                    settings.auto_unload_idle_minutes
                );
                model_state.current_model = None;
                model_state.model_path = None;
                model_state.sender = None;
                model_state.llama_process.take()
            }
        };

        if let Some(mut process) = process {
            let _ = process.start_kill();
            let _ = app.emit("model:unloaded", serde_json::json!({ "reason": "idle" }));
        }
        *state.last_tokens_per_second.write().await = None;
        *state.last_model_activity.write().await = Instant::now();
    }
}

fn get_cpu_temperature() -> Option<f32> {
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        // Try WMI for CPU temperature
        if let Ok(output) = Command::new("wmic")
            .args([
                "/namespace:\\\\root\\wmi",
                "path",
                "MSAcpi_ThermalZoneTemperature",
                "get",
                "CurrentTemperature",
            ])
            .output()
        {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines().skip(1) {
                let line = line.trim();
                if let Ok(temp_k) = line.parse::<f32>() {
                    // Convert from tenths of Kelvin to Celsius
                    return Some((temp_k / 10.0) - 273.15);
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        // Read from thermal zone
        if let Ok(temp_str) = std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp") {
            if let Ok(temp_millic) = temp_str.trim().parse::<f32>() {
                return Some(temp_millic / 1000.0);
            }
        }
    }
    None
}

fn determine_thermal_state(cpu_temp: f32, cpu_usage: f32) -> String {
    // Thermal state logic
    if cpu_temp > 90.0 || cpu_usage > 95.0 {
        "throttling"
    } else if cpu_temp > 80.0 || cpu_usage > 85.0 {
        "hot"
    } else if cpu_temp > 70.0 || cpu_usage > 70.0 {
        "warm"
    } else {
        "normal"
    }
    .to_string()
}

async fn apply_thermal_throttle(
    state: &Arc<AppState>,
    _settings: &Settings,
    thermal_state: String,
) {
    let mut model_state = state.model_state.lock();

    if let Some(process) = model_state.llama_process.as_mut() {
        match thermal_state.as_str() {
            "throttling" => {
                // Severe throttling: reduce threads, pause generation
                #[cfg(target_os = "windows")]
                {
                    use std::process::Command;
                    // Lower process priority
                    let _ = Command::new("wmic")
                        .args([
                            "process",
                            "where",
                            &format!("ProcessId={}", process.id().unwrap_or(0)),
                            "call",
                            "setpriority",
                            "16384",
                        ]) // BELOW_NORMAL_PRIORITY_CLASS
                        .output();
                }
                #[cfg(target_os = "linux")]
                {
                    use std::process::Command;
                    let _ = Command::new("renice")
                        .args(["10", "-p", &process.id().unwrap_or(0).to_string()])
                        .output();
                }
            }
            "hot" => {
                // Moderate: reduce CPU affinity or priority slightly
                #[cfg(target_os = "windows")]
                {
                    use std::process::Command;
                    let _ = Command::new("wmic")
                        .args([
                            "process",
                            "where",
                            &format!("ProcessId={}", process.id().unwrap_or(0)),
                            "call",
                            "setpriority",
                            "32768",
                        ]) // NORMAL_PRIORITY_CLASS
                        .output();
                }
            }
            _ => {}
        }
    }
}

async fn apply_power_profile_settings(state: &Arc<AppState>, profile: &str) {
    let mut settings = state.settings.write().await;

    match profile {
        "battery_saver" => {
            settings.max_cpu_percent = 50;
            settings.gpu_layers = 0;
            settings.batch_size = 128;
            settings.threads = 2;
            settings.quantize_kv_cache = true;
            settings.low_ram_mode = true;
        }
        "balanced" => {
            settings.max_cpu_percent = 80;
            settings.batch_size = 512;
            settings.threads = 0; // auto
            settings.quantize_kv_cache = true;
            settings.low_ram_mode = false;
        }
        "performance" => {
            settings.max_cpu_percent = 0; // unlimited
            settings.batch_size = 2048;
            settings.threads = 0; // auto
            settings.quantize_kv_cache = true;
            settings.low_ram_mode = false;
        }
        _ => {}
    }
}

// Tauri commands for thermal management
#[tauri::command]
async fn set_power_profile(state: State<'_, Arc<AppState>>, profile: String) -> Result<(), String> {
    let valid_profiles = ["battery_saver", "balanced", "performance"];
    if !valid_profiles.contains(&profile.as_str()) {
        return Err("Invalid power profile".to_string());
    }

    apply_power_profile_settings(&state, &profile).await;

    // Save to disk
    let settings = state.settings.read().await.clone();
    save_settings_to_disk(state.inner(), &settings).await?;

    info!("Power profile changed to: {}", profile);
    Ok(())
}

#[tauri::command]
async fn get_thermal_state(state: State<'_, Arc<AppState>>) -> Result<serde_json::Value, String> {
    let state_arc = state.inner().clone();

    // Drop the lock before any await to avoid Send issues
    let cpu_usage = {
        let mut sys = state_arc.system.lock();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.global_cpu_usage()
    };
    let cpu_temp = get_cpu_temperature().unwrap_or(0.0);
    let thermal_state = determine_thermal_state(cpu_temp, cpu_usage);
    let settings = state_arc.settings.read().await.clone();

    Ok(serde_json::json!({
        "thermal_state": thermal_state,
        "cpu_temp": cpu_temp,
        "cpu_usage": cpu_usage,
        "power_profile": settings.power_profile,
        "max_cpu_percent": settings.max_cpu_percent,
    }))
}

#[tauri::command]
async fn set_thermal_throttle(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<(), String> {
    let mut settings = state.settings.write().await;
    settings.thermal_throttle_enabled = enabled;
    drop(settings);

    let settings = state.settings.read().await.clone();
    save_settings_to_disk(state.inner(), &settings).await?;

    Ok(())
}

#[tauri::command]
async fn set_auto_unload(state: State<'_, Arc<AppState>>, minutes: u32) -> Result<(), String> {
    let mut settings = state.settings.write().await;
    settings.auto_unload_idle_minutes = minutes;
    drop(settings);

    let settings = state.settings.read().await.clone();
    save_settings_to_disk(state.inner(), &settings).await?;

    Ok(())
}

#[tauri::command]
async fn set_unload_on_minimize(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<(), String> {
    let mut settings = state.settings.write().await;
    settings.unload_on_minimize = enabled;
    drop(settings);

    let settings = state.settings.read().await.clone();
    save_settings_to_disk(state.inner(), &settings).await?;

    Ok(())
}

#[tauri::command]
async fn set_max_cpu_percent(state: State<'_, Arc<AppState>>, percent: u32) -> Result<(), String> {
    let state_arc = state.inner().clone();
    let percent = percent.min(100);
    {
        let mut settings = state_arc.settings.write().await;
        settings.max_cpu_percent = percent;
        drop(settings);

        let settings = state_arc.settings.read().await.clone();
        save_settings_to_disk(&state_arc, &settings).await?;
    }

    // Apply to running llama process if any
    let pid = {
        let model_state = state_arc.model_state.lock();
        model_state.llama_process.as_ref().and_then(|p| p.id())
    };
    if let Some(pid) = pid {
        apply_cpu_limit(pid, percent).await;
    }

    Ok(())
}

async fn apply_cpu_limit(pid: u32, max_percent: u32) {
    if max_percent == 0 || max_percent >= 100 {
        return; // No limit
    }

    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        // Use Process Governor or similar for CPU limiting
        // This is a simplified approach - in production use proper CPU limiting
        let _ = Command::new("powershell")
            .args([
                "-Command",
                &format!(
                    "Get-Process -Id {} | ForEach-Object {{ $_.PriorityClass = 'BelowNormal' }}",
                    pid
                ),
            ])
            .output();
    }
    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let _ = Command::new("cpulimit")
            .args(["-p", &pid.to_string(), "-l", &max_percent.to_string(), "-z"])
            .output();
    }
}

// ============================================================================
// Main
// ============================================================================

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let models_dir = data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("aimitra")
        .join("models");

    let app_state = Arc::new(AppState::new(models_dir.clone())?);

    // Load settings from disk (best-effort; the app can run with defaults)
    let state_clone = app_state.clone();
    std::thread::spawn(move || {
        if let Ok(rt) = tokio::runtime::Runtime::new() {
            let _ = rt.block_on(load_settings_from_disk(&state_clone));
        }
    });

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .manage(app_state)
        .setup(|app| {
            let handle = app.handle();
            let state = handle.state::<Arc<AppState>>();

            // Start API server if enabled
            let settings = state.settings.blocking_read();
            if settings.enable_api {
                let port = settings.port;
                drop(settings);

                let state_clone = state.inner().clone();
                let api_handle = tauri::async_runtime::spawn(async move {
                    run_api_server(state_clone, port).await;
                });

                *state.api_server.lock() = Some(api_handle);
            }

            // System stats updater (includes thermal monitoring)
            let state_clone = state.inner().clone();
            let handle_clone = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = interval(Duration::from_secs(2));
                loop {
                    interval.tick().await;
                    // Build stats without going through the Tauri State wrapper.
                    let (ram_used, ram_total, cpu_usage, cpu_temperature) = {
                        let mut sys = state_clone.system.lock();
                        sys.refresh_memory();
                        sys.refresh_cpu_usage();
                        let ram_used = sys.used_memory();
                        let ram_total = sys.total_memory();
                        let cpu_usage = sys.global_cpu_usage();
                        let cpu_temperature = get_cpu_temperature();
                        (ram_used, ram_total, cpu_usage, cpu_temperature)
                    };
                    let (model_loaded, model_name) = {
                        let model_state = state_clone.model_state.lock();
                        (
                            model_state.current_model.is_some(),
                            model_state.current_model.clone(),
                        )
                    };
                    let tokens_per_second = *state_clone.last_tokens_per_second.read().await;
                    let settings = state_clone.settings.read().await.clone();
                    let thermal_state =
                        determine_thermal_state(cpu_temperature.unwrap_or(0.0), cpu_usage);
                    let stats = SystemStats {
                        ram_used,
                        ram_total,
                        cpu_usage,
                        cpu_temperature,
                        model_loaded,
                        model_name,
                        tokens_per_second,
                        power_profile: settings.power_profile,
                        thermal_state,
                    };
                    let _ = handle_clone.emit("system:stats", stats);
                }
            });

            // Thermal monitoring & power management
            let state_clone = state.inner().clone();
            let handle_clone = handle.clone();
            let thermal_handle = tauri::async_runtime::spawn(async move {
                thermal_monitor_loop(state_clone, handle_clone).await;
            });
            *state.thermal_monitor.lock() = Some(thermal_handle);

            // Idle timer for auto-unload
            let state_clone = state.inner().clone();
            let idle_app = app.handle().clone();
            let idle_handle = tauri::async_runtime::spawn(async move {
                idle_monitor_loop(state_clone, idle_app).await;
            });
            *state.idle_timer.lock() = Some(idle_handle);

            // Unload only when the window is actually minimized, not whenever it
            // loses focus (for example, when the user switches to Git Bash).
            let state_clone = state.inner().clone();
            if let Some(window) = app.get_webview_window("main") {
                let window_for_event = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::Focused(focused) = event {
                        if *focused {
                            return;
                        }

                        let state = state_clone.clone();
                        let window = window_for_event.clone();
                        let event_app = window_for_event.app_handle().clone();
                        tauri::async_runtime::spawn(async move {
                            let settings = state.settings.read().await.clone();
                            let actually_minimized = matches!(window.is_minimized(), Ok(true));

                            if settings.unload_on_minimize && actually_minimized {
                                let model_loaded = {
                                    let ms = state.model_state.lock();
                                    ms.current_model.is_some()
                                };
                                let generating =
                                    state.active_generations.load(Ordering::SeqCst) > 0;
                                if model_loaded && !generating {
                                    info!("Auto-unloading model because the window was minimized");
                                    {
                                        let mut ms = state.model_state.lock();
                                        if let Some(mut process) = ms.llama_process.take() {
                                            let _ = process.start_kill();
                                        }
                                        ms.current_model = None;
                                        ms.model_path = None;
                                        ms.sender = None;
                                        ms.context_length = 0;
                                    }
                                    let _ = event_app.emit(
                                        "model:unloaded",
                                        serde_json::json!({ "reason": "minimized" }),
                                    );
                                    *state.last_tokens_per_second.write().await = None;
                                }
                            }
                        });
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            get_system_info,
            get_system_stats,
            check_internet,
            get_system_theme,
            list_downloaded_models,
            download_model,
            delete_model,
            load_model,
            unload_model,
            chat_stream,
            stop_chat,
            get_active_model,
            check_engine,
            install_engine,
            read_text_file,
            // Thermal management commands
            set_power_profile,
            get_thermal_state,
            set_thermal_throttle,
            set_auto_unload,
            set_unload_on_minimize,
            set_max_cpu_percent,
            run_code,
            open_in_editor,
            run_in_terminal,
            save_project,
            open_project_in_vscode,
            run_project,
            index_project,
            refresh_project,
            project_context,
            clear_project,
            workspace_commands::ws_list_projects,
            workspace_commands::ws_list_dir,
            workspace_commands::ws_read_file,
            workspace_commands::ws_write_file,
            workspace_commands::ws_create_file,
            workspace_commands::ws_create_dir,
            workspace_commands::ws_rename,
            workspace_commands::ws_trash,
            workspace_commands::ws_snapshot_create,
            workspace_commands::ws_snapshot_list,
            workspace_commands::ws_snapshot_restore,
            workspace_commands::ws_snapshot_changes,
            workspace_commands::ws_diff,
            workspace_commands::ws_preview_write,
            workspace_commands::ws_git_status,
            workspace_commands::ws_git_init,
            workspace_commands::ws_git_commit,
            workspace_commands::ws_dev_start,
            workspace_commands::ws_dev_stop,
            workspace_commands::ws_dev_status,
            workspace_commands::ws_open_url,
        ])
        .build(tauri::generate_context!())
        .map_err(|e| {
            error!("Tauri application error: {}", e);
            e
        })?
        .run(|app, event| {
            // Quitting AiMitra must not leave llama-server running (and holding RAM) in the background.
            if let tauri::RunEvent::Exit = event {
                if let Some(state) = app.try_state::<Arc<AppState>>() {
                    workspace_commands::stop_dev_server(&state);
                    let process = state.model_state.lock().llama_process.take();
                    if let Some(mut process) = process {
                        let _ = process.start_kill();
                    }
                }
            }
        });
    Ok(())
}

fn main() {
    run().expect("Application failed to start");
}

#[cfg(test)]
mod tests {
    use super::*;

    const ERROR_BODY: &[u8] = b"Invalid username or password.";

    fn unique_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("aimitra-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn fake_gguf_bytes() -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.resize(1_200_000, 7);
        bytes
    }

    async fn denied() -> (StatusCode, &'static str) {
        (StatusCode::UNAUTHORIZED, "Invalid username or password.")
    }

    async fn ok_with_error_text() -> &'static str {
        "Invalid username or password."
    }

    use std::sync::atomic::AtomicUsize as TestCounter;

    static FLAKY_CALLS: TestCounter = TestCounter::new(0);

    /// First request: sends only part of the file, then breaks the connection.
    /// Later requests: honour `Range: bytes=N-` with a 206 answer.
    async fn flaky_model(headers: axum::http::HeaderMap) -> Response {
        let bytes = fake_gguf_bytes();
        let total = bytes.len();
        let call = FLAKY_CALLS.fetch_add(1, Ordering::SeqCst);
        if call == 0 {
            let half = bytes[..total / 2].to_vec();
            let stream = futures::stream::iter(vec![
                Ok::<_, std::io::Error>(half),
                Err(std::io::Error::other("connection reset")),
            ]);
            return Response::builder()
                .header(header::CONTENT_LENGTH, total)
                .body(Body::from_stream(stream))
                .unwrap();
        }
        let start = headers
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("bytes="))
            .and_then(|v| v.strip_suffix('-'))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        Response::builder()
            .status(if start > 0 {
                StatusCode::PARTIAL_CONTENT
            } else {
                StatusCode::OK
            })
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{}/{total}", total - 1),
            )
            .body(Body::from(bytes[start..].to_vec()))
            .unwrap()
    }

    async fn linked_model() -> Response {
        Response::builder()
            .header("x-linked-etag", format!("\"{}\"", "0".repeat(64)))
            .body(Body::from(fake_gguf_bytes()))
            .unwrap()
    }

    async fn good_model() -> Vec<u8> {
        fake_gguf_bytes()
    }

    async fn serve() -> String {
        let app = Router::new()
            .route("/denied", get(denied))
            .route("/error-text", get(ok_with_error_text))
            .route("/model", get(good_model))
            .route("/flaky", get(flaky_model))
            .route("/linked", get(linked_model));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    #[test]
    fn rejects_the_29_byte_error_text_that_was_once_saved_as_a_model() {
        let dir = unique_dir("error-text");
        let path = dir.join("model.gguf");
        std::fs::write(&path, ERROR_BODY).unwrap();
        assert_eq!(ERROR_BODY.len(), 29);
        assert!(!is_valid_gguf_file(&path));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_large_file_without_gguf_magic() {
        let dir = unique_dir("no-magic");
        let path = dir.join("model.gguf");
        std::fs::write(&path, vec![0_u8; 2 * 1024 * 1024]).unwrap();
        assert!(!is_valid_gguf_file(&path));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_tiny_file_even_with_gguf_magic() {
        let dir = unique_dir("tiny");
        let path = dir.join("model.gguf");
        std::fs::write(&path, b"GGUF-but-far-too-small").unwrap();
        assert!(!is_valid_gguf_file(&path));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn accepts_plausible_gguf_file() {
        let dir = unique_dir("plausible");
        let path = dir.join("model.gguf");
        std::fs::write(&path, fake_gguf_bytes()).unwrap();
        assert!(is_valid_gguf_file(&path));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn registry_entries_are_well_formed() {
        let registry = get_model_registry();
        assert!(!registry.is_empty());
        let mut ids = std::collections::HashSet::new();
        let mut filenames = std::collections::HashSet::new();
        for model in &registry {
            assert!(ids.insert(model.id.clone()), "duplicate id {}", model.id);
            assert!(
                filenames.insert(model.filename.clone()),
                "duplicate filename {}",
                model.filename
            );
            assert!(model.filename.ends_with(".gguf"));
            assert!(
                !model.filename.contains('/')
                    && !model.filename.contains('\\')
                    && !model.filename.contains(".."),
                "unsafe filename {}",
                model.filename
            );
            for url in std::iter::once(&model.url).chain(model.mirrors.iter()) {
                assert!(
                    url.starts_with("https://huggingface.co/"),
                    "{} must be served by the origin repository, got {url}",
                    model.id
                );
                assert!(
                    url.ends_with(&model.filename),
                    "{} url/filename mismatch",
                    model.id
                );
            }
        }
    }

    #[test]
    fn partial_files_use_a_part_suffix() {
        let final_path = Path::new("models").join("a.gguf");
        assert_eq!(
            partial_path(&final_path).file_name().unwrap(),
            "a.gguf.part"
        );
    }

    #[tokio::test]
    async fn http_401_is_rejected_and_leaves_no_files() {
        let base = serve().await;
        let dir = unique_dir("http-401");
        let target = dir.join("m.gguf");
        let (tx, _rx) = broadcast::channel(16);

        let err = try_download_from_url(
            &Client::new(),
            &format!("{base}/denied"),
            &target,
            "",
            "m",
            &tx,
        )
        .await
        .unwrap_err();

        assert!(err.to_string().contains("401"), "unexpected error: {err:#}");
        assert!(!target.exists());
        assert!(!partial_path(&target).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn http_200_error_text_is_rejected_and_cleaned_up() {
        let base = serve().await;
        let dir = unique_dir("http-200-text");
        let target = dir.join("m.gguf");
        let (tx, _rx) = broadcast::channel(16);

        let err = try_download_from_url(
            &Client::new(),
            &format!("{base}/error-text"),
            &target,
            "",
            "m",
            &tx,
        )
        .await
        .unwrap_err();

        assert!(
            err.to_string().contains("not a valid GGUF"),
            "unexpected error: {err:#}"
        );
        assert!(!target.exists());
        assert!(!partial_path(&target).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn valid_download_is_published_atomically() {
        let base = serve().await;
        let dir = unique_dir("good");
        let target = dir.join("m.gguf");
        let (tx, _rx) = broadcast::channel(16);
        let expected = hex::encode(Sha256::digest(fake_gguf_bytes()));

        try_download_from_url(
            &Client::new(),
            &format!("{base}/model"),
            &target,
            &expected,
            "m",
            &tx,
        )
        .await
        .expect("download should succeed");

        assert!(is_valid_gguf_file(&target));
        assert!(!partial_path(&target).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn checksum_mismatch_is_rejected_and_keeps_existing_model() {
        let base = serve().await;
        let dir = unique_dir("bad-sha");
        let target = dir.join("m.gguf");
        std::fs::write(&target, fake_gguf_bytes()).unwrap();
        let (tx, _rx) = broadcast::channel(16);
        let wrong = "0".repeat(64);

        let err = try_download_from_url(
            &Client::new(),
            &format!("{base}/model"),
            &target,
            &wrong,
            "m",
            &tx,
        )
        .await
        .unwrap_err();

        assert!(
            err.to_string().contains("Checksum mismatch"),
            "unexpected error: {err:#}"
        );
        assert!(
            is_valid_gguf_file(&target),
            "existing model must survive a failed re-download"
        );
        assert!(!partial_path(&target).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_python_and_javascript_are_runnable() {
        assert_eq!(normalize_language("Python"), Some("python"));
        assert_eq!(normalize_language(" py "), Some("python"));
        assert_eq!(normalize_language("JS"), Some("javascript"));
        assert_eq!(normalize_language("rust"), None);
        assert_eq!(normalize_language(""), None);
    }

    #[test]
    fn editor_extension_is_never_taken_from_user_input_verbatim() {
        assert_eq!(extension_for("python"), "py");
        assert_eq!(extension_for("../../evil"), "txt");
        assert_eq!(extension_for("exe"), "txt");
    }

    #[test]
    fn long_output_is_truncated() {
        let big = vec![b'a'; MAX_RUN_OUTPUT_BYTES + 10];
        let text = lossy_truncated(&big);
        assert!(text.contains("output truncated"));
        assert!(text.len() < big.len() + 100);
    }

    #[tokio::test]
    async fn unsupported_language_and_empty_code_are_rejected() {
        let limit = Duration::from_secs(5);
        assert!(run_code_internal("rust", "fn main() {}", limit)
            .await
            .is_err());
        assert!(run_code_internal("python", "   ", limit).await.is_err());
    }

    #[tokio::test]
    async fn python_output_and_exit_code_are_captured() {
        if find_runner("python").is_none() {
            return; // Python is not installed on this machine.
        }
        let ok = run_code_internal("python", "print(1 + 1)", Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!(ok.stdout.trim(), "2");
        assert_eq!(ok.exit_code, Some(0));
        assert!(!ok.timed_out);

        let failed = run_code_internal("python", "raise SystemExit(3)", Duration::from_secs(20))
            .await
            .unwrap();
        assert_eq!(failed.exit_code, Some(3));
    }

    #[tokio::test]
    async fn runaway_program_is_stopped_by_the_timeout() {
        if find_runner("python").is_none() {
            return;
        }
        let result = run_code_internal("python", "while True: pass", Duration::from_secs(1))
            .await
            .unwrap();
        assert!(result.timed_out);
        assert_eq!(result.exit_code, None);
    }

    // ---- chat engine ------------------------------------------------------

    fn turn(role: &str, content: &str) -> ChatTurn {
        ChatTurn {
            role: role.to_string(),
            content: content.to_string(),
        }
    }

    #[test]
    fn sse_lines_are_parsed() {
        let token = r#"data: {"choices":[{"delta":{"content":"Hi"}}]}"#;
        assert_eq!(parse_sse_line(token).0, SseEvent::Token("Hi".to_string()));
        assert_eq!(parse_sse_line("data: [DONE]").0, SseEvent::Done);
        assert_eq!(parse_sse_line(": keep-alive").0, SseEvent::Ignore);
        assert_eq!(parse_sse_line("data: not json").0, SseEvent::Ignore);
        let empty = r#"data: {"choices":[{"delta":{"content":""}}]}"#;
        assert_eq!(parse_sse_line(empty).0, SseEvent::Ignore);
        let last = r#"data: {"choices":[],"timings":{"predicted_per_second":12.5}}"#;
        assert_eq!(parse_sse_line(last).1, Some(12.5));
    }

    #[test]
    fn partial_lines_stay_in_the_buffer() {
        let mut buffer = b"data: a\nda".to_vec();
        assert_eq!(drain_lines(&mut buffer), vec!["data: a".to_string()]);
        assert_eq!(buffer, b"da".to_vec());
        buffer.extend_from_slice(b"ta: b\r\n\n");
        assert_eq!(
            drain_lines(&mut buffer),
            vec!["data: b".to_string(), String::new()]
        );
        assert!(buffer.is_empty());
    }

    #[test]
    fn multibyte_characters_survive_chunk_boundaries() {
        // "é" is two bytes; deliver them in separate chunks.
        let mut buffer = Vec::new();
        let full = "data: caf\u{e9}\n".as_bytes();
        buffer.extend_from_slice(&full[..full.len() - 2]);
        assert!(drain_lines(&mut buffer).is_empty());
        buffer.extend_from_slice(&full[full.len() - 2..]);
        assert_eq!(
            drain_lines(&mut buffer),
            vec!["data: caf\u{e9}".to_string()]
        );
    }

    #[test]
    fn same_role_messages_are_merged() {
        let merged = merge_consecutive_roles(&[
            turn("user", "one"),
            turn("user", "two"),
            turn("assistant", "three"),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].content, "one\n\ntwo");
    }

    #[test]
    fn history_is_trimmed_from_the_oldest_end() {
        let history = [
            turn("user", &"a".repeat(100)),
            turn("assistant", &"b".repeat(100)),
            turn("user", &"c".repeat(100)),
        ];
        let kept = trim_history(&history, 250);
        assert_eq!(kept.len(), 2);
        assert!(kept[0].content.starts_with('b'));
        assert!(kept[1].content.starts_with('c'));
    }

    #[test]
    fn an_oversized_newest_message_is_cut_not_dropped() {
        let kept = trim_history(&[turn("user", &"x".repeat(5000))], 1000);
        assert_eq!(kept.len(), 1);
        assert!(kept[0].content.starts_with(&"x".repeat(1000)));
        assert!(kept[0].content.contains("cut to fit"));
    }

    #[test]
    fn small_pcs_get_a_smaller_context_and_sane_threads() {
        assert_eq!(effective_context(4096, 32768, false), 4096);
        assert_eq!(effective_context(4096, 2048, false), 2048);
        assert_eq!(effective_context(4096, 32768, true), 2048);
        assert_eq!(effective_context(10, 32768, false), 512);
        assert_eq!(resolve_threads(6), 6);
        assert!(resolve_threads(0) >= 1);
        assert!(history_char_budget(2048) >= 1500);
    }

    fn sse(content: &str) -> String {
        format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{content}\"}}}}]}}\n\n")
    }

    async fn chat_ok() -> Response {
        let body = format!(
            "{}{}data: {{\"choices\":[],\"timings\":{{\"predicted_per_second\":12.5}}}}\n\ndata: [DONE]\n\n",
            sse("Hel"),
            sse("lo")
        );
        Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from(body))
            .unwrap()
    }

    async fn chat_bad_request() -> (StatusCode, &'static str) {
        (StatusCode::BAD_REQUEST, "context size exceeded")
    }

    async fn chat_slow() -> Response {
        let stream = futures::stream::unfold(0_u32, |i| async move {
            if i >= 200 {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            Some((Ok::<_, std::convert::Infallible>(sse("x ")), i + 1))
        });
        Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from_stream(stream))
            .unwrap()
    }

    async fn serve_chat() -> String {
        let app = Router::new()
            .route("/ok", post(chat_ok))
            .route("/bad", post(chat_bad_request))
            .route("/slow", post(chat_slow));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn a_streamed_reply_is_collected_token_by_token() {
        let base = serve_chat().await;
        let stop = Notify::new();
        let mut seen = Vec::new();
        let outcome = stream_chat_core(
            &Client::new(),
            &format!("{base}/ok"),
            &serde_json::json!({}),
            &stop,
            |t: &str| seen.push(t.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(outcome.text, "Hello");
        assert_eq!(seen, vec!["Hel".to_string(), "lo".to_string()]);
        assert_eq!(outcome.chunks, 2);
        assert_eq!(outcome.server_tps, Some(12.5));
        assert!(!outcome.stopped);
    }

    #[tokio::test]
    async fn a_server_error_is_reported_with_its_message() {
        let base = serve_chat().await;
        let stop = Notify::new();
        let err = stream_chat_core(
            &Client::new(),
            &format!("{base}/bad"),
            &serde_json::json!({}),
            &stop,
            |_: &str| {},
        )
        .await
        .err()
        .expect("should fail");
        match err {
            StreamError::Server(detail) => {
                assert!(detail.contains("400") && detail.contains("context size exceeded"))
            }
            StreamError::Unreachable(detail) => panic!("unexpected: {detail}"),
        }
    }

    #[tokio::test]
    async fn a_dead_server_is_reported_as_unreachable() {
        // Bind then drop a listener so the port is closed.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let stop = Notify::new();
        let err = stream_chat_core(
            &Client::new(),
            &format!("http://127.0.0.1:{port}/v1/chat/completions"),
            &serde_json::json!({}),
            &stop,
            |_: &str| {},
        )
        .await
        .err()
        .expect("should fail");
        assert!(matches!(err, StreamError::Unreachable(_)));
    }

    #[tokio::test]
    async fn stop_ends_generation_early_and_keeps_the_partial_text() {
        let base = serve_chat().await;
        let stop = Arc::new(Notify::new());
        let stopper = stop.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            stopper.notify_one();
        });
        let started = Instant::now();
        let outcome = stream_chat_core(
            &Client::new(),
            &format!("{base}/slow"),
            &serde_json::json!({}),
            &stop,
            |_: &str| {},
        )
        .await
        .unwrap();
        assert!(outcome.stopped);
        assert!(
            outcome.chunks > 0 && outcome.chunks < 100,
            "chunks: {}",
            outcome.chunks
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[tokio::test]
    async fn text_files_can_be_attached_but_binary_files_cannot() {
        let dir = unique_dir("attach");
        let text = dir.join("main.py");
        std::fs::write(&text, "print('hi')\n").unwrap();
        let file = read_text_file_internal(&text).await.unwrap();
        assert_eq!(file.name, "main.py");
        assert_eq!(file.content, "print('hi')\n");
        assert!(!file.truncated);

        let binary = dir.join("tool.bin");
        std::fs::write(&binary, [0_u8, 1, 2, 3]).unwrap();
        assert!(read_text_file_internal(&binary).await.is_err());

        let big = dir.join("big.txt");
        std::fs::write(&big, "a".repeat(MAX_ATTACH_CHARS + 500)).unwrap();
        let big_file = read_text_file_internal(&big).await.unwrap();
        assert!(big_file.truncated);
        assert_eq!(big_file.content.chars().count(), MAX_ATTACH_CHARS);

        assert!(read_text_file_internal(&dir).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_windows_cpu_build_is_picked_from_release_assets() {
        let assets: Vec<(String, String)> = [
            "llama-b9999-bin-win-cuda-12.4-x64.zip",
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            "llama-b9999-bin-win-cpu-arm64.zip",
            "llama-b9999-bin-win-cpu-x64.zip",
            "llama-b9999-bin-ubuntu-x64.tar.gz",
        ]
        .iter()
        .map(|n| {
            (
                n.to_string(),
                format!("https://github.com/ggml-org/llama.cpp/releases/download/b9999/{n}"),
            )
        })
        .collect();
        let (name, url) = pick_windows_cpu_asset(&assets, "x64").unwrap();
        assert_eq!(name, "llama-b9999-bin-win-cpu-x64.zip");
        assert!(url.ends_with(&name));
        assert_eq!(
            pick_windows_cpu_asset(&assets, "arm64").unwrap().0,
            "llama-b9999-bin-win-cpu-arm64.zip"
        );
        assert!(pick_windows_cpu_asset(&assets[..2], "x64").is_none());
    }

    #[test]
    fn the_engine_is_found_in_a_subfolder_and_missing_engine_is_none() {
        let dir = unique_dir("engine");
        assert!(find_llama_binary(Some(&dir)).is_none() || which::which("llama-server").is_ok());
        let nested = dir.join("build").join("bin");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("llama-server.exe"), b"x").unwrap();
        assert_eq!(
            find_file_named(&dir, "llama-server.exe", 3),
            Some(nested.join("llama-server.exe"))
        );
        assert!(find_file_named(&dir, "llama-server.exe", 0).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_terminal_script_runs_the_file_and_waits() {
        let script = terminal_script(
            Path::new("C:/Python/python.exe"),
            Path::new("C:/Temp/aimitra-run/x%y/snippet.py"),
            "AiMitra",
        );
        assert!(script.contains("\"C:/Python/python.exe\" \"C:/Temp/aimitra-run/x%%y/snippet.py\""));
        assert!(script.contains("cd /d \"C:/Temp/aimitra-run/x%%y\""));
        assert!(script.contains("pause"));
        assert!(script.contains("\r\n"));
    }

    #[test]
    fn unsafe_project_paths_are_rejected() {
        assert_eq!(
            safe_relative_path("index.html"),
            Some(PathBuf::from("index.html"))
        );
        assert_eq!(
            safe_relative_path("src\\app/main.py"),
            Some(PathBuf::from("src").join("app").join("main.py"))
        );
        for bad in [
            "../x",
            "a/../../x",
            "/etc/passwd",
            "C:/x.txt",
            "a:b",
            "",
            "  ",
            "x?.py",
            "dir/",
            "..",
        ] {
            let ok = safe_relative_path(bad);
            // "dir/" normalizes to "dir", which is fine; everything else must be refused.
            if bad == "dir/" {
                assert_eq!(ok, Some(PathBuf::from("dir")));
            } else {
                assert!(ok.is_none(), "{bad} should be rejected");
            }
        }
    }

    #[tokio::test]
    async fn a_project_is_saved_with_its_folders() {
        let root = unique_dir("projects");
        let files = vec![
            ProjectFile {
                path: "index.html".into(),
                content: "<h1>Hi</h1>".into(),
            },
            ProjectFile {
                path: "js/app.js".into(),
                content: "console.log(1)".into(),
            },
        ];
        let dir = save_project_internal(&root, "My Calc!", &files)
            .await
            .unwrap();
        assert!(dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("My-Calc-"));
        assert_eq!(
            std::fs::read_to_string(dir.join("js/app.js")).unwrap(),
            "console.log(1)"
        );

        let bad = vec![ProjectFile {
            path: "../evil.txt".into(),
            content: "x".into(),
        }];
        assert!(save_project_internal(&root, "x", &bad).await.is_err());
        assert!(save_project_internal(&root, "x", &[]).await.is_err());
        assert!(!root.join("evil.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn files_are_run_by_extension_with_fixed_commands() {
        assert_eq!(
            plan_run(Path::new("main.py")),
            Some(RunPlan::Commands(vec![vec![
                "python".to_string(),
                "main.py".to_string()
            ]]))
        );
        assert_eq!(
            plan_run(Path::new("index.html")),
            Some(RunPlan::OpenInBrowser)
        );
        match plan_run(Path::new("Main.java")) {
            Some(RunPlan::Commands(c)) => assert_eq!(c[0][0], "java"),
            other => panic!("unexpected {other:?}"),
        }
        match plan_run(Path::new("a.cpp")) {
            Some(RunPlan::Commands(c)) => assert_eq!(c.len(), 2),
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(plan_run(Path::new("notes.txt")), None);
        assert_eq!(plan_run(Path::new("noextension")), None);
    }

    #[test]
    fn the_project_script_stops_after_a_failed_step() {
        let script = project_run_script(
            Path::new("C:/P/x%1"),
            &[
                (
                    PathBuf::from("C:/gcc.exe"),
                    vec!["a.c".into(), "-o".into(), "app.exe".into()],
                ),
                (PathBuf::from(".\\app.exe"), vec![]),
            ],
            "t",
        );
        assert!(script.contains("cd /d \"C:/P/x%%1\""));
        assert!(script.contains(
            "\"C:/gcc.exe\" \"a.c\" \"-o\" \"app.exe\"\r\nif errorlevel 1 goto finished"
        ));
        assert!(script.contains(":finished"));
    }

    #[test]
    fn only_loopback_host_names_are_accepted() {
        for ok in [
            "127.0.0.1",
            "127.0.0.1:11434",
            "localhost",
            "LOCALHOST:3000",
            "[::1]:11434",
        ] {
            assert!(host_is_loopback(ok), "{ok}");
        }
        for bad in [
            "evil.example",
            "evil.example:11434",
            "127.0.0.1.evil.example",
            "192.168.1.5:11434",
            "",
            "localhost.evil.com",
        ] {
            assert!(!host_is_loopback(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn the_local_api_refuses_web_pages() {
        let state = Arc::new(AppState::new(unique_dir("api-guard")).unwrap());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, api_router(state)).await;
        });
        let client = Client::new();
        let url = format!("http://{addr}/health");

        // A normal local client works.
        let ok = client.get(&url).send().await.unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        // A web page (browsers add Origin) is refused and gets no CORS permission.
        let page = client
            .get(&url)
            .header("Origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(page.status(), StatusCode::FORBIDDEN);
        assert!(page.headers().get("access-control-allow-origin").is_none());
        // DNS rebinding: a foreign Host name pointing at 127.0.0.1 is refused.
        let rebound = client
            .get(&url)
            .header("Host", "evil.example")
            .send()
            .await
            .unwrap();
        assert_eq!(rebound.status(), StatusCode::FORBIDDEN);
        // Preflight requests are not answered with permission.
        let preflight = client
            .request(
                reqwest::Method::OPTIONS,
                format!("http://{addr}/v1/completions"),
            )
            .header("Origin", "https://evil.example")
            .send()
            .await
            .unwrap();
        assert!(preflight.status().is_client_error());
        assert!(preflight
            .headers()
            .get("access-control-allow-origin")
            .is_none());
    }

    #[test]
    fn server_checksums_and_ranges_are_parsed() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            "x-linked-etag",
            format!("\"{}\"", "AB".repeat(32)).parse().unwrap(),
        );
        assert_eq!(parse_linked_etag(&headers), Some("ab".repeat(32)));
        headers.insert("x-linked-etag", "\"not-a-hash\"".parse().unwrap());
        assert_eq!(parse_linked_etag(&headers), None);
        assert_eq!(parse_content_range_total("bytes 100-199/1000"), Some(1000));
        assert_eq!(parse_content_range_total("bytes */1000"), Some(1000));
        assert_eq!(parse_content_range_total("garbage"), None);
    }

    #[tokio::test]
    async fn an_interrupted_download_resumes_from_the_partial_file() {
        FLAKY_CALLS.store(0, Ordering::SeqCst);
        let base = serve().await;
        let dir = unique_dir("resume");
        let target = dir.join("m.gguf");
        let (tx, _rx) = broadcast::channel(16);
        let expected = hex::encode(Sha256::digest(fake_gguf_bytes()));

        try_download_from_url(
            &Client::new(),
            &format!("{base}/flaky"),
            &target,
            &expected,
            "m",
            &tx,
        )
        .await
        .expect("the retry should finish the download");

        assert_eq!(std::fs::read(&target).unwrap(), fake_gguf_bytes());
        assert!(!partial_path(&target).exists());
        assert!(
            FLAKY_CALLS.load(Ordering::SeqCst) >= 2,
            "the first attempt must have been interrupted"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_server_published_checksum_is_checked_when_the_registry_has_none() {
        // The test server's /linked route claims an all-zero SHA-256, so the download must fail.
        let base = serve().await;
        let url = format!("{base}/linked");
        assert_eq!(
            reqwest::Client::new()
                .head(&url)
                .send()
                .await
                .map(|r| parse_linked_etag(r.headers()))
                .ok()
                .flatten(),
            Some("0".repeat(64))
        );
        let dir = unique_dir("linked");
        let target = dir.join("m.gguf");
        let (tx, _rx) = broadcast::channel(16);
        // Tests talk to the server directly, so ask for the hint the same way the app does.
        assert_eq!(server_sha256_hint(&url).await, Some("0".repeat(64)));
        let err = try_download_from_url(&Client::new(), &url, &target, "", "m", &tx)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Checksum mismatch"), "{err:#}");
        assert!(!target.exists());
        assert!(!partial_path(&target).exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
