use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

use axum::{
    Json, Router,
    body::Body,
    extract::{
        Path, Query, Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use opencontrol_collectors::IconCache;
use opencontrol_common::{
    AlertConfig, AppConfig, AppRule, ControlActionResult, CpuPriority, EventType, HealthStatus,
    FileTraceSnapshot, FileTraceStartRequest, LiveSnapshot, OpenFilesResponse, PerDeviceConfig, SecurityEvent, Severity, SortMetric, TelemetryConfig,
    TimelinePin, WsMessage,
};
use opencontrol_storage::Storage;
use serde::Deserialize;
use tokio::sync::{Notify, RwLock, broadcast};

#[derive(Clone)]
pub struct AppState {
    pub storage: Storage,
    pub config: AppConfig,
    pub started_at: Instant,
    pub latest_snapshot: Arc<RwLock<Option<LiveSnapshot>>>,
    pub ws_tx: broadcast::Sender<WsMessage>,
    pub icon_cache: IconCache,
    pub alert_config: Arc<RwLock<AlertConfig>>,
    pub telemetry_enabled: Arc<AtomicBool>,
    pub sentry_configured: bool,
    pub per_device_config: Arc<RwLock<PerDeviceConfig>>,
    pub etw_active: Arc<AtomicBool>,
    pub active_rules: Arc<RwLock<Vec<AppRule>>>,
    pub shutdown_notify: Arc<Notify>,
    pub auth_token: Arc<String>,
    pub file_trace: Arc<opencontrol_collectors::FileTraceManager>,
    pub file_history_config: Arc<RwLock<opencontrol_common::FileHistoryConfig>>,
    pub file_history: Arc<opencontrol_collectors::FileHistoryRecorder>,
    pub file_history_gate: crate::file_history::HistoryGate,
}

pub fn router(state: AppState) -> Router {
    let auth_state = state.clone();

    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/live", get(live))
        .route("/api/v1/history/system", get(history_system))
        .route("/api/v1/history/apps", get(history_apps))
        .route("/api/v1/history/disks", get(history_disks))
        .route(
            "/api/v1/history/network-interfaces",
            get(history_network_interfaces),
        )
        .route("/api/v1/history/gpus", get(history_gpus))
        .route("/api/v1/binaries", get(list_binaries))
        .route("/api/v1/binaries/{id}", get(get_binary_detail))
        .route("/api/v1/binaries/{id}/icon", get(get_binary_icon))
        .route("/api/v1/binaries/{id}/files", get(get_binary_open_files))
        .route("/api/v1/processes/{pid}/files", get(get_process_open_files))
        .route("/api/v1/file-trace", get(get_file_trace))
        .route("/api/v1/file-trace/start", post(start_file_trace))
        .route("/api/v1/file-trace/stop", post(stop_file_trace))
        .route(
            "/api/v1/file-history",
            get(query_file_history).delete(clear_file_history),
        )
        .route("/api/v1/file-history/status", get(get_file_history_status))
        .route("/api/v1/file-history/config", axum::routing::put(update_file_history_config))
        .route("/api/v1/events", get(query_events))
        .route("/api/v1/pins", get(list_pins).post(create_pin))
        .route("/api/v1/rules", get(list_rules))
        .route("/api/v1/controls/kill", post(control_kill))
        .route("/api/v1/controls/disable", post(control_disable))
        .route("/api/v1/controls/network", post(control_network))
        .route("/api/v1/controls/priority", post(control_priority))
        .route(
            "/api/v1/alerts/config",
            get(get_alert_config).put(update_alert_config),
        )
        .route(
            "/api/v1/telemetry/config",
            get(get_telemetry_config).put(update_telemetry_config),
        )
        .route("/api/v1/telemetry/test", post(test_telemetry))
        .route(
            "/api/v1/settings/per-device-metrics",
            get(get_per_device_config).put(update_per_device_config),
        )
        .route("/api/v1/service/shutdown", post(service_shutdown))
        .route("/api/v1/ws", get(ws_handler))
        .layer(middleware::from_fn_with_state(auth_state, require_auth))
        .with_state(state)
}

async fn require_auth(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let header_token = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim);

    let query_token = req
        .uri()
        .query()
        .and_then(|q| extract_query_token(q));

    let presented = header_token.or(query_token).unwrap_or("");
    if constant_time_eq(presented.as_bytes(), state.auth_token.as_bytes()) {
        Ok(next.run(req).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn extract_query_token(query: &str) -> Option<&str> {
    for pair in query.split('&') {
        if let Some(val) = pair.strip_prefix("token=") {
            return Some(val);
        }
    }
    None
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() || a.is_empty() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn health(State(state): State<AppState>) -> Result<Json<HealthStatus>, (StatusCode, String)> {
    let storage = state.storage.clone();
    let (sys_1s_rows, app_1s_rows, binary_count, event_count) =
        tokio::task::spawn_blocking(move || storage.get_stats())
            .await
            .map_err(internal_err)?
            .map_err(internal_err)?;

    let active_modules = state
        .config
        .modules
        .iter()
        .filter(|m| m.enabled)
        .map(|m| m.kind.clone())
        .collect();

    Ok(Json(HealthStatus {
        version: env!("CARGO_PKG_VERSION").to_string(),
        uptime_secs: state.started_at.elapsed().as_secs(),
        data_dir: state.config.data_dir.display().to_string(),
        sys_1s_rows,
        app_1s_rows,
        binary_count,
        event_count,
        active_modules,
        is_elevated: opencontrol_collectors::is_process_elevated(),
        etw_active: state.etw_active.load(Ordering::Relaxed),
        sentry_configured: state.sentry_configured,
    }))
}

async fn live(State(state): State<AppState>) -> Result<Json<LiveSnapshot>, (StatusCode, String)> {
    let guard = state.latest_snapshot.read().await;
    match guard.as_ref() {
        Some(snap) => Ok(Json(snap.clone())),
        None => Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "collector warming up; no snapshot yet".to_string(),
        )),
    }
}

#[derive(Debug, Deserialize)]
struct SystemHistoryParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    max_points: Option<usize>,
}

async fn history_system(
    State(state): State<AppState>,
    Query(q): Query<SystemHistoryParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 3_600_000);
    let max_points = q.max_points.unwrap_or(600).clamp(10, 5000);

    let storage = state.storage.clone();
    let samples = tokio::task::spawn_blocking(move || {
        storage.query_system_history(from_ms, to_ms, max_points)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(samples))
}

#[derive(Debug, Deserialize)]
struct TopAppsParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    #[serde(alias = "sort_by")]
    sort: Option<String>,
    disk_id: Option<String>,
    if_id: Option<String>,
    limit: Option<usize>,
}

async fn history_apps(
    State(state): State<AppState>,
    Query(q): Query<TopAppsParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 3_600_000);
    let sort_by = SortMetric::from_str(q.sort.as_deref().unwrap_or("cpu"));
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let disk_id = q.disk_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let if_id = q.if_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    let storage = state.storage.clone();
    let apps = tokio::task::spawn_blocking(move || {
        if let Some(d_id) = disk_id.as_deref() {
            storage.query_top_apps_for_disk(from_ms, to_ms, d_id, limit)
        } else if let Some(i_id) = if_id.as_deref() {
            storage.query_top_apps_for_net_if(from_ms, to_ms, i_id, limit)
        } else {
            storage.query_top_apps(from_ms, to_ms, sort_by, limit)
        }
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(apps))
}

#[derive(Debug, Deserialize)]
struct DiskHistoryParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    disk_id: Option<String>,
    max_points: Option<usize>,
}

