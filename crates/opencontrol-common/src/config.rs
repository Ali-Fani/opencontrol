use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub data_dir: PathBuf,
    pub bind_addr: String,
    pub sample_interval_ms: u64,
    pub retention: RetentionConfig,
    pub modules: Vec<MonitorModuleConfig>,
    #[serde(default)]
    pub per_device_metrics: bool,
    /// Per-app history older than this many minutes is moved into compressed chunks
    /// (`0` turns compression off). See `opencontrol-storage`'s archive module.
    #[serde(default = "default_archive_after_minutes")]
    pub archive_after_minutes: i64,
}

fn default_archive_after_minutes() -> i64 {
    120
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionConfig {
    pub raw_1s_hours: i64,
    pub rollup_10s_days: i64,
    pub rollup_1m_days: i64,
    pub rollup_5m_days: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorModuleConfig {
    pub kind: String,
    pub enabled: bool,
    pub order: u32,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            raw_1s_hours: 24,
            rollup_10s_days: 7,
            rollup_1m_days: 30,
            rollup_5m_days: 365,
        }
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AppConfig {
    pub fn new(_dev_mode: bool) -> Self {
        let data_dir = std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .map(|p| p.join("OpenControl"))
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\OpenControl"));

        Self {
            data_dir,
            bind_addr: "127.0.0.1:47621".to_string(),
            sample_interval_ms: 1000,
            retention: RetentionConfig::default(),
            modules: vec![
                MonitorModuleConfig { kind: "cpu".into(), enabled: true, order: 0 },
                MonitorModuleConfig { kind: "memory".into(), enabled: true, order: 1 },
                MonitorModuleConfig { kind: "disk".into(), enabled: true, order: 2 },
                MonitorModuleConfig { kind: "network".into(), enabled: true, order: 3 },
                MonitorModuleConfig { kind: "gpu".into(), enabled: true, order: 4 },
                MonitorModuleConfig { kind: "processes".into(), enabled: true, order: 5 },
                MonitorModuleConfig { kind: "temperature".into(), enabled: false, order: 6 },
                MonitorModuleConfig { kind: "battery".into(), enabled: false, order: 7 },
            ],
            per_device_metrics: false,
            archive_after_minutes: default_archive_after_minutes(),
        }
    }
}
