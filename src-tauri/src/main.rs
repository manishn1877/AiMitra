#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
mod agent_gate;
mod chat;
mod consent;
mod engine;
mod exec_policy;
mod hub;
mod hub_data;
mod offline;
mod offline_files;
mod power;
mod proc;
mod project_commands;
mod project_index;
mod projects;
mod runner;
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

use chat::*;
use engine::*;
use power::*;
use project_commands::*;
use projects::*;
use runner::*;

// ============================================================================
// Types & State
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
    /// Off by default: there is no sandbox. Turning it on needs a native confirmation.
    allow_code_execution: bool,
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
            allow_code_execution: false,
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
async fn save_settings(
    app: tauri::AppHandle,
    state: State<'_, Arc<AppState>>,
    mut settings: Settings,
) -> Result<(), String> {
    let was_allowed = state.settings.read().await.allow_code_execution;
    if settings.allow_code_execution && !was_allowed {
        settings.allow_code_execution = consent::confirm(
            &app,
            "Allow running code?",
            "Code from AI replies and project scripts will run with your full access to your files and network. AiMitra has no sandbox. Only allow this if you read code before running it.".to_string(),
        );
    }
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
// Helpers
// ============================================================================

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
    let hub = Arc::new(hub::Hub::open(
        &data_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("aimitra"),
    )?);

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
        .manage(hub.clone())
        .setup(|app| {
            let handle = app.handle();
            let state = handle.state::<Arc<AppState>>();

            // Start the MCP servers the user marked auto-start (in the background; never blocks startup).
            let mcp = handle.state::<Arc<hub::Hub>>().mcp.clone();
            tauri::async_runtime::spawn(async move { mcp.start_all().await });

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
            hub::providers_list,
            hub::provider_presets,
            hub::provider_save,
            hub::provider_delete,
            hub::provider_test,
            hub::provider_models,
            hub::models_all,
            hub::chat_send,
            hub::chat_raw,
            hub::chat_cancel,
            hub::chat_compare,
            hub::conv_compact,
            hub::conv_clear_summary,
            hub::skill_list,
            hub::skill_save,
            hub::skill_delete,
            hub::skill_set_enabled,
            hub::agent_use_skill,
            hub::doc_ingest,
            hub::doc_ingest_folder,
            hub::doc_reindex,
            hub::rag_settings_get,
            hub::rag_settings_set,
            hub::doc_ingest_text,
            hub::doc_list,
            hub::doc_delete,
            hub::doc_search,
            hub::doc_summarize,
            hub::embeddings_sync,
            hub::tool_approval_respond,
            agent_gate::agent_request_approval,
            agent_gate::agent_propose_write,
            agent_gate::agent_apply_write,
            agent_gate::agent_reject_write,
            agent_gate::agent_end_run,
            hub::mcp_get_config,
            hub::mcp_set_config,
            hub::mcp_status,
            hub::mcp_start,
            hub::mcp_stop,
            hub::mcp_restart,
            hub::mcp_tools,
            hub::mcp_set_policy,
            hub::mcp_set_tool_enabled,
            hub::mcp_log,
            hub::mcp_call,
            agent_gate::agent_web_fetch,
            hub::agent_data_profile,
            hub::agent_memory_propose,
            hub_data::conv_list,
            hub_data::conv_create,
            hub_data::conv_get,
            hub_data::conv_path,
            hub_data::conv_rename,
            hub_data::conv_delete,
            hub_data::conv_delete_all,
            hub_data::conv_set_flags,
            hub_data::conv_move,
            hub_data::conv_set_project,
            hub_data::conv_set_persona,
            hub_data::conv_search,
            hub_data::conv_fork,
            hub_data::conv_switch_branch,
            hub_data::message_update,
            hub_data::message_delete,
            hub_data::message_get,
            hub_data::message_append_note,
            hub_data::conv_export,
            hub_data::conv_import_json,
            hub_data::conv_import_legacy,
            hub_data::folder_list,
            hub_data::folder_create,
            hub_data::folder_rename,
            hub_data::folder_delete,
            hub_data::persona_list,
            hub_data::persona_save,
            hub_data::persona_delete,
            hub_data::setting_get,
            hub_data::setting_set,
            hub_data::memory_list,
            hub_data::memory_create,
            hub_data::memory_update,
            hub_data::memory_delete,
            hub_data::memory_delete_all,
            hub_data::memory_approve,
            hub_data::memory_reject,
            hub_data::memory_set_enabled,
            hub_data::memory_set_pinned,
            hub_data::memory_export,
            hub_data::memory_import,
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
            chat::chat_stream,
            chat::stop_chat,
            chat::get_active_model,
            engine::check_engine,
            engine::install_engine,
            offline::import_model_file,
            offline::install_engine_from_file,
            chat::read_text_file,
            // Thermal management commands
            power::set_power_profile,
            power::get_thermal_state,
            power::set_thermal_throttle,
            power::set_auto_unload,
            power::set_unload_on_minimize,
            power::set_max_cpu_percent,
            runner::run_code,
            project_commands::open_in_editor,
            runner::run_in_terminal,
            projects::save_project,
            projects::open_project_in_vscode,
            projects::run_project,
            project_commands::index_project,
            project_commands::refresh_project,
            project_commands::project_context,
            project_commands::clear_project,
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
                if let Some(hub) = app.try_state::<Arc<hub::Hub>>() {
                    // MCP servers are child processes; stop them with the app.
                    tauri::async_runtime::block_on(hub.mcp.stop_all());
                }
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

    #[tokio::test]
    async fn long_output_is_truncated_while_it_is_read() {
        let code = format!("print('a' * {})", MAX_RUN_OUTPUT_BYTES + 10);
        let result = run_code_internal("python", &code, Duration::from_secs(20))
            .await
            .unwrap();
        assert!(result.stdout.contains("output truncated"));
        assert!(result.stdout.len() < MAX_RUN_OUTPUT_BYTES + 100);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_timeout_also_stops_programs_the_code_started() {
        let marker = std::env::temp_dir().join(format!("aimitra-tree-{}", uuid::Uuid::new_v4()));
        let code = format!(
            "import subprocess, sys, time\nsubprocess.Popen([sys.executable, '-c', 'import time; time.sleep(3); open({:?}, \"w\")'])\ntime.sleep(30)",
            marker.display().to_string()
        );
        let result = run_code_internal("python", &code, Duration::from_secs(1))
            .await
            .unwrap();
        assert!(result.timed_out);
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!marker.exists(), "the child process outlived the timeout");
    }

    #[test]
    fn settings_saved_by_an_older_version_still_load() {
        let old: Settings = serde_json::from_str(r#"{"model":"m","port":1234}"#).unwrap();
        assert_eq!((old.model.as_str(), old.port), ("m", 1234));
        assert!(!old.allow_code_execution);
    }

    #[test]
    fn a_download_must_match_the_published_digest() {
        let good = format!("sha256:{}", "ab".repeat(32));
        assert!(digest_matches(Some(&good), &"AB".repeat(32)));
        assert!(!digest_matches(Some(&good), &"cd".repeat(32)));
        assert!(!digest_matches(Some("md5:123"), "123"));
        assert!(!digest_matches(None, &"ab".repeat(32)));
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
