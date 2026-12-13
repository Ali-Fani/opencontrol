#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod file_history;

/// Compression never touches data newer than this, however the setting is configured: the
/// inspector reads the latest raw samples, and the rollups still work on recent rows.
const MIN_ARCHIVE_AFTER_MINUTES: i64 = 30;
/// Chunks moved per minute; the first run on a big database catches up over several passes.
const ARCHIVE_CHUNKS_PER_PASS: usize = 120;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use chrono::Utc;
use clap::Parser;
use opencontrol_collectors::{CollectedProcess, IconCache, PrivacyWatcher, SystemCollector};
use opencontrol_common::{
    AlertConfig, AlertMode, AppConfig, AppDiskMetricSample, AppMetricSample, AppNetMetricSample,
    AppRule, BinaryInfo, BinaryUpsertOutcome, CpuPriority, EventType, LiveSnapshot, PerDeviceConfig,
    RunningProcess, SecurityEvent, Severity, TelemetryConfig, WsMessage,
};
use opencontrol_storage::Storage;
use tokio::sync::{Notify, RwLock, broadcast};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "opencontrol-service", version, about = "OpenControl Windows monitoring service")]
struct Cli {
    /// Run in developer mode (foreground console, %LOCALAPPDATA%\OpenControl data dir)
    #[arg(long)]
    dev: bool,

    /// HTTP/WebSocket bind port (default 47621)
    #[arg(long, default_value_t = 47621)]
    port: u16,

    /// Override data directory for SQLite databases
    #[arg(long)]
    data_dir: Option<PathBuf>,

    /// Run collector for N seconds, print DB row counts, and exit
    #[arg(long)]
    smoke_test: Option<u64>,

    /// Terminate any existing opencontrol-service.exe instance before binding
    #[arg(long)]
    replace: bool,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = Cli::parse();
    let mut config = AppConfig::new(cli.dev || cli.smoke_test.is_some());
    config.bind_addr = format!("127.0.0.1:{}", cli.port);
    if let Some(ref dir) = cli.data_dir {
        config.data_dir = dir.clone();
    }

    let telemetry_path = config.data_dir.join("telemetry.json");
    let initial_telemetry: TelemetryConfig = std::fs::read_to_string(&telemetry_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let telemetry_enabled = Arc::new(AtomicBool::new(initial_telemetry.enabled));
    let sentry_guard = init_anonymous_sentry(telemetry_enabled.clone());
    let sentry_configured = sentry_guard.is_enabled();

    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async_main(cli, config, telemetry_enabled, sentry_configured))
}

struct CachedBinary {
    id: i64,
    name: String,
    sha256: Option<String>,
    file_size: Option<u64>,
    company: Option<String>,
    description: Option<String>,
    file_version: Option<String>,
    signer_cn: Option<String>,
    is_signed: bool,
}

impl CachedBinary {
    fn from_binary_info(b: &BinaryInfo) -> Self {
        Self {
            id: b.id,
            name: b.name.clone(),
            sha256: b.sha256.clone(),
            file_size: b.file_size,
            company: b.company.clone(),
            description: b.description.clone(),
            file_version: b.file_version.clone(),
            signer_cn: b.signer_cn.clone(),
            is_signed: b.is_signed,
        }
    }

    fn from_proc(id: i64, proc: &CollectedProcess) -> Self {
        Self {
            id,
            name: proc.name.clone(),
            sha256: proc.metadata.sha256.clone(),
            file_size: proc.metadata.file_size,
            company: proc.metadata.company.clone(),
            description: proc.metadata.description.clone(),
            file_version: proc.metadata.file_version.clone(),
            signer_cn: proc.metadata.signer_cn.clone(),
            is_signed: proc.metadata.is_signed,
        }
    }

    fn needs_upsert(&self, proc: &CollectedProcess) -> bool {
        fn opt_differs<T: PartialEq>(incoming: &Option<T>, cached: &Option<T>) -> bool {
            matches!(incoming, Some(v) if cached.as_ref() != Some(v))
        }
        self.name != proc.name
            || self.is_signed != proc.metadata.is_signed
            || opt_differs(&proc.metadata.sha256, &self.sha256)
            || opt_differs(&proc.metadata.file_size, &self.file_size)
            || opt_differs(&proc.metadata.company, &self.company)
            || opt_differs(&proc.metadata.description, &self.description)
            || opt_differs(&proc.metadata.file_version, &self.file_version)
            || opt_differs(&proc.metadata.signer_cn, &self.signer_cn)
    }
}

#[derive(Default)]
struct BinaryCache {
    entries: HashMap<String, CachedBinary>,
    dirty_last_seen: HashMap<i64, (Option<String>, i64)>,
}

