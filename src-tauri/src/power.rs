//! Split out of main.rs (see docs/ARCHITECTURE.md).

use super::*;

// ============================================================================
// Thermal & Power Management
// ============================================================================

pub async fn thermal_monitor_loop(state: Arc<AppState>, handle: tauri::AppHandle) {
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

pub async fn idle_monitor_loop(state: Arc<AppState>, app: tauri::AppHandle) {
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

pub fn get_cpu_temperature() -> Option<f32> {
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

pub fn determine_thermal_state(cpu_temp: f32, cpu_usage: f32) -> String {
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

pub async fn apply_thermal_throttle(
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

pub async fn apply_power_profile_settings(state: &Arc<AppState>, profile: &str) {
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
pub async fn set_power_profile(
    state: State<'_, Arc<AppState>>,
    profile: String,
) -> Result<(), String> {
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
pub async fn get_thermal_state(
    state: State<'_, Arc<AppState>>,
) -> Result<serde_json::Value, String> {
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
pub async fn set_thermal_throttle(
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
pub async fn set_auto_unload(state: State<'_, Arc<AppState>>, minutes: u32) -> Result<(), String> {
    let mut settings = state.settings.write().await;
    settings.auto_unload_idle_minutes = minutes;
    drop(settings);

    let settings = state.settings.read().await.clone();
    save_settings_to_disk(state.inner(), &settings).await?;

    Ok(())
}

#[tauri::command]
pub async fn set_unload_on_minimize(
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
pub async fn set_max_cpu_percent(
    state: State<'_, Arc<AppState>>,
    percent: u32,
) -> Result<(), String> {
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

pub async fn apply_cpu_limit(pid: u32, max_percent: u32) {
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
