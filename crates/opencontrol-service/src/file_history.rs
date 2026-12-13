//! Opt-in background recorder that persists file access history to `events.db`.
//!
//! While enabled (and the service is elevated) a dedicated all-process ETW session aggregates
//! `FileIo` activity in memory; every [`FLUSH_INTERVAL`] the aggregates are written as rows,
//! attributed to an app, and rows past the retention window are pruned.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use opencontrol_collectors::{FileHistoryRecorder, FileTraceError};
use opencontrol_common::models::{
    FILE_OP_CREATE, FILE_OP_DELETE, FILE_OP_READ, FILE_OP_RENAME, FILE_OP_WRITE, FileActivityEntry,
    FileAccessRecord, FileHistoryConfig, LiveSnapshot,
};
use opencontrol_storage::Storage;
use tokio::sync::RwLock;

pub const CONFIG_FILE: &str = "file_history.json";
const TICK: Duration = Duration::from_secs(5);
const FLUSH_INTERVAL: Duration = Duration::from_secs(60);
const PRUNE_INTERVAL: Duration = Duration::from_secs(3600);
/// Bound on the remembered pid -> app map (processes that already exited stay attributable).
const MAX_PID_MAP: usize = 20_000;
const ONE_DAY_MS: i64 = 86_400_000;