async fn history_disks(
    State(state): State<AppState>,
    Query(q): Query<DiskHistoryParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 3_600_000);
    let max_points = q.max_points.unwrap_or(600).clamp(10, 5000);
    let disk_id = q
        .disk_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let storage = state.storage.clone();
    let samples = tokio::task::spawn_blocking(move || {
        storage.query_disk_history(from_ms, to_ms, disk_id.as_deref(), max_points)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(samples))
}

#[derive(Debug, Deserialize)]
struct NetIfHistoryParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    if_id: Option<String>,
    max_points: Option<usize>,
}

async fn history_network_interfaces(
    State(state): State<AppState>,
    Query(q): Query<NetIfHistoryParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 3_600_000);
    let max_points = q.max_points.unwrap_or(600).clamp(10, 5000);
    let if_id = q
        .if_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let storage = state.storage.clone();
    let samples = tokio::task::spawn_blocking(move || {
        storage.query_net_if_history(from_ms, to_ms, if_id.as_deref(), max_points)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(samples))
}

#[derive(Debug, Deserialize)]
struct GpuHistoryParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    gpu_id: Option<String>,
    max_points: Option<usize>,
}

async fn history_gpus(
    State(state): State<AppState>,
    Query(q): Query<GpuHistoryParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 3_600_000);
    let max_points = q.max_points.unwrap_or(600).clamp(10, 5000);
    let gpu_id = q
        .gpu_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let storage = state.storage.clone();
    let samples = tokio::task::spawn_blocking(move || {
        storage.query_gpu_history(from_ms, to_ms, gpu_id.as_deref(), max_points)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(samples))
}

