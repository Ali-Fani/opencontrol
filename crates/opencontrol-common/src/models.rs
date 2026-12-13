use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemSample {
    pub ts_ms: i64,
    pub cpu_pct: f32,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub gpu_pct: Option<f32>,
    pub temp_cpu_c: Option<f32>,
    pub temp_gpu_c: Option<f32>,
    #[serde(default)]
    pub gpu_vram_used_bytes: Option<u64>,
    #[serde(default)]
    pub gpu_vram_total_bytes: Option<u64>,
    #[serde(default)]
    pub gpu_power_w: Option<f32>,
    pub process_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppMetricSample {
    pub ts_ms: i64,
    pub binary_id: i64,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub gpu_pct: Option<f32>,
    #[serde(default)]
    pub gpu_vram_bytes: Option<u64>,
    pub instance_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAggregate {
    pub binary_id: i64,
    pub name: String,
    pub path: String,
    pub company: Option<String>,
    pub signer_cn: Option<String>,
    pub is_signed: bool,
    pub avg_cpu_pct: f32,
    pub max_cpu_pct: f32,
    pub avg_mem_bytes: u64,
    pub max_mem_bytes: u64,
    pub total_disk_read_bytes: u64,
    pub total_disk_write_bytes: u64,
    pub total_net_rx_bytes: u64,
    pub total_net_tx_bytes: u64,
    #[serde(default)]
    pub avg_gpu_pct: f32,
    #[serde(default)]
    pub max_gpu_pct: f32,
    #[serde(default)]
    pub avg_gpu_vram_bytes: u64,
    #[serde(default)]
    pub max_gpu_vram_bytes: u64,
    pub max_instance_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryInfo {
    pub id: i64,
    pub path: String,
    pub name: String,
    pub sha256: Option<String>,
    pub file_size: Option<u64>,
    pub company: Option<String>,
    pub description: Option<String>,
    pub file_version: Option<String>,
    pub signer_cn: Option<String>,
    pub is_signed: bool,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryUpsertOutcome {
    Existing,
    FirstSeen,
    HashChanged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub binary_id: i64,
    pub name: String,
    pub path: String,
    pub user: Option<String>,
    pub start_time_ms: i64,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    #[serde(default)]
    pub net_rx_bps: u64,
    #[serde(default)]
    pub net_tx_bps: u64,
    #[serde(default)]
    pub gpu_pct: Option<f32>,
    #[serde(default)]
    pub gpu_vram_bytes: Option<u64>,
    #[serde(default)]
    pub gpu_shared_bytes: Option<u64>,
    #[serde(default)]
    pub is_app: bool,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub sig_pending: bool,
    pub is_signed: bool,
    pub signer_cn: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    ProcessStart,
    ProcessExit,
    BinaryFirstSeen,
    UnsignedLaunch,
    HashChanged,
    TimelinePin,
    AppKilled,
    AppDisabled,
    NetworkBlocked,
    PriorityChanged,
    CameraAccess,
    MicAccess,
    LocationAccess,
    HostsFileChanged,
    NewStartupApp,
    NewBrowserExtension,
}

impl EventType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ProcessStart => "process_start",
            Self::ProcessExit => "process_exit",
            Self::BinaryFirstSeen => "binary_first_seen",
            Self::UnsignedLaunch => "unsigned_launch",
            Self::HashChanged => "hash_changed",
            Self::TimelinePin => "timeline_pin",
            Self::AppKilled => "app_killed",
            Self::AppDisabled => "app_disabled",
            Self::NetworkBlocked => "network_blocked",
            Self::PriorityChanged => "priority_changed",
            Self::CameraAccess => "camera_access",
            Self::MicAccess => "mic_access",
            Self::LocationAccess => "location_access",
            Self::HostsFileChanged => "hosts_file_changed",
            Self::NewStartupApp => "new_startup_app",
            Self::NewBrowserExtension => "new_browser_extension",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "process_start" => Some(Self::ProcessStart),
            "process_exit" => Some(Self::ProcessExit),
            "binary_first_seen" => Some(Self::BinaryFirstSeen),
            "unsigned_launch" => Some(Self::UnsignedLaunch),
            "hash_changed" => Some(Self::HashChanged),
            "timeline_pin" => Some(Self::TimelinePin),
            "app_killed" => Some(Self::AppKilled),
            "app_disabled" => Some(Self::AppDisabled),
            "network_blocked" => Some(Self::NetworkBlocked),
            "priority_changed" => Some(Self::PriorityChanged),
            "camera_access" => Some(Self::CameraAccess),
            "mic_access" => Some(Self::MicAccess),
            "location_access" => Some(Self::LocationAccess),
            "hosts_file_changed" => Some(Self::HostsFileChanged),
            "new_startup_app" => Some(Self::NewStartupApp),
            "new_browser_extension" => Some(Self::NewBrowserExtension),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Notice,
    Warning,
    Critical,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Notice => "notice",
            Self::Warning => "warning",
            Self::Critical => "critical",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "notice" => Self::Notice,
            "warning" => Self::Warning,
            "critical" => Self::Critical,
            _ => Self::Info,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityEvent {
    pub id: i64,
    pub ts_ms: i64,
    pub event_type: EventType,
    pub binary_id: Option<i64>,
    pub pid: Option<u32>,
    pub parent_pid: Option<u32>,
    pub severity: Severity,
    pub summary: String,
    pub details_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelinePin {
    pub id: i64,
    pub ts_ms: i64,
    pub label: String,
    pub note: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeResolution {
    Raw1s,
    Rollup10s,
    Rollup1m,
    Rollup5m,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortMetric {
    Cpu,
    Mem,
    Disk,
    Net,
    Gpu,
    GpuVram,
}

impl SortMetric {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "mem" | "memory" => Self::Mem,
            "disk" => Self::Disk,
            "net" | "network" => Self::Net,
            "gpu" => Self::Gpu,
            "gpu_vram" | "vram" => Self::GpuVram,
            _ => Self::Cpu,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryDetail {
    pub binary: BinaryInfo,
    pub recent_events: Vec<SecurityEvent>,
    pub recent_metrics: Vec<AppMetricSample>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthStatus {
    pub version: String,
    pub uptime_secs: u64,
    pub data_dir: String,
    pub sys_1s_rows: i64,
    pub app_1s_rows: i64,
    pub binary_count: i64,
    pub event_count: i64,
    pub active_modules: Vec<String>,
    #[serde(default)]
    pub is_elevated: bool,
    #[serde(default)]
    pub etw_active: bool,
    #[serde(default)]
    pub sentry_configured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppDiskMetricSample {
    pub ts_ms: i64,
    pub disk_id: String,
    pub binary_id: i64,
    pub read_bps: u64,
    pub write_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppNetMetricSample {
    pub ts_ms: i64,
    pub if_id: String,
    pub binary_id: i64,
    pub rx_bps: u64,
    pub tx_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiskSample {
    pub ts_ms: i64,
    pub disk_id: String,
    pub label: String,
    pub read_bps: u64,
    pub write_bps: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raid_group: Option<String>,
    #[serde(default)]
    pub is_raid_virtual: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetIfSample {
    pub ts_ms: i64,
    pub if_id: String,
    pub label: String,
    pub rx_bps: u64,
    pub tx_bps: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_if_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PerDeviceConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub etw_enabled: bool,
    #[serde(default)]
    pub excluded_disks: Vec<String>,
    #[serde(default)]
    pub excluded_interfaces: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuDeviceSample {
    pub ts_ms: i64,
    pub gpu_id: String,
    pub name: String,
    pub vendor: String,
    pub utilization_pct: f32,
    #[serde(default)]
    pub engine_3d_pct: Option<f32>,
    #[serde(default)]
    pub engine_copy_pct: Option<f32>,
    #[serde(default)]
    pub engine_video_decode_pct: Option<f32>,
    #[serde(default)]
    pub engine_video_encode_pct: Option<f32>,
    #[serde(default)]
    pub engine_compute_pct: Option<f32>,
    pub vram_used_bytes: u64,
    pub vram_total_bytes: u64,
    #[serde(default)]
    pub shared_mem_used_bytes: u64,
    #[serde(default)]
    pub shared_mem_total_bytes: u64,
    #[serde(default)]
    pub temp_c: Option<f32>,
    #[serde(default)]
    pub temp_hotspot_c: Option<f32>,
    #[serde(default)]
    pub power_w: Option<f32>,
    #[serde(default)]
    pub power_limit_w: Option<f32>,
    #[serde(default)]
    pub clock_core_mhz: Option<u32>,
    #[serde(default)]
    pub clock_mem_mhz: Option<u32>,
    #[serde(default)]
    pub fan_speed_pct: Option<f32>,
    #[serde(default)]
    pub fan_rpm: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveSnapshot {
    pub system: SystemSample,
    pub processes: Vec<RunningProcess>,
    #[serde(default)]
    pub disks: Vec<DiskSample>,
    #[serde(default)]
    pub interfaces: Vec<NetIfSample>,
    #[serde(default)]
    pub gpus: Vec<GpuDeviceSample>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum WsMessage {
    Snapshot(LiveSnapshot),
    Event(SecurityEvent),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CpuPriority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
    Realtime,
}

impl CpuPriority {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::BelowNormal => "below_normal",
            Self::Normal => "normal",
            Self::AboveNormal => "above_normal",
            Self::High => "high",
            Self::Realtime => "realtime",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "idle" => Some(Self::Idle),
            "below_normal" => Some(Self::BelowNormal),
            "normal" => Some(Self::Normal),
            "above_normal" => Some(Self::AboveNormal),
            "high" => Some(Self::High),
            "realtime" => Some(Self::Realtime),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppRule {
    pub id: i64,
    pub name: String,
    pub binary_path: Option<String>,
    pub signer_cn: Option<String>,
    pub action: String,
    pub enabled: bool,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlActionResult {
    pub ok: bool,
    pub message: String,
    pub affected_pids: Vec<u32>,
    pub elevation_required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertMode {
    ShowAlert,
    LogOnly,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertConfig {
    pub enabled: bool,
    pub do_not_disturb: bool,
    pub native_windows_toasts: bool,
    pub modes: HashMap<String, AlertMode>,
    pub excluded_paths: Vec<String>,
}

impl Default for AlertConfig {
    fn default() -> Self {
        let mut modes = HashMap::new();
        for key in [
            "binary_first_seen",
            "hash_changed",
            "camera_access",
            "mic_access",
            "hosts_file_changed",
            "new_startup_app",
            "new_browser_extension",
        ] {
            modes.insert(key.to_string(), AlertMode::ShowAlert);
        }
        for key in ["unsigned_launch", "location_access", "timeline_pin"] {
            modes.insert(key.to_string(), AlertMode::LogOnly);
        }
        Self {
            enabled: true,
            do_not_disturb: false,
            native_windows_toasts: false,
            modes,
            excluded_paths: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetryConfig {
    #[serde(default)]
    pub enabled: bool,
}

/// One file (or directory) a process holds an open handle to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenFileEntry {
    pub pid: u32,
    pub path: String,
    #[serde(default)]
    pub is_directory: bool,
    #[serde(default)]
    pub can_read: bool,
    #[serde(default)]
    pub can_write: bool,
    #[serde(default)]
    pub can_delete: bool,
    #[serde(default)]
    pub handle_count: u32,
    #[serde(default)]
    pub file_size: Option<u64>,
}

/// Snapshot of open file handles for one PID or all PIDs of a binary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenFilesResponse {
    #[serde(default)]
    pub pids_inspected: u32,
    /// PIDs whose handle table could not be opened (protected, or service not elevated).
    #[serde(default)]
    pub access_denied_pids: Vec<u32>,
    #[serde(default)]
    pub files: Vec<OpenFileEntry>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub is_elevated: bool,
}

/// Aggregated live file activity of one process on one path (from kernel ETW `FileIo`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileActivityEntry {
    pub pid: u32,
    pub path: String,
    /// Any of `create`, `read`, `write`, `delete`, `rename`.
    #[serde(default)]
    pub ops: Vec<String>,
    #[serde(default)]
    pub read_bytes: u64,
    #[serde(default)]
    pub write_bytes: u64,
    #[serde(default)]
    pub event_count: u64,
    #[serde(default)]
    pub last_seen_ms: i64,
    /// Start of the [`FILE_HISTORY_BUCKET_MS`] bucket the activity happened in (recorder rows
    /// only; `0` for live-trace rows, which are not bucketed).
    #[serde(default)]
    pub bucket_start_ms: i64,
}

/// File access history is recorded in event-time buckets of this length, so "what was app X
/// doing at time T" is answered to within one bucket regardless of when rows are flushed.
/// One second matches the timeline's finest resolution (the per-app samples are 1 s apart).
pub const FILE_HISTORY_BUCKET_MS: i64 = 1_000;

/// State of the on-demand live file trace plus its captured entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileTraceSnapshot {
    #[serde(default)]
    pub active: bool,
    /// `true` when the trace could not start because the service is not elevated.
    #[serde(default)]
    pub requires_elevation: bool,
    #[serde(default)]
    pub target_pids: Vec<u32>,
    #[serde(default)]
    pub started_at_ms: i64,
    /// Events discarded because the entry cap was reached.
    #[serde(default)]
    pub dropped_events: u64,
    /// Events whose file path could not be resolved (file opened before the trace began).
    #[serde(default)]
    pub unresolved_events: u64,
    #[serde(default)]
    pub entries: Vec<FileActivityEntry>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileTraceStartRequest {
    #[serde(default)]
    pub pids: Vec<u32>,
    #[serde(default)]
    pub binary_id: Option<i64>,
}

// ---------------------------------------------------------------------------------------------
// Persisted file access history (opt-in, recorded from kernel ETW `FileIo`)
// ---------------------------------------------------------------------------------------------

pub const FILE_OP_CREATE: u8 = 1;
pub const FILE_OP_READ: u8 = 2;
pub const FILE_OP_WRITE: u8 = 4;
pub const FILE_OP_DELETE: u8 = 8;
pub const FILE_OP_RENAME: u8 = 16;

/// Converts a `FILE_OP_*` bit mask to the wire names (`create`, `read`, `write`, `delete`, `rename`).
pub fn file_ops_to_strings(mask: u8) -> Vec<String> {
    [
        (FILE_OP_CREATE, "create"),
        (FILE_OP_READ, "read"),
        (FILE_OP_WRITE, "write"),
        (FILE_OP_DELETE, "delete"),
        (FILE_OP_RENAME, "rename"),
    ]
    .into_iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, name)| name.to_string())
    .collect()
}

fn default_file_history_retention_days() -> i64 {
    7
}

/// User setting for background file access recording. **Off by default** (privacy-sensitive).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_file_history_retention_days")]
    pub retention_days: i64,
}

impl Default for FileHistoryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            retention_days: default_file_history_retention_days(),
        }
    }
}

/// Recorder state plus its setting, returned by `GET /api/v1/file-history/status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryStatus {
    #[serde(default)]
    pub enabled: bool,
    /// `true` while the background ETW recorder is actually running.
    #[serde(default)]
    pub active: bool,
    /// `true` when recording is enabled but the service is not elevated.
    #[serde(default)]
    pub requires_elevation: bool,
    #[serde(default)]
    pub retention_days: i64,
    #[serde(default)]
    pub row_count: i64,
}

/// One flushed aggregate (one process on one path during one flush window) as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAccessRecord {
    pub ts_ms: i64,
    pub pid: u32,
    pub binary_id: Option<i64>,
    pub process_name: String,
    pub path: String,
    pub ops_mask: u8,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub event_count: u64,
}

/// File access of one app on one path, aggregated over a queried time window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryEntry {
    #[serde(default)]
    pub binary_id: Option<i64>,
    #[serde(default)]
    pub process_name: String,
    pub path: String,
    #[serde(default)]
    pub ops: Vec<String>,
    #[serde(default)]
    pub read_bytes: u64,
    #[serde(default)]
    pub write_bytes: u64,
    #[serde(default)]
    pub event_count: u64,
    #[serde(default)]
    pub first_seen_ms: i64,
    #[serde(default)]
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHistoryResponse {
    #[serde(default)]
    pub entries: Vec<FileHistoryEntry>,
}