pub fn load_config(data_dir: &std::path::Path) -> FileHistoryConfig {
    std::fs::read_to_string(data_dir.join(CONFIG_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn clamp_retention_days(days: i64) -> i64 {
    days.clamp(1, 365)
}

/// Only real filesystem paths are worth keeping (`C:\...`); device, pipe and unresolved
/// kernel names are noise.
fn is_drive_path(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn ops_mask(ops: &[String]) -> u8 {
    ops.iter().fold(0u8, |m, o| {
        m | match o.as_str() {
            "create" => FILE_OP_CREATE,
            "read" => FILE_OP_READ,
            "write" => FILE_OP_WRITE,
            "delete" => FILE_OP_DELETE,
            "rename" => FILE_OP_RENAME,
            _ => 0,
        }
    })
}

/// Turns drained ETW rows into storable records, attributing each pid through `pid_map`.
pub fn to_records(
    rows: Vec<FileActivityEntry>,
    ts_ms: i64,
    pid_map: &HashMap<u32, (Option<i64>, String)>,
) -> Vec<FileAccessRecord> {
    rows.into_iter()
        .filter(|r| is_drive_path(&r.path))
        .map(|r| {
            let (binary_id, name) = pid_map
                .get(&r.pid)
                .cloned()
                .unwrap_or((None, "(exited)".to_string()));
            FileAccessRecord {
                ts_ms,
                pid: r.pid,
                binary_id,
                process_name: name,
                path: r.path,
                ops_mask: ops_mask(&r.ops),
                read_bytes: r.read_bytes,
                write_bytes: r.write_bytes,
                event_count: r.event_count,
            }
        })
        .collect()
}

async fn flush(
    recorder: &Arc<FileHistoryRecorder>,
    storage: &Storage,
    pid_map: &HashMap<u32, (Option<i64>, String)>,
) {
    let Some((rows, dropped)) = recorder.drain() else {
        return;
    };
    if dropped > 0 {
        tracing::warn!(dropped, "file history recorder hit its row cap during a flush window");
    }
    let records = to_records(rows, Utc::now().timestamp_millis(), pid_map);
    if records.is_empty() {
        return;
    }
    let storage = storage.clone();
    match tokio::task::spawn_blocking(move || storage.insert_file_access_batch(&records)).await {
        Ok(Ok(n)) => tracing::debug!(rows = n, "flushed file access history"),
        Ok(Err(e)) => tracing::warn!(error = %e, "failed to store file access history"),
        Err(e) => tracing::warn!(error = %e, "file history flush task failed"),
    }
}

/// Runs for the lifetime of the service; reacts to the setting changing at any time.
pub async fn run(
    config: Arc<RwLock<FileHistoryConfig>>,
    recorder: Arc<FileHistoryRecorder>,
    storage: Storage,
    latest_snapshot: Arc<RwLock<Option<LiveSnapshot>>>,
) {
    let own_pid = std::process::id();
    let mut pid_map: HashMap<u32, (Option<i64>, String)> = HashMap::new();
    let mut since_flush = Duration::ZERO;
    let mut since_prune = PRUNE_INTERVAL; // prune once soon after start
    let mut warned_elevation = false;
    let mut tick = tokio::time::interval(TICK);

    loop {
        tick.tick().await;
        let cfg = config.read().await.clone();

        if cfg.enabled {
            if let Some(snap) = latest_snapshot.read().await.as_ref() {
                if pid_map.len() > MAX_PID_MAP {
                    pid_map.clear();
                }
                for p in &snap.processes {
                    pid_map.insert(p.pid, (Some(p.binary_id), p.name.clone()));
                }
            }
            if !recorder.is_active() {
                let rec = recorder.clone();
                let started = tokio::task::spawn_blocking(move || rec.start(&[own_pid])).await;
                match started {
                    Ok(Ok(())) => {
                        tracing::info!("file access history recording started");
                        since_flush = Duration::ZERO;
                    }
                    Ok(Err(FileTraceError::NeedsElevation)) => {
                        if !warned_elevation {
                            tracing::warn!(
                                "file access history is enabled but the service is not elevated"
                            );
                            warned_elevation = true;
                        }
                    }
                    Ok(Err(e)) => tracing::warn!(error = ?e, "could not start file history recorder"),
                    Err(e) => tracing::warn!(error = %e, "file history start task failed"),
                }
            }
            since_flush += TICK;
            if recorder.is_active() && since_flush >= FLUSH_INTERVAL {
                since_flush = Duration::ZERO;
                flush(&recorder, &storage, &pid_map).await;
            }
        } else if recorder.is_active() {
            // Setting turned off: keep what was captured, then stop the trace.
            flush(&recorder, &storage, &pid_map).await;
            let rec = recorder.clone();
            let _ = tokio::task::spawn_blocking(move || rec.stop()).await;
            tracing::info!("file access history recording stopped");
            warned_elevation = false;
        } else {
            warned_elevation = false;
        }

        since_prune += TICK;
        if since_prune >= PRUNE_INTERVAL {
            since_prune = Duration::ZERO;
            let cutoff = Utc::now().timestamp_millis()
                - clamp_retention_days(cfg.retention_days) * ONE_DAY_MS;
            let storage = storage.clone();
            let _ = tokio::task::spawn_blocking(move || storage.prune_file_history(cutoff)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32, path: &str, ops: &[&str]) -> FileActivityEntry {
        FileActivityEntry {
            pid,
            path: path.to_string(),
            ops: ops.iter().map(|s| s.to_string()).collect(),
            read_bytes: 10,
            write_bytes: 20,
            event_count: 3,
            last_seen_ms: 1,
        }
    }

    #[test]
    fn records_keep_only_drive_paths_and_attribute_pids() {
        let mut map = HashMap::new();
        map.insert(10, (Some(5), "app.exe".to_string()));
        let recs = to_records(
            vec![
                row(10, r"C:\Users\me\a.txt", &["read", "write"]),
                row(10, r"\Device\NamedPipe\x", &["read"]),
                row(99, r"D:\b.bin", &["delete"]),
            ],
            1234,
            &map,
        );
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].binary_id, Some(5));
        assert_eq!(recs[0].process_name, "app.exe");
        assert_eq!(recs[0].ops_mask, FILE_OP_READ | FILE_OP_WRITE);
        assert_eq!(recs[0].ts_ms, 1234);
        assert_eq!((recs[1].binary_id, recs[1].process_name.as_str()), (None, "(exited)"));
        assert_eq!(recs[1].ops_mask, FILE_OP_DELETE);
    }

    #[test]
    fn retention_days_are_clamped() {
        assert_eq!(clamp_retention_days(0), 1);
        assert_eq!(clamp_retention_days(-5), 1);
        assert_eq!(clamp_retention_days(30), 30);
        assert_eq!(clamp_retention_days(10_000), 365);
    }

    #[test]
    fn config_defaults_to_disabled_and_tolerates_old_json() {
        let dir = std::env::temp_dir().join(format!("oc_fh_cfg_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!load_config(&dir).enabled);
        std::fs::write(dir.join(CONFIG_FILE), r#"{"enabled":true}"#).unwrap();
        let cfg = load_config(&dir);
        assert!(cfg.enabled);
        assert_eq!(cfg.retention_days, 7);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