impl BinaryCache {
    fn from_binaries(binaries: &[BinaryInfo]) -> Self {
        let mut entries = HashMap::with_capacity(binaries.len());
        for b in binaries {
            entries.insert(b.path.clone(), CachedBinary::from_binary_info(b));
        }
        Self {
            entries,
            dirty_last_seen: HashMap::new(),
        }
    }

    fn record_touch(&mut self, id: i64, signer_cn: Option<String>, ts_ms: i64) {
        self.dirty_last_seen
            .entry(id)
            .and_modify(|(cn, prev_ts)| {
                if ts_ms > *prev_ts {
                    *prev_ts = ts_ms;
                }
                if cn.is_none() && signer_cn.is_some() {
                    *cn = signer_cn.clone();
                }
            })
            .or_insert((signer_cn, ts_ms));
    }

    fn drain_touches(&mut self) -> Vec<(i64, Option<String>, i64)> {
        self.dirty_last_seen
            .drain()
            .map(|(id, (signer_cn, ts_ms))| (id, signer_cn, ts_ms))
            .collect()
    }
}

async fn async_main(
    cli: Cli,
    config: AppConfig,
    telemetry_enabled: Arc<AtomicBool>,
    sentry_configured: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(secs) = cli.smoke_test {
        let storage = Storage::open(&config)?;
        let collector_inner = SystemCollector::new();
        let existing_bins = storage.list_binaries(None, false, 5000).unwrap_or_default();
        if !existing_bins.is_empty() {
            collector_inner.seed_signatures(&existing_bins);
        }
        let binary_cache = Arc::new(Mutex::new(BinaryCache::from_binaries(&existing_bins)));
        let active_rules = Arc::new(RwLock::new(storage.list_rules(true).unwrap_or_default()));
        let collector = Arc::new(Mutex::new(collector_inner));
        let (ws_tx, _) = broadcast::channel::<WsMessage>(256);
        let per_device_path = config.data_dir.join("per_device_metrics.json");
        let initial_per_device: PerDeviceConfig = std::fs::read_to_string(&per_device_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(PerDeviceConfig {
                enabled: config.per_device_metrics,
                ..Default::default()
            });
        let etw_active = Arc::new(AtomicBool::new(false));

        tracing::info!(secs, data_dir = %config.data_dir.display(), "running OpenControl smoke test");
        for i in 0..secs.max(1) {
            let snap = collect_once(
                collector.clone(),
                storage.clone(),
                binary_cache.clone(),
                active_rules.clone(),
                ws_tx.clone(),
                initial_per_device.clone(),
                etw_active.clone(),
            )
            .await?;
            tracing::info!(
                tick = i + 1,
                cpu_pct = snap.system.cpu_pct,
                mem_used_mb = snap.system.mem_used_bytes / (1024 * 1024),
                processes = snap.system.process_count,
                "smoke tick recorded"
            );
            if i + 1 < secs {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
        let (sys_rows, app_rows, bin_count, ev_count) = storage.get_stats()?;
        println!(
            "SMOKE_TEST_OK sys_1s_rows={sys_rows} app_1s_rows={app_rows} binary_count={bin_count} event_count={ev_count}"
        );
        return Ok(());
    }

    let Some(listener) = bind_service_listener(&config.bind_addr, cli.replace).await? else {
        return Ok(());
    };

    let auth_token = Arc::new(generate_auth_token()?);
    if let Err(e) = write_auth_token_atomically(&config.data_dir, auth_token.as_str()) {
        tracing::warn!(
            error = %e,
            data_dir = %config.data_dir.display(),
            "failed to write local auth token"
        );
    }

    let storage = Storage::open(&config)?;
    let collector_inner = SystemCollector::new();
    let existing_bins = storage.list_binaries(None, false, 5000).unwrap_or_default();
    if !existing_bins.is_empty() {
        collector_inner.seed_signatures(&existing_bins);
    }
    let binary_cache = Arc::new(Mutex::new(BinaryCache::from_binaries(&existing_bins)));
    let active_rules = Arc::new(RwLock::new(storage.list_rules(true).unwrap_or_default()));
    let collector = Arc::new(Mutex::new(collector_inner));
    let latest_snapshot: Arc<RwLock<Option<LiveSnapshot>>> = Arc::new(RwLock::new(None));
    let (ws_tx, _) = broadcast::channel::<WsMessage>(256);

    let alerts_path = config.data_dir.join("alerts.json");
    let initial_alert_config: AlertConfig = std::fs::read_to_string(&alerts_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let alert_config = Arc::new(RwLock::new(initial_alert_config));

    let per_device_path = config.data_dir.join("per_device_metrics.json");
    let initial_per_device: PerDeviceConfig = std::fs::read_to_string(&per_device_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(PerDeviceConfig {
            enabled: config.per_device_metrics,
            ..Default::default()
        });
    let per_device_config = Arc::new(RwLock::new(initial_per_device));
    let etw_active = Arc::new(AtomicBool::new(false));
    let shutdown_notify = Arc::new(Notify::new());

    // Spawn 1-second collector loop
    {
        let collector = collector.clone();
        let storage = storage.clone();
        let binary_cache = binary_cache.clone();
        let active_rules = active_rules.clone();
        let latest_snapshot = latest_snapshot.clone();
        let ws_tx = ws_tx.clone();
        let per_device_config = per_device_config.clone();
        let etw_active = etw_active.clone();
        let interval = Duration::from_millis(config.sample_interval_ms.max(250));
        tokio::spawn(async move {
            loop {
                let tick_start = Instant::now();
                let per_device_snap = per_device_config.read().await.clone();
                match collect_once(
                    collector.clone(),
                    storage.clone(),
                    binary_cache.clone(),
                    active_rules.clone(),
                    ws_tx.clone(),
                    per_device_snap,
                    etw_active.clone(),
                )
                .await
                {
                    Ok(snap) => {
                        *latest_snapshot.write().await = Some(snap.clone());
                        let _ = ws_tx.send(WsMessage::Snapshot(snap));
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "collector tick failed");
                        sentry::capture_message(
                            &format!("collector tick failed: {e}"),
                            sentry::Level::Error,
                        );
                    }
                }
                let elapsed = tick_start.elapsed();
                if elapsed < interval {
                    tokio::time::sleep(interval - elapsed).await;
                }
            }
        });
    }

    // Spawn 60-second rollup & retention loop
    {
        let storage = storage.clone();
        let binary_cache = binary_cache.clone();
        let retention = config.retention.clone();
        let archive_after_minutes = config.archive_after_minutes;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(60)).await;
                let st = storage.clone();
                let cache = binary_cache.clone();
                let ret = retention.clone();
                let now_ms = Utc::now().timestamp_millis();
                if let Err(e) = tokio::task::spawn_blocking(move || {
                    let touches = cache
                        .lock()
                        .map(|mut guard| guard.drain_touches())
                        .unwrap_or_default();
                    if !touches.is_empty() {
                        st.touch_binaries_batch(&touches)?;
                    }
                    st.checkpoint_metadata_wal()?;
                    st.run_rollup_and_prune(now_ms, &ret)?;

                    // Move older per-app history into compressed chunks. Bounded per pass so a
                    // large backlog is worked off over several minutes without stalling sampling.
                    if archive_after_minutes > 0 {
                        let after_ms = archive_after_minutes.max(MIN_ARCHIVE_AFTER_MINUTES) * 60_000;
                        match st.archive_old_app_metrics(now_ms, after_ms, ARCHIVE_CHUNKS_PER_PASS) {
                            Ok(r) if r.chunks_written > 0 => tracing::info!(
                                chunks = r.chunks_written,
                                rows = r.rows_archived,
                                compressed_kb = r.compressed_bytes / 1024,
                                more_pending = r.more_pending,
                                "compressed older app history"
                            ),
                            Ok(_) => {}
                            Err(e) => tracing::warn!(error = %e, "app history compression failed"),
                        }
                    }
                    Ok::<(), opencontrol_storage::StorageError>(())
                })
                .await
                {
                    tracing::error!(error = %e, "rollup task join failed");
                    sentry::capture_message(
                        &format!("rollup task join failed: {e}"),
                        sentry::Level::Error,
                    );
                }
            }
        });
    }

    // Spawn 3-second privacy & integrity watcher loop (Cam/Mic/Loc, Hosts, Startup, Extensions)
    {
        let watcher = Arc::new(Mutex::new(PrivacyWatcher::new()));
        let storage = storage.clone();
        let ws_tx = ws_tx.clone();
        let alert_cfg = alert_config.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let cfg_snapshot = alert_cfg.read().await.clone();
                let w = watcher.clone();
                let st = storage.clone();
                let tx = ws_tx.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let ts_ms = Utc::now().timestamp_millis();
                    let events = match w.lock() {
                        Ok(mut guard) => guard.poll(ts_ms),
                        Err(_) => return,
                    };
                    for mut ev in events {
                        let mode = cfg_snapshot
                            .modes
                            .get(ev.event_type.as_str())
                            .copied()
                            .unwrap_or(AlertMode::LogOnly);
                        if mode == AlertMode::Disabled {
                            continue;
                        }
                        if let Ok(id) = st.insert_event(&ev) {
                            ev.id = id;
                            let _ = tx.send(WsMessage::Event(ev));
                        }
                    }
                })
                .await;
            }
        });
    }

    let file_trace = Arc::new(opencontrol_collectors::FileTraceManager::new());
    let file_history_config = Arc::new(RwLock::new(file_history::load_config(&config.data_dir)));
    let file_history_recorder = Arc::new(opencontrol_collectors::FileHistoryRecorder::new());
    let file_history_gate = file_history::new_gate();
    let state = api::AppState {
        storage,
        config: config.clone(),
        started_at: Instant::now(),
        latest_snapshot,
        ws_tx,
        icon_cache: IconCache::new(),
        alert_config,
        telemetry_enabled,
        sentry_configured,
        per_device_config,
        etw_active,
        active_rules,
        shutdown_notify: shutdown_notify.clone(),
        auth_token,
        file_trace: file_trace.clone(),
        file_history_config: file_history_config.clone(),
        file_history: file_history_recorder.clone(),
        file_history_gate: file_history_gate.clone(),
    };

    // Opt-in background recorder: persists file access history while enabled.
    tokio::spawn(file_history::run(
        file_history_config,
        file_history_recorder,
        state.storage.clone(),
        state.latest_snapshot.clone(),
        file_history_gate,
    ));

    // Stop a live file trace that nobody has polled recently (e.g. the UI was closed).
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        loop {
            tick.tick().await;
            if file_trace.reap_idle(opencontrol_collectors::FILE_TRACE_IDLE_TIMEOUT) {
                tracing::info!("stopped idle file trace");
            }
        }
    });

    let app = api::router(state);
    tracing::info!(addr = %config.bind_addr, "opencontrol-service listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_notify.notified().await;
        })
        .await?;

    Ok(())
}