#[derive(Debug, Deserialize)]
struct BinariesParams {
    search: Option<String>,
    unsigned_only: Option<bool>,
    limit: Option<usize>,
}

async fn list_binaries(
    State(state): State<AppState>,
    Query(q): Query<BinariesParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let storage = state.storage.clone();
    let search = q.search;
    let unsigned_only = q.unsigned_only.unwrap_or(false);
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);

    let binaries = tokio::task::spawn_blocking(move || {
        storage.list_binaries(search.as_deref(), unsigned_only, limit)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(binaries))
}

async fn get_binary_detail(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let storage = state.storage.clone();
    let detail = tokio::task::spawn_blocking(move || storage.get_binary_detail(id))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;

    match detail {
        Some(d) => Ok(Json(d)),
        None => Err((StatusCode::NOT_FOUND, format!("binary {id} not found"))),
    }
}

#[derive(Debug, Deserialize)]
struct OpenFilesQuery {
    limit: Option<usize>,
}

fn clamp_file_limit(limit: Option<usize>) -> usize {
    limit
        .unwrap_or(opencontrol_collectors::DEFAULT_FILE_LIMIT)
        .clamp(1, 20_000)
}

async fn run_open_files(
    pids: Vec<u32>,
    limit: usize,
) -> Result<Json<OpenFilesResponse>, (StatusCode, String)> {
    let resp = tokio::task::spawn_blocking(move || {
        opencontrol_collectors::snapshot_open_files(&pids, limit)
    })
    .await
    .map_err(internal_err)?;
    Ok(Json(resp))
}

/// Open file handles for every running PID of a binary.
async fn get_binary_open_files(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<OpenFilesQuery>,
) -> Result<Json<OpenFilesResponse>, (StatusCode, String)> {
    let pids: Vec<u32> = state
        .latest_snapshot
        .read()
        .await
        .as_ref()
        .map(|snap| {
            snap.processes
                .iter()
                .filter(|p| p.binary_id == id)
                .map(|p| p.pid)
                .collect()
        })
        .unwrap_or_default();
    run_open_files(pids, clamp_file_limit(q.limit)).await
}

/// Open file handles for a single running PID.
async fn get_process_open_files(
    State(state): State<AppState>,
    Path(pid): Path<u32>,
    Query(q): Query<OpenFilesQuery>,
) -> Result<Json<OpenFilesResponse>, (StatusCode, String)> {
    let known = state
        .latest_snapshot
        .read()
        .await
        .as_ref()
        .is_some_and(|snap| snap.processes.iter().any(|p| p.pid == pid));
    if !known {
        return Err((StatusCode::NOT_FOUND, format!("pid {pid} is not running")));
    }
    run_open_files(vec![pid], clamp_file_limit(q.limit)).await
}

/// Starts (or retargets) the live ETW file trace for `pids` and/or every PID of `binary_id`.
async fn start_file_trace(
    State(state): State<AppState>,
    Json(req): Json<FileTraceStartRequest>,
) -> Result<Json<FileTraceSnapshot>, (StatusCode, String)> {
    let mut pids = req.pids;
    if let Some(bin_id) = req.binary_id
        && let Some(snap) = state.latest_snapshot.read().await.as_ref()
    {
        pids.extend(
            snap.processes
                .iter()
                .filter(|p| p.binary_id == bin_id)
                .map(|p| p.pid),
        );
    }
    pids.retain(|p| *p > 4);
    pids.sort_unstable();
    pids.dedup();
    if pids.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "no running processes to trace".to_string()));
    }
    let manager = state.file_trace.clone();
    let snap = tokio::task::spawn_blocking(move || manager.start(&pids))
        .await
        .map_err(internal_err)?;
    Ok(Json(snap))
}