async fn collect_once(
    collector: Arc<Mutex<SystemCollector>>,
    storage: Storage,
    binary_cache: Arc<Mutex<BinaryCache>>,
    active_rules_lock: Arc<RwLock<Vec<AppRule>>>,
    ws_tx: broadcast::Sender<WsMessage>,
    per_device_cfg: PerDeviceConfig,
    etw_active: Arc<AtomicBool>,
) -> Result<LiveSnapshot, String> {
    let active_rules = active_rules_lock.read().await.clone();
    tokio::task::spawn_blocking(move || -> Result<LiveSnapshot, String> {
        let ts_ms = Utc::now().timestamp_millis();
        let tick = {
            let mut guard = collector
                .lock()
                .map_err(|e| format!("collector lock poisoned: {e}"))?;
            guard.sample_with_options(ts_ms, per_device_cfg.enabled, per_device_cfg.etw_enabled)
        };
        etw_active.store(tick.etw_active, Ordering::Relaxed);

        let disks_to_store: Vec<_> = if per_device_cfg.enabled {
            tick.disks
                .iter()
                .filter(|d| !per_device_cfg.excluded_disks.contains(&d.disk_id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let ifs_to_store: Vec<_> = if per_device_cfg.enabled {
            tick.interfaces
                .iter()
                .filter(|i| !per_device_cfg.excluded_interfaces.contains(&i.if_id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        // Upsert binaries (using in-memory cache for unchanged binaries) & aggregate per-binary metrics
        let mut path_to_binary_id: HashMap<String, i64> = HashMap::new();
        let mut pid_to_binary_id: HashMap<u32, i64> = HashMap::with_capacity(tick.processes.len());
        let mut app_agg: HashMap<i64, AppMetricSample> = HashMap::new();
        let mut running_processes = Vec::with_capacity(tick.processes.len());
        let mut pending_events = Vec::new();

        for proc in &tick.processes {
            let binary_id = if let Some(&id) = path_to_binary_id.get(&proc.path) {
                id
            } else {
                let cached_hit = binary_cache.lock().ok().and_then(|mut cache| {
                    let hit = cache
                        .entries
                        .get(&proc.path)
                        .filter(|c| !c.needs_upsert(proc))
                        .map(|c| (c.id, c.signer_cn.clone()));
                    if let Some((id, ref signer_cn)) = hit {
                        cache.record_touch(id, signer_cn.clone(), ts_ms);
                    }
                    hit.map(|(id, _)| id)
                });

                let id = if let Some(id) = cached_hit {
                    id
                } else {
                    let (id, outcome) = storage
                        .upsert_binary(
                            &proc.path,
                            &proc.name,
                            proc.metadata.sha256.as_deref(),
                            proc.metadata.file_size,
                            proc.metadata.company.as_deref(),
                            proc.metadata.description.as_deref(),
                            proc.metadata.file_version.as_deref(),
                            proc.metadata.signer_cn.as_deref(),
                            proc.metadata.is_signed,
                            ts_ms,
                        )
                        .map_err(|e| e.to_string())?;

                    if let Ok(mut cache) = binary_cache.lock() {
                        cache
                            .entries
                            .insert(proc.path.clone(), CachedBinary::from_proc(id, proc));
                    }

                    match outcome {
                        BinaryUpsertOutcome::FirstSeen => {
                            pending_events.push(SecurityEvent {
                                id: 0,
                                ts_ms,
                                event_type: EventType::BinaryFirstSeen,
                                binary_id: Some(id),
                                pid: Some(proc.pid),
                                parent_pid: proc.parent_pid,
                                severity: if proc.metadata.is_signed {
                                    Severity::Info
                                } else {
                                    Severity::Notice
                                },
                                summary: format!("New binary observed: {}", proc.name),
                                details_json: serde_json::json!({
                                    "path": proc.path,
                                    "is_signed": proc.metadata.is_signed,
                                    "signer_cn": proc.metadata.signer_cn,
                                })
                                .to_string(),
                            });
                        }
                        BinaryUpsertOutcome::HashChanged => {
                            pending_events.push(SecurityEvent {
                                id: 0,
                                ts_ms,
                                event_type: EventType::HashChanged,
                                binary_id: Some(id),
                                pid: Some(proc.pid),
                                parent_pid: proc.parent_pid,
                                severity: Severity::Warning,
                                summary: format!("Binary updated / hash changed: {}", proc.name),
                                details_json: serde_json::json!({
                                    "path": proc.path,
                                    "sha256": proc.metadata.sha256,
                                })
                                .to_string(),
                            });
                        }
                        BinaryUpsertOutcome::Existing => {}
                    }

                    id
                };

                path_to_binary_id.insert(proc.path.clone(), id);
                id
            };

            pid_to_binary_id.insert(proc.pid, binary_id);

            let entry = app_agg.entry(binary_id).or_insert_with(|| AppMetricSample {
                ts_ms,
                binary_id,
                cpu_pct: 0.0,
                mem_bytes: 0,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: None,
                gpu_vram_bytes: None,
                instance_count: 0,
            });
            entry.cpu_pct += proc.cpu_pct;
            entry.mem_bytes = entry.mem_bytes.saturating_add(proc.mem_bytes);
            entry.disk_read_bps = entry.disk_read_bps.saturating_add(proc.disk_read_bps);
            entry.disk_write_bps = entry.disk_write_bps.saturating_add(proc.disk_write_bps);
            entry.net_rx_bps = entry.net_rx_bps.saturating_add(proc.net_rx_bps);
            entry.net_tx_bps = entry.net_tx_bps.saturating_add(proc.net_tx_bps);
            if let Some(g) = proc.gpu_pct {
                entry.gpu_pct = Some(entry.gpu_pct.unwrap_or(0.0) + g);
            }
            if let Some(vram) = proc.gpu_vram_bytes {
                entry.gpu_vram_bytes = Some(entry.gpu_vram_bytes.unwrap_or(0).saturating_add(vram));
            }
            entry.instance_count += 1;

            running_processes.push(RunningProcess {
                pid: proc.pid,
                parent_pid: proc.parent_pid,
                binary_id,
                name: proc.name.clone(),
                path: proc.path.clone(),
                user: proc.user.clone(),
                start_time_ms: proc.start_time_ms,
                cpu_pct: proc.cpu_pct,
                mem_bytes: proc.mem_bytes,
                disk_read_bps: proc.disk_read_bps,
                disk_write_bps: proc.disk_write_bps,
                net_rx_bps: proc.net_rx_bps,
                net_tx_bps: proc.net_tx_bps,
                gpu_pct: proc.gpu_pct,
                gpu_vram_bytes: proc.gpu_vram_bytes,
                gpu_shared_bytes: proc.gpu_shared_bytes,
                is_app: proc.is_app,
                display_name: proc.metadata.description.clone(),
                sig_pending: !proc.path.is_empty() && !proc.metadata.inspected,
                is_signed: proc.metadata.is_signed,
                signer_cn: proc.metadata.signer_cn.clone(),
            });
        }

        let app_samples: Vec<AppMetricSample> = app_agg.into_values().collect();
        let (disk_app_samples, net_app_samples) = if tick.etw_active && per_device_cfg.enabled {
            let mut disk_agg: HashMap<(String, i64), (u64, u64)> = HashMap::new();
            for (pid, disk_id, r, w) in &tick.app_disks {
                if per_device_cfg.excluded_disks.contains(disk_id) {
                    continue;
                }
                let Some(&bin_id) = pid_to_binary_id.get(pid) else {
                    continue;
                };
                let entry = disk_agg.entry((disk_id.clone(), bin_id)).or_insert((0, 0));
                entry.0 = entry.0.saturating_add(*r);
                entry.1 = entry.1.saturating_add(*w);
            }
            let disk_app_samples: Vec<AppDiskMetricSample> = disk_agg
                .into_iter()
                .filter(|(_, (r, w))| *r > 0 || *w > 0)
                .map(|((disk_id, binary_id), (read_bps, write_bps))| AppDiskMetricSample {
                    ts_ms,
                    disk_id,
                    binary_id,
                    read_bps,
                    write_bps,
                })
                .collect();

            let mut net_agg: HashMap<(String, i64), (u64, u64)> = HashMap::new();
            for (pid, if_id, rx, tx) in &tick.app_nets {
                if per_device_cfg.excluded_interfaces.contains(if_id) {
                    continue;
                }
                let Some(&bin_id) = pid_to_binary_id.get(pid) else {
                    continue;
                };
                let entry = net_agg.entry((if_id.clone(), bin_id)).or_insert((0, 0));
                entry.0 = entry.0.saturating_add(*rx);
                entry.1 = entry.1.saturating_add(*tx);
            }
            let net_app_samples: Vec<AppNetMetricSample> = net_agg
                .into_iter()
                .filter(|(_, (rx, tx))| *rx > 0 || *tx > 0)
                .map(|((if_id, binary_id), (rx_bps, tx_bps))| AppNetMetricSample {
                    ts_ms,
                    if_id,
                    binary_id,
                    rx_bps,
                    tx_bps,
                })
                .collect();

            (disk_app_samples, net_app_samples)
        } else {
            (Vec::new(), Vec::new())
        };

        storage
            .insert_tick_metrics(
                &tick.system,
                &app_samples,
                &disks_to_store,
                &ifs_to_store,
                &disk_app_samples,
                &net_app_samples,
            )
            .map_err(|e| e.to_string())?;
        if !tick.gpus.is_empty() {
            storage
                .insert_gpu_samples(&tick.gpus)
                .map_err(|e| e.to_string())?;
        }

        for started in &tick.started_pids {
            let binary_id = path_to_binary_id.get(&started.path).copied();
            let is_unsigned = started.metadata.inspected && !started.metadata.is_signed;
            pending_events.push(SecurityEvent {
                id: 0,
                ts_ms,
                event_type: if is_unsigned {
                    EventType::UnsignedLaunch
                } else {
                    EventType::ProcessStart
                },
                binary_id,
                pid: Some(started.pid),
                parent_pid: started.parent_pid,
                severity: if is_unsigned {
                    Severity::Warning
                } else {
                    Severity::Info
                },
                summary: if is_unsigned {
                    format!("Unsigned process started: {} (PID {})", started.name, started.pid)
                } else {
                    format!("Process started: {} (PID {})", started.name, started.pid)
                },
                details_json: serde_json::json!({
                    "path": started.path,
                    "is_signed": started.metadata.is_signed,
                    "signer_cn": started.metadata.signer_cn,
                })
                .to_string(),
            });
        }

        for (pid, name) in &tick.exited_pids {
            pending_events.push(SecurityEvent {
                id: 0,
                ts_ms,
                event_type: EventType::ProcessExit,
                binary_id: None,
                pid: Some(*pid),
                parent_pid: None,
                severity: Severity::Info,
                summary: format!("Process exited: {name} (PID {pid})"),
                details_json: "{}".to_string(),
            });
        }

        for mut ev in pending_events {
            if let Ok(id) = storage.insert_event(&ev) {
                ev.id = id;
                let _ = ws_tx.send(WsMessage::Event(ev));
            }
        }

        // Enforce active disable & CPU priority rules on running processes
        if !active_rules.is_empty() {
            let mut disabled_paths: std::collections::HashSet<String> =
                std::collections::HashSet::new();
            let mut priority_paths: HashMap<String, CpuPriority> = HashMap::new();

            for r in active_rules {
                if let Some(path) = r.binary_path {
                    let key = path.to_lowercase();
                    if r.action == "disable" {
                        disabled_paths.insert(key);
                    } else if let Some(lvl) = r.action.strip_prefix("priority:")
                        && let Some(prio) = CpuPriority::from_str(lvl)
                    {
                        priority_paths.insert(key, prio);
                    }
                }
            }

            if !disabled_paths.is_empty() {
                let to_kill: Vec<u32> = running_processes
                    .iter()
                    .filter(|p| disabled_paths.contains(&p.path.to_lowercase()))
                    .map(|p| p.pid)
                    .collect();
                if !to_kill.is_empty() {
                    let _ = opencontrol_controls::kill_pids(&to_kill);
                }
            }

            if !priority_paths.is_empty() && !tick.started_pids.is_empty() {
                for started in &tick.started_pids {
                    if let Some(&prio) = priority_paths.get(&started.path.to_lowercase()) {
                        let _ = opencontrol_controls::set_pids_priority(&[started.pid], prio);
                    }
                }
            }
        }

        Ok(LiveSnapshot {
            system: tick.system,
            processes: running_processes,
            disks: tick.disks,
            interfaces: tick.interfaces,
            gpus: tick.gpus,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn init_anonymous_sentry(telemetry_enabled: Arc<AtomicBool>) -> sentry::ClientInitGuard {
    let dsn_raw = option_env!("OPENCONTROL_SENTRY_DSN")
        .map(str::to_string)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("OPENCONTROL_SENTRY_DSN")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            std::env::var("SENTRY_DSN")
                .ok()
                .filter(|s| !s.trim().is_empty())
        });

    let dsn = dsn_raw.and_then(|s| s.parse().ok());

    sentry::init(sentry::ClientOptions {
        dsn,
        release: sentry::release_name!(),
        send_default_pii: false,
        auto_session_tracking: false,
        traces_sample_rate: 0.0,
        max_breadcrumbs: 0,
        before_send: Some(Arc::new(move |mut event: sentry::protocol::Event<'static>| {
            if !telemetry_enabled.load(Ordering::Relaxed) {
                return None;
            }
            event.server_name = None;
            event.user = None;
            event.request = None;
            event.breadcrumbs.values.clear();
            event
                .tags
                .insert("component".to_string(), "service".to_string());
            if let Some(msg) = event.message.take() {
                event.message = Some(scrub_windows_paths(&msg));
            }
            for ex in &mut event.exception.values {
                if let Some(val) = ex.value.take() {
                    ex.value = Some(scrub_windows_paths(&val));
                }
            }
            Some(event)
        })),
        ..Default::default()
    })
}

fn scrub_windows_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let lower = input.to_ascii_lowercase();
    let lower_bytes = lower.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < bytes.len() {
        if i + 9 <= bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && &lower_bytes[i + 1..i + 9] == b":\\users\\"
        {
            out.push_str(r"C:\Users\<redacted>");
            i += 9;
            while i < bytes.len()
                && !matches!(
                    bytes[i],
                    b'\\' | b'/' | b'"' | b'\'' | b' ' | b'\t' | b'\r' | b'\n'
                )
            {
                i += 1;
            }
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn generate_auth_token() -> Result<String, std::io::Error> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf)
        .map_err(|e| std::io::Error::other(format!("getrandom failed: {e}")))?;
    Ok(hex::encode(buf))
}

fn write_auth_token_atomically(data_dir: &std::path::Path, token: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(data_dir)?;
    let token_path = data_dir.join("auth.token");
    let tmp_path = data_dir.join(format!("auth.token.{}.tmp", std::process::id()));
    std::fs::write(&tmp_path, token)?;
    if let Err(rename_err) = std::fs::rename(&tmp_path, &token_path) {
        let write_res = std::fs::write(&token_path, token);
        let _ = std::fs::remove_file(&tmp_path);
        write_res.map_err(|_| rename_err)?;
    }
    Ok(token_path)
}

async fn bind_service_listener(
    bind_addr: &str,
    replace: bool,
) -> Result<Option<tokio::net::TcpListener>, std::io::Error> {
    if replace {
        let term = opencontrol_controls::terminate_other_instances_of("opencontrol-service.exe");
        tracing::info!(
            ok = term.ok,
            message = %term.message,
            terminated = ?term.affected_pids,
            "requested replacement of existing opencontrol-service instances"
        );
        for attempt in 0..30 {
            match tokio::net::TcpListener::bind(bind_addr).await {
                Ok(listener) => return Ok(Some(listener)),
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && attempt < 29 => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!("loop returns on final attempt");
    }

    match tokio::net::TcpListener::bind(bind_addr).await {
        Ok(listener) => Ok(Some(listener)),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            tracing::info!(
                addr = %bind_addr,
                "another opencontrol-service instance is already listening; exiting without modifying auth.token"
            );
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BinaryCache, bind_service_listener, scrub_windows_paths, write_auth_token_atomically,
    };

    #[test]
    fn scrub_windows_paths_redacts_usernames() {
        let raw = r"Failed to open C:\Users\Alice\AppData\Local\OpenControl\metrics.db and d:\users\Bob.Smith\file.txt";
        let scrubbed = scrub_windows_paths(raw);
        assert!(!scrubbed.contains("Alice"));
        assert!(!scrubbed.contains("Bob.Smith"));
        assert!(scrubbed.contains(r"C:\Users\<redacted>\AppData\Local\OpenControl\metrics.db"));
        assert!(scrubbed.contains(r"C:\Users\<redacted>\file.txt"));
    }

    #[test]
    fn write_auth_token_atomically_writes_and_cleans_tmp() {
        let dir = std::env::temp_dir().join(format!(
            "opencontrol_token_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let written_path = write_auth_token_atomically(&dir, "secret_token_123").unwrap();
        assert_eq!(std::fs::read_to_string(&written_path).unwrap(), "secret_token_123");
        let tmp_path = dir.join(format!("auth.token.{}.tmp", std::process::id()));
        assert!(!tmp_path.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn bind_service_listener_returns_none_on_addr_in_use_without_clobbering_token() {
        let existing = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = existing.local_addr().unwrap().to_string();

        let dir = std::env::temp_dir().join(format!(
            "opencontrol_bind_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let token_path = write_auth_token_atomically(&dir, "original_token").unwrap();

        let result = bind_service_listener(&addr, false).await.unwrap();
        assert!(result.is_none());
        assert_eq!(std::fs::read_to_string(&token_path).unwrap(), "original_token");

        drop(existing);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_cache_skips_upsert_for_unchanged_and_detects_metadata_changes() {
        use opencontrol_collectors::{BinaryMetadata, CollectedProcess};
        use opencontrol_common::BinaryInfo;

        let seeded = BinaryInfo {
            id: 42,
            path: r"C:\Tools\demo.exe".to_string(),
            name: "demo.exe".to_string(),
            sha256: Some("abc123".to_string()),
            file_size: Some(4096),
            company: Some("Acme".to_string()),
            description: Some("Demo App".to_string()),
            file_version: Some("1.0.0".to_string()),
            signer_cn: Some("Acme Signer".to_string()),
            is_signed: true,
            first_seen_ms: 1_000,
            last_seen_ms: 1_000,
        };
        let cache = BinaryCache::from_binaries(&[seeded]);
        let cached = cache.entries.get(r"C:\Tools\demo.exe").unwrap();

        let make_proc = |name: &str, meta: BinaryMetadata| CollectedProcess {
            pid: 100,
            parent_pid: Some(1),
            name: name.to_string(),
            path: r"C:\Tools\demo.exe".to_string(),
            user: None,
            start_time_ms: 1_000,
            cpu_pct: 0.0,
            mem_bytes: 0,
            disk_read_bps: 0,
            disk_write_bps: 0,
            net_rx_bps: 0,
            net_tx_bps: 0,
            gpu_pct: None,
            gpu_vram_bytes: None,
            gpu_shared_bytes: None,
            is_app: false,
            metadata: meta,
        };

        // Exact match -> no upsert needed
        let matching = make_proc(
            "demo.exe",
            BinaryMetadata {
                sha256: Some("abc123".to_string()),
                file_size: Some(4096),
                company: Some("Acme".to_string()),
                description: Some("Demo App".to_string()),
                file_version: Some("1.0.0".to_string()),
                signer_cn: Some("Acme Signer".to_string()),
                is_signed: true,
                inspected: true,
            },
        );
        assert!(!cached.needs_upsert(&matching));

        // Pending async inspection (None optional fields) with matching is_signed -> no upsert needed
        let pending = make_proc(
            "demo.exe",
            BinaryMetadata {
                is_signed: true,
                ..Default::default()
            },
        );
        assert!(!cached.needs_upsert(&pending));

        // Changed sha256 -> upsert needed
        let mut hash_changed = matching.clone();
        hash_changed.metadata.sha256 = Some("def456".to_string());
        assert!(cached.needs_upsert(&hash_changed));

        // Flipped is_signed -> upsert needed
        let mut sig_changed = matching.clone();
        sig_changed.metadata.is_signed = false;
        assert!(cached.needs_upsert(&sig_changed));

        // Changed name -> upsert needed
        let mut name_changed = matching.clone();
        name_changed.name = "demo2.exe".to_string();
        assert!(cached.needs_upsert(&name_changed));

        // Newly populated Some(...) metadata field -> upsert needed
        let mut desc_changed = matching;
        desc_changed.metadata.description = Some("Demo App v2".to_string());
        assert!(cached.needs_upsert(&desc_changed));
    }

    #[test]
    fn binary_cache_record_touch_coalesces_max_ts_and_drains() {
        let mut cache = BinaryCache::default();
        cache.record_touch(7, None, 2_000);
        cache.record_touch(7, Some("Acme Signer".to_string()), 5_000);
        cache.record_touch(7, None, 3_000);

        let drained = cache.drain_touches();
        assert_eq!(drained, vec![(7, Some("Acme Signer".to_string()), 5_000)]);
        assert!(cache.drain_touches().is_empty());
    }
}