async fn get_file_trace(
    State(state): State<AppState>,
) -> Result<Json<FileTraceSnapshot>, (StatusCode, String)> {
    let manager = state.file_trace.clone();
    let snap = tokio::task::spawn_blocking(move || manager.snapshot())
        .await
        .map_err(internal_err)?;
    Ok(Json(snap))
}

async fn stop_file_trace(
    State(state): State<AppState>,
) -> Result<Json<FileTraceSnapshot>, (StatusCode, String)> {
    let manager = state.file_trace.clone();
    let snap = tokio::task::spawn_blocking(move || manager.stop())
        .await
        .map_err(internal_err)?;
    Ok(Json(snap))
}

async fn get_binary_icon(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, (StatusCode, String)> {
    let storage = state.storage.clone();
    let icon_cache = state.icon_cache.clone();

    let png_opt = tokio::task::spawn_blocking(move || -> Result<Option<Vec<u8>>, String> {
        let detail = storage.get_binary_detail(id).map_err(|e| e.to_string())?;
        let Some(detail) = detail else {
            return Ok(None);
        };
        Ok(icon_cache.get_or_extract_png(&detail.binary.path))
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    match png_opt {
        Some(bytes) => Ok(Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "public, max-age=86400")
            .body(Body::from(bytes))
            .unwrap()),
        None => Err((StatusCode::NOT_FOUND, "icon not available".to_string())),
    }
}

#[derive(Debug, Deserialize)]
struct EventsParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    #[serde(rename = "type")]
    event_type: Option<String>,
    binary_id: Option<i64>,
    limit: Option<usize>,
}

async fn query_events(
    State(state): State<AppState>,
    Query(q): Query<EventsParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let storage = state.storage.clone();
    let parsed_type = q.event_type.as_deref().and_then(EventType::from_str);
    let limit = q.limit.unwrap_or(200).clamp(1, 2000);

    let events = tokio::task::spawn_blocking(move || {
        storage.query_events(q.from_ms, q.to_ms, parsed_type, q.binary_id, limit)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok(Json(events))
}

#[derive(Debug, Deserialize)]
struct PinsParams {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
}

async fn list_pins(
    State(state): State<AppState>,
    Query(q): Query<PinsParams>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let storage = state.storage.clone();
    let pins = tokio::task::spawn_blocking(move || storage.list_pins(q.from_ms, q.to_ms))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;

    Ok(Json(pins))
}

#[derive(Debug, Deserialize)]
struct CreatePinRequest {
    ts_ms: Option<i64>,
    label: String,
    #[serde(default)]
    note: String,
}

async fn create_pin(
    State(state): State<AppState>,
    Json(req): Json<CreatePinRequest>,
) -> Result<(StatusCode, Json<TimelinePin>), (StatusCode, String)> {
    let ts_ms = req.ts_ms.unwrap_or_else(|| Utc::now().timestamp_millis());
    let label = req.label;
    let note = req.note;

    let storage = state.storage.clone();
    let ws_tx = state.ws_tx.clone();

    let pin = tokio::task::spawn_blocking(move || -> opencontrol_storage::Result<TimelinePin> {
        let pin = storage.insert_pin(ts_ms, &label, &note)?;
        let ev = SecurityEvent {
            id: 0,
            ts_ms,
            event_type: EventType::TimelinePin,
            binary_id: None,
            pid: None,
            parent_pid: None,
            severity: Severity::Info,
            summary: format!("Pinned moment: {}", pin.label),
            details_json: serde_json::json!({ "pin_id": pin.id, "note": pin.note }).to_string(),
        };
        let ev_id = storage.insert_event(&ev)?;
        let mut emitted = ev;
        emitted.id = ev_id;
        let _ = ws_tx.send(WsMessage::Event(emitted));
        Ok(pin)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    Ok((StatusCode::CREATED, Json(pin)))
}

async fn list_rules(
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let storage = state.storage.clone();
    let rules = tokio::task::spawn_blocking(move || storage.list_rules(true))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;
    Ok(Json(rules))
}

#[derive(Debug, Deserialize)]
struct KillRequest {
    binary_id: Option<i64>,
    pids: Option<Vec<u32>>,
}

async fn control_kill(
    State(state): State<AppState>,
    Json(req): Json<KillRequest>,
) -> Result<Json<ControlActionResult>, (StatusCode, String)> {
    let mut target_pids = req.pids.unwrap_or_default();
    let mut binary_name = String::new();
    if let Some(bin_id) = req.binary_id
        && let Some(snap) = state.latest_snapshot.read().await.as_ref()
    {
        for p in &snap.processes {
            if p.binary_id == bin_id {
                target_pids.push(p.pid);
                if binary_name.is_empty() {
                    binary_name = p.name.clone();
                }
            }
        }
    }

    let storage = state.storage.clone();
    let ws_tx = state.ws_tx.clone();
    let bin_id_opt = req.binary_id;

    let res = tokio::task::spawn_blocking(move || {
        let result = opencontrol_controls::kill_pids(&target_pids);
        if result.ok && !result.affected_pids.is_empty() {
            let label = if binary_name.is_empty() {
                "process(es)".to_string()
            } else {
                binary_name
            };
            let ev = SecurityEvent {
                id: 0,
                ts_ms: Utc::now().timestamp_millis(),
                event_type: EventType::AppKilled,
                binary_id: bin_id_opt,
                pid: result.affected_pids.first().copied(),
                parent_pid: None,
                severity: Severity::Notice,
                summary: format!(
                    "Killed {} ({} instance(s))",
                    label,
                    result.affected_pids.len()
                ),
                details_json: serde_json::json!({ "pids": result.affected_pids }).to_string(),
            };
            if let Ok(id) = storage.insert_event(&ev) {
                let mut emitted = ev;
                emitted.id = id;
                let _ = ws_tx.send(WsMessage::Event(emitted));
            }
        }
        result
    })
    .await
    .map_err(internal_err)?;

    Ok(Json(res))
}

#[derive(Debug, Deserialize)]
struct DisableRequest {
    binary_id: i64,
    disabled: bool,
}

async fn control_disable(
    State(state): State<AppState>,
    Json(req): Json<DisableRequest>,
) -> Result<Json<ControlActionResult>, (StatusCode, String)> {
    let storage = state.storage.clone();
    let detail = tokio::task::spawn_blocking(move || storage.get_binary_detail(req.binary_id))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("binary {} not found", req.binary_id)))?;

    let mut live_pids = Vec::new();
    if req.disabled
        && let Some(snap) = state.latest_snapshot.read().await.as_ref()
    {
        for p in &snap.processes {
            if p.binary_id == req.binary_id {
                live_pids.push(p.pid);
            }
        }
    }

    let storage = state.storage.clone();
    let ws_tx = state.ws_tx.clone();
    let bin = detail.binary;

    let res = tokio::task::spawn_blocking(move || -> opencontrol_storage::Result<(ControlActionResult, Vec<AppRule>)> {
        let mut killed = Vec::new();
        if req.disabled {
            storage.upsert_rule(
                &bin.name,
                Some(&bin.path),
                bin.signer_cn.as_deref(),
                "disable",
                true,
            )?;
            if !live_pids.is_empty() {
                let k = opencontrol_controls::kill_pids(&live_pids);
                killed = k.affected_pids;
            }
        } else {
            storage.delete_rule_by_path_and_kind(&bin.path, "disable")?;
        }

        let updated_rules = storage.list_rules(true)?;

        let msg = if req.disabled {
            if killed.is_empty() {
                format!("Disabled {} (auto-blocked on launch)", bin.name)
            } else {
                format!(
                    "Disabled {} and terminated {} running instance(s)",
                    bin.name,
                    killed.len()
                )
            }
        } else {
            format!("Re-enabled {}", bin.name)
        };

        let ev = SecurityEvent {
            id: 0,
            ts_ms: Utc::now().timestamp_millis(),
            event_type: EventType::AppDisabled,
            binary_id: Some(bin.id),
            pid: killed.first().copied(),
            parent_pid: None,
            severity: Severity::Notice,
            summary: msg.clone(),
            details_json: serde_json::json!({ "disabled": req.disabled, "path": bin.path }).to_string(),
        };
        if let Ok(id) = storage.insert_event(&ev) {
            let mut emitted = ev;
            emitted.id = id;
            let _ = ws_tx.send(WsMessage::Event(emitted));
        }

        Ok((
            ControlActionResult {
                ok: true,
                message: msg,
                affected_pids: killed,
                elevation_required: false,
            },
            updated_rules,
        ))
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    *state.active_rules.write().await = res.1;
    Ok(Json(res.0))
}

#[derive(Debug, Deserialize)]
struct NetworkRequest {
    binary_id: i64,
    blocked: bool,
}

async fn control_network(
    State(state): State<AppState>,
    Json(req): Json<NetworkRequest>,
) -> Result<Json<ControlActionResult>, (StatusCode, String)> {
    let storage = state.storage.clone();
    let detail = tokio::task::spawn_blocking(move || storage.get_binary_detail(req.binary_id))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("binary {} not found", req.binary_id)))?;

    let storage = state.storage.clone();
    let ws_tx = state.ws_tx.clone();
    let bin = detail.binary;

    let res = tokio::task::spawn_blocking(move || -> opencontrol_storage::Result<(ControlActionResult, Option<Vec<AppRule>>)> {
        let result = opencontrol_controls::set_network_block(&bin.path, req.blocked);
        let mut updated_rules = None;
        if result.ok {
            if req.blocked {
                storage.upsert_rule(
                    &bin.name,
                    Some(&bin.path),
                    bin.signer_cn.as_deref(),
                    "block_network",
                    true,
                )?;
            } else {
                storage.delete_rule_by_path_and_kind(&bin.path, "block_network")?;
            }
            updated_rules = Some(storage.list_rules(true)?);

            let ev = SecurityEvent {
                id: 0,
                ts_ms: Utc::now().timestamp_millis(),
                event_type: EventType::NetworkBlocked,
                binary_id: Some(bin.id),
                pid: None,
                parent_pid: None,
                severity: Severity::Notice,
                summary: result.message.clone(),
                details_json: serde_json::json!({ "blocked": req.blocked, "path": bin.path }).to_string(),
            };
            if let Ok(id) = storage.insert_event(&ev) {
                let mut emitted = ev;
                emitted.id = id;
                let _ = ws_tx.send(WsMessage::Event(emitted));
            }
        }
        Ok((result, updated_rules))
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    if let Some(rules) = res.1 {
        *state.active_rules.write().await = rules;
    }
    Ok(Json(res.0))
}

#[derive(Debug, Deserialize)]
struct PriorityRequest {
    binary_id: i64,
    priority: String,
}

async fn control_priority(
    State(state): State<AppState>,
    Json(req): Json<PriorityRequest>,
) -> Result<Json<ControlActionResult>, (StatusCode, String)> {
    let priority = CpuPriority::from_str(&req.priority)
        .ok_or_else(|| (StatusCode::BAD_REQUEST, format!("invalid priority: {}", req.priority)))?;

    let storage = state.storage.clone();
    let detail = tokio::task::spawn_blocking(move || storage.get_binary_detail(req.binary_id))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?
        .ok_or_else(|| (StatusCode::NOT_FOUND, format!("binary {} not found", req.binary_id)))?;

    let mut live_pids = Vec::new();
    if let Some(snap) = state.latest_snapshot.read().await.as_ref() {
        for p in &snap.processes {
            if p.binary_id == req.binary_id {
                live_pids.push(p.pid);
            }
        }
    }

    let storage = state.storage.clone();
    let ws_tx = state.ws_tx.clone();
    let bin = detail.binary;

    let res = tokio::task::spawn_blocking(move || -> opencontrol_storage::Result<(ControlActionResult, Vec<AppRule>)> {
        let result = opencontrol_controls::set_pids_priority(&live_pids, priority);
        if priority == CpuPriority::Normal {
            storage.delete_rule_by_path_and_kind(&bin.path, "priority:")?;
        } else {
            storage.upsert_rule(
                &bin.name,
                Some(&bin.path),
                bin.signer_cn.as_deref(),
                &format!("priority:{}", priority.as_str()),
                true,
            )?;
        }
        let updated_rules = storage.list_rules(true)?;

        let ev = SecurityEvent {
            id: 0,
            ts_ms: Utc::now().timestamp_millis(),
            event_type: EventType::PriorityChanged,
            binary_id: Some(bin.id),
            pid: result.affected_pids.first().copied(),
            parent_pid: None,
            severity: Severity::Info,
            summary: format!("CPU priority set to {} for {}", priority.as_str(), bin.name),
            details_json: serde_json::json!({ "priority": priority.as_str(), "path": bin.path }).to_string(),
        };
        if let Ok(id) = storage.insert_event(&ev) {
            let mut emitted = ev;
            emitted.id = id;
            let _ = ws_tx.send(WsMessage::Event(emitted));
        }

        Ok((result, updated_rules))
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;

    *state.active_rules.write().await = res.1;
    Ok(Json(res.0))
}

async fn get_alert_config(State(state): State<AppState>) -> Json<AlertConfig> {
    let guard = state.alert_config.read().await;
    Json(guard.clone())
}

async fn update_alert_config(
    State(state): State<AppState>,
    Json(new_cfg): Json<AlertConfig>,
) -> Result<Json<AlertConfig>, (StatusCode, String)> {
    let alerts_path = state.config.data_dir.join("alerts.json");
    let serialized = serde_json::to_string_pretty(&new_cfg).map_err(internal_err)?;
    tokio::task::spawn_blocking(move || std::fs::write(alerts_path, serialized))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;

    *state.alert_config.write().await = new_cfg.clone();
    Ok(Json(new_cfg))
}

async fn get_telemetry_config(State(state): State<AppState>) -> Json<TelemetryConfig> {
    Json(TelemetryConfig {
        enabled: state.telemetry_enabled.load(Ordering::Relaxed),
    })
}

async fn update_telemetry_config(
    State(state): State<AppState>,
    Json(new_cfg): Json<TelemetryConfig>,
) -> Result<Json<TelemetryConfig>, (StatusCode, String)> {
    let path = state.config.data_dir.join("telemetry.json");
    let serialized = serde_json::to_string_pretty(&new_cfg).map_err(internal_err)?;
    tokio::task::spawn_blocking(move || std::fs::write(path, serialized))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;

    state
        .telemetry_enabled
        .store(new_cfg.enabled, Ordering::Relaxed);
    Ok(Json(new_cfg))
}

async fn test_telemetry(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    if !state.sentry_configured {
        return Err((
            StatusCode::BAD_REQUEST,
            "Sentry DSN is not configured in this build".to_string(),
        ));
    }
    if !state.telemetry_enabled.load(Ordering::Relaxed) {
        return Err((
            StatusCode::BAD_REQUEST,
            "Anonymous error reporting is disabled".to_string(),
        ));
    }
    sentry::capture_message("OpenControl service test error report", sentry::Level::Error);
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ---- Persisted file access history (opt-in) ----

async fn file_history_status(state: &AppState) -> Result<opencontrol_common::FileHistoryStatus, (StatusCode, String)> {
    let cfg = state.file_history_config.read().await.clone();
    let active = state.file_history.is_active();
    let storage = state.storage.clone();
    let row_count = tokio::task::spawn_blocking(move || storage.file_history_row_count())
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;
    Ok(opencontrol_common::FileHistoryStatus {
        enabled: cfg.enabled,
        active,
        requires_elevation: cfg.enabled && !active && !opencontrol_collectors::is_process_elevated(),
        retention_days: cfg.retention_days,
        row_count,
    })
}

async fn get_file_history_status(
    State(state): State<AppState>,
) -> Result<Json<opencontrol_common::FileHistoryStatus>, (StatusCode, String)> {
    Ok(Json(file_history_status(&state).await?))
}

async fn update_file_history_config(
    State(state): State<AppState>,
    Json(mut new_cfg): Json<opencontrol_common::FileHistoryConfig>,
) -> Result<Json<opencontrol_common::FileHistoryStatus>, (StatusCode, String)> {
    new_cfg.retention_days = crate::file_history::clamp_retention_days(new_cfg.retention_days);
    let path = state.config.data_dir.join(crate::file_history::CONFIG_FILE);
    let serialized = serde_json::to_string_pretty(&new_cfg).map_err(internal_err)?;
    tokio::task::spawn_blocking(move || std::fs::write(path, serialized))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;
    *state.file_history_config.write().await = new_cfg;
    Ok(Json(file_history_status(&state).await?))
}

#[derive(Debug, Deserialize)]
struct FileHistoryParams {
    binary_id: Option<i64>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    q: Option<String>,
    limit: Option<usize>,
}

async fn query_file_history(
    State(state): State<AppState>,
    Query(q): Query<FileHistoryParams>,
) -> Result<Json<opencontrol_common::FileHistoryResponse>, (StatusCode, String)> {
    let storage = state.storage.clone();
    let now = Utc::now().timestamp_millis();
    let to_ms = q.to_ms.unwrap_or(now);
    let from_ms = q.from_ms.unwrap_or(to_ms - 24 * 60 * 60 * 1000);
    let from_ms = crate::file_history::history_query_from(from_ms);
    let limit = q.limit.unwrap_or(500).clamp(1, 5000);
    let entries = tokio::task::spawn_blocking(move || {
        storage.query_file_history(q.binary_id, from_ms, to_ms, q.q.as_deref(), limit)
    })
    .await
    .map_err(internal_err)?
    .map_err(internal_err)?;
    Ok(Json(opencontrol_common::FileHistoryResponse { entries }))
}

async fn clear_file_history(State(state): State<AppState>) -> Result<StatusCode, (StatusCode, String)> {
    crate::file_history::clear_all(&state.file_history_gate, &state.file_history, &state.storage)
        .await
        .map_err(internal_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn get_per_device_config(State(state): State<AppState>) -> Json<PerDeviceConfig> {
    let guard = state.per_device_config.read().await;
    Json(guard.clone())
}

async fn update_per_device_config(
    State(state): State<AppState>,
    Json(new_cfg): Json<PerDeviceConfig>,
) -> Result<Json<PerDeviceConfig>, (StatusCode, String)> {
    let mut guard = state.per_device_config.write().await;
    let path = state.config.data_dir.join("per_device_metrics.json");
    let serialized = serde_json::to_string_pretty(&new_cfg).map_err(internal_err)?;
    tokio::task::spawn_blocking(move || std::fs::write(path, serialized))
        .await
        .map_err(internal_err)?
        .map_err(internal_err)?;

    *guard = new_cfg.clone();
    Ok(Json(new_cfg))
}

async fn service_shutdown(State(state): State<AppState>) -> StatusCode {
    state.shutdown_notify.notify_one();
    StatusCode::OK
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(|socket| handle_ws(socket, state))
}

async fn handle_ws(mut socket: WebSocket, state: AppState) {
    if let Some(snap) = state.latest_snapshot.read().await.as_ref()
        && let Ok(text) = serde_json::to_string(&WsMessage::Snapshot(snap.clone()))
        && socket.send(Message::Text(text.into())).await.is_err()
    {
        return;
    }

    let mut rx = state.ws_tx.subscribe();
    loop {
        match rx.recv().await {
            Ok(msg) => {
                if let Ok(text) = serde_json::to_string(&msg)
                    && socket.send(Message::Text(text.into())).await.is_err()
                {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

fn internal_err<E: std::fmt::Display>(err: E) -> (StatusCode, String) {
    let msg = err.to_string();
    sentry::capture_message(&msg, sentry::Level::Error);
    (StatusCode::INTERNAL_SERVER_ERROR, msg)
}

#[cfg(test)]
mod tests {
    use super::{TopAppsParams, clamp_file_limit, constant_time_eq, extract_query_token};

    #[test]
    fn constant_time_eq_checks_exact_match() {
        assert!(constant_time_eq(b"abc123", b"abc123"));
        assert!(!constant_time_eq(b"abc123", b"abc124"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b""));
    }

    #[test]
    fn clamp_file_limit_bounds_values() {
        assert_eq!(clamp_file_limit(None), opencontrol_collectors::DEFAULT_FILE_LIMIT);
        assert_eq!(clamp_file_limit(Some(0)), 1);
        assert_eq!(clamp_file_limit(Some(10)), 10);
        assert_eq!(clamp_file_limit(Some(usize::MAX)), 20_000);
    }

    #[test]
    fn extract_query_token_finds_token_param() {
        assert_eq!(extract_query_token("foo=1&token=secret99&bar=2"), Some("secret99"));
        assert_eq!(extract_query_token("foo=1"), None);
    }

    #[test]
    fn top_apps_params_accepts_sort_and_sort_by_alias() {
        use axum::extract::Query;
        use axum::http::Uri;

        let uri_sort: Uri = "/api/v1/history/apps?sort=disk".parse().unwrap();
        let q1: Query<TopAppsParams> = Query::try_from_uri(&uri_sort).unwrap();
        assert_eq!(q1.0.sort.as_deref(), Some("disk"));

        let uri_alias: Uri = "/api/v1/history/apps?sort_by=net".parse().unwrap();
        let q2: Query<TopAppsParams> = Query::try_from_uri(&uri_alias).unwrap();
        assert_eq!(q2.0.sort.as_deref(), Some("net"));
    }
}
