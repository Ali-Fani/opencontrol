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
use tokio::sync::{Mutex, RwLock};

pub const CONFIG_FILE: &str = "file_history.json";
/// The collector publishes a process snapshot every second; following it at the same pace keeps
/// short-lived processes attributable (anything that lives a few seconds is still seen).
const TICK: Duration = Duration::from_secs(1);
/// How often captured activity is written out, so what just happened is visible within seconds.
const FLUSH_INTERVAL: Duration = Duration::from_secs(10);
const PRUNE_INTERVAL: Duration = Duration::from_secs(3600);
/// Bound on the remembered pid -> app map (processes that already exited stay attributable).
const MAX_PID_MAP: usize = 20_000;
const ONE_DAY_MS: i64 = 86_400_000;

/// Upper bound on records kept for retry after a failed write (older ones are dropped first).
const MAX_PENDING_RECORDS: usize = 100_000;

/// Records drained from the recorder but not yet committed. The lock also serializes a flush
/// against "clear history", so a clear can never be undone by an in-flight or retried flush.
pub type HistoryGate = Arc<Mutex<Vec<FileAccessRecord>>>;

pub fn new_gate() -> HistoryGate {
    Arc::new(Mutex::new(Vec::new()))
}

/// Deletes the stored history and everything captured but not yet written.
pub async fn clear_all(
    gate: &HistoryGate,
    recorder: &FileHistoryRecorder,
    storage: &Storage,
) -> Result<(), String> {
    let mut pending = gate.lock().await;
    recorder.discard_pending();
    pending.clear();
    let storage = storage.clone();
    tokio::task::spawn_blocking(move || storage.clear_file_history())
        .await
        .map_err(|e| e.to_string())?
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn load_config(data_dir: &std::path::Path) -> FileHistoryConfig {
    std::fs::read_to_string(data_dir.join(CONFIG_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Rows are stamped with their bucket's start, so a bucket overlaps `[from, ..]` when it starts
/// less than one bucket before `from`. `from <= 0` means "from the beginning" and is untouched.
pub fn history_query_from(from_ms: i64) -> i64 {
    if from_ms <= 0 {
        from_ms
    } else {
        from_ms.saturating_sub(opencontrol_common::FILE_HISTORY_BUCKET_MS - 1)
    }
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
                // Event-time bucket when the recorder supplied one, else the flush time.
                ts_ms: if r.bucket_start_ms > 0 { r.bucket_start_ms } else { ts_ms },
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
    gate: &HistoryGate,
) {
    // Held for the whole flush so "clear history" cannot interleave with it.
    let mut pending = gate.lock().await;
    if let Some((rows, dropped)) = recorder.drain() {
        if dropped > 0 {
            tracing::warn!(dropped, "file history recorder hit its row cap during a flush window");
        }
        pending.extend(to_records(rows, Utc::now().timestamp_millis(), pid_map));
    }
    if pending.is_empty() {
        return;
    }
    // The insert is one transaction, so a failure commits nothing: keep the batch and retry it
    // on the next flush instead of losing rows the recorder already handed over.
    let batch = std::mem::take(&mut *pending);
    let for_insert = batch.clone();
    let storage = storage.clone();
    match tokio::task::spawn_blocking(move || storage.insert_file_access_batch(&for_insert)).await {
        Ok(Ok(n)) => tracing::debug!(rows = n, "flushed file access history"),
        outcome => {
            match outcome {
                Ok(Err(e)) => tracing::warn!(error = %e, "failed to store file access history; will retry"),
                Err(e) => tracing::warn!(error = %e, "file history flush task failed; will retry"),
                Ok(Ok(_)) => unreachable!(),
            }
            *pending = batch;
            if pending.len() > MAX_PENDING_RECORDS {
                let excess = pending.len() - MAX_PENDING_RECORDS;
                pending.drain(..excess);
                tracing::warn!(dropped = excess, "file history retry buffer is full; dropped oldest rows");
            }
        }
    }
}

type PidMap = HashMap<u32, (Option<i64>, String)>;

/// Writes out everything the recorder still holds, then drops its session.
async fn save_and_stop(
    recorder: &Arc<FileHistoryRecorder>,
    storage: &Storage,
    pid_map: &PidMap,
    gate: &HistoryGate,
) {
    flush(recorder, storage, pid_map, gate).await;
    let rec = recorder.clone();
    let _ = tokio::task::spawn_blocking(move || rec.stop()).await;
}

/// Remembers which app each live pid belongs to (exited pids stay until the map is trimmed, so
/// activity captured just before a process ended can still be attributed).
fn remember_processes<'a>(
    pid_map: &mut PidMap,
    processes: impl IntoIterator<Item = (u32, i64, &'a str)>,
) {
    if pid_map.len() > MAX_PID_MAP {
        pid_map.clear();
    }
    for (pid, binary_id, name) in processes {
        pid_map.insert(pid, (Some(binary_id), name.to_string()));
    }
}

/// Runs for the lifetime of the service; reacts to the setting changing at any time.
pub async fn run(
    config: Arc<RwLock<FileHistoryConfig>>,
    recorder: Arc<FileHistoryRecorder>,
    storage: Storage,
    latest_snapshot: Arc<RwLock<Option<LiveSnapshot>>>,
    gate: HistoryGate,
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
                remember_processes(
                    &mut pid_map,
                    snap.processes.iter().map(|p| (p.pid, p.binary_id, p.name.as_str())),
                );
            }
            if !recorder.is_active() {
                // A trace that died on its own may still hold captured rows: save them first.
                flush(&recorder, &storage, &pid_map, &gate).await;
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
                flush(&recorder, &storage, &pid_map, &gate).await;
            }
        } else if recorder.has_session() {
            // Setting turned off: keep what was captured (also from a trace that already died),
            // then release the session.
            save_and_stop(&recorder, &storage, &pid_map, &gate).await;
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
            bucket_start_ms: 0,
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

    fn rec(path: &str) -> FileAccessRecord {
        FileAccessRecord {
            ts_ms: 1_000,
            pid: 7,
            binary_id: None,
            process_name: "x.exe".into(),
            path: path.into(),
            ops_mask: FILE_OP_WRITE,
            read_bytes: 0,
            write_bytes: 1,
            event_count: 1,
        }
    }

    fn temp_storage(tag: &str) -> (Storage, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("oc_fh_svc_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        (Storage::open_in_dir(&dir).expect("open storage"), dir)
    }

    #[tokio::test]
    async fn flush_writes_pending_records_and_empties_the_buffer() {
        let (storage, dir) = temp_storage("flush");
        let gate = new_gate();
        gate.lock().await.push(rec(r"C:\a.txt"));
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcFlush"));
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert!(gate.lock().await.is_empty());
        assert_eq!(storage.file_history_row_count().unwrap(), 1);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn clear_discards_pending_records_so_a_later_flush_cannot_restore_them() {
        let (storage, dir) = temp_storage("clear");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcClear"));
        gate.lock().await.push(rec(r"C:\old.txt"));
        storage.insert_file_access_batch(&[rec(r"C:\stored.txt")]).unwrap();

        clear_all(&gate, recorder.as_ref(), &storage).await.unwrap();
        assert_eq!(storage.file_history_row_count().unwrap(), 0);
        assert!(gate.lock().await.is_empty());

        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(storage.file_history_row_count().unwrap(), 0, "nothing came back");
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ---- event-time buckets ---------------------------------------------------------------

    fn bucket_row(pid: u32, path: &str, bucket: i64) -> FileActivityEntry {
        FileActivityEntry {
            bucket_start_ms: bucket,
            last_seen_ms: bucket + 3,
            ..row(pid, path, &["write"])
        }
    }

    #[test]
    fn records_are_stamped_with_their_event_bucket_not_the_flush_time() {
        let flush_at = 9_999_000;
        let recs = to_records(
            vec![
                bucket_row(1, r"C:\a.txt", 120_000),
                bucket_row(1, r"C:\a.txt", 130_000),
                row(1, r"C:\old_style.txt", &["read"]), // no bucket: falls back to the flush time
            ],
            flush_at,
            &HashMap::new(),
        );
        let ts: Vec<i64> = recs.iter().map(|r| r.ts_ms).collect();
        assert_eq!(ts, vec![120_000, 130_000, flush_at]);
    }

    #[test]
    fn history_query_window_reaches_back_one_bucket_minus_a_millisecond() {
        use opencontrol_common::FILE_HISTORY_BUCKET_MS as B;
        assert_eq!(history_query_from(1_000_000), 1_000_000 - (B - 1));
        assert_eq!(history_query_from(0), 0, "'from the beginning' stays open");
        assert_eq!(history_query_from(-5), -5);
        assert_eq!(history_query_from(1), 1 - (B - 1));
        assert_eq!(history_query_from(i64::MAX), i64::MAX - (B - 1));
    }

    /// Which activity does the "what was it doing at T" query return, end to end?
    #[test]
    fn selected_moment_query_returns_only_buckets_that_overlap_it() {
        use opencontrol_common::FILE_HISTORY_BUCKET_MS as B;
        let (storage, dir) = temp_storage("moment");
        let t0 = 1_700_000_000_000; // a bucket boundary
        assert_eq!(t0 % B, 0);
        let mk = |bucket: i64, path: &str| FileAccessRecord { ts_ms: bucket, ..rec(path) };
        storage
            .insert_file_access_batch(&[
                mk(t0 - 3 * B, r"C:\long_before.txt"),
                mk(t0 - B, r"C:\just_before.txt"),
                mk(t0, r"C:\b0.txt"),
                mk(t0 + B, r"C:\b1.txt"),
                mk(t0 + 2 * B, r"C:\b2.txt"),
                mk(t0 + 3 * B, r"C:\b3.txt"),
                mk(t0 + 6 * B, r"C:\long_after.txt"),
            ])
            .unwrap();
        let into = B * 2 / 5; // a window edge that falls inside a bucket
        let query = |from: i64, to: i64| -> Vec<String> {
            let mut p: Vec<String> = storage
                .query_file_history(None, history_query_from(from), to, None, 100)
                .unwrap()
                .into_iter()
                .map(|e| e.path)
                .collect();
            p.sort();
            p
        };

        // The window starts part-way into bucket b0 and ends part-way into b2: b0, b1, b2 overlap it.
        // (b0 starts before `from`, which is why the query has to reach back a bucket.)
        assert_eq!(
            query(t0 + into, t0 + 2 * B + into),
            vec![r"C:\b0.txt", r"C:\b1.txt", r"C:\b2.txt"]
        );
        // A window that starts exactly where b0 ends does not include b0.
        assert_eq!(query(t0 + B, t0 + 2 * B), vec![r"C:\b1.txt", r"C:\b2.txt"]);
        // One millisecond earlier it does (b0's last millisecond is inside the window).
        assert_eq!(
            query(t0 + B - 1, t0 + 2 * B),
            vec![r"C:\b0.txt", r"C:\b1.txt", r"C:\b2.txt"]
        );
        // A bucket that starts exactly at the window's end overlaps it by one millisecond.
        assert_eq!(query(t0 + into, t0 + 2 * B), vec![r"C:\b0.txt", r"C:\b1.txt", r"C:\b2.txt"]);
        // "All time" is unaffected by the widening.
        assert_eq!(query(0, i64::MAX).len(), 7);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ---- flush: persistence, retry, dead traces -------------------------------------------

    /// events.db is renamed away to make inserts fail, and back to make them succeed again.
    fn break_history_table(dir: &std::path::Path) {
        let c = rusqlite::Connection::open(dir.join("events.db")).unwrap();
        c.execute_batch("ALTER TABLE file_access_history RENAME TO fah_hidden;").unwrap();
    }

    fn repair_history_table(dir: &std::path::Path) {
        let c = rusqlite::Connection::open(dir.join("events.db")).unwrap();
        c.execute_batch("ALTER TABLE fah_hidden RENAME TO file_access_history;").unwrap();
    }

    #[tokio::test]
    async fn rows_drained_from_the_recorder_are_stored_with_their_buckets() {
        let (storage, dir) = temp_storage("drain_store");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcStore"));
        recorder.install_detached_session(&[
            bucket_row(10, r"C:\x\a.txt", 50_000),
            bucket_row(10, r"C:\x\a.txt", 60_000),
            bucket_row(10, r"\Device\NamedPipe\noise", 60_000),
        ]);
        let mut map = HashMap::new();
        map.insert(10, (Some(5), "app.exe".to_string()));
        flush(&recorder, &storage, &map, &gate).await;
        let rows = storage.query_file_history(Some(5), 0, i64::MAX, None, 100).unwrap();
        assert_eq!(rows.len(), 1, "same app + path aggregate");
        assert_eq!((rows[0].first_seen_ms, rows[0].last_seen_ms), (50_000, 60_000));
        assert_eq!(rows[0].event_count, 6, "two buckets x 3 events each");
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_failed_insert_keeps_the_rows_and_a_later_flush_stores_them_once() {
        let (storage, dir) = temp_storage("retry");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcRetry"));
        recorder.install_detached_session(&[bucket_row(1, r"C:\keep\me.txt", 70_000)]);

        break_history_table(&dir);
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(gate.lock().await.len(), 1, "the row survives a failed write");
        assert!(recorder.drain().is_some_and(|(r, _)| r.is_empty()), "recorder already handed it over");

        flush(&recorder, &storage, &HashMap::new(), &gate).await; // still broken
        assert_eq!(gate.lock().await.len(), 1, "no duplicates while retrying");

        repair_history_table(&dir);
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert!(gate.lock().await.is_empty());
        let rows = storage.query_file_history(None, 0, i64::MAX, None, 100).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event_count, 3, "stored exactly once (one row of 3 events)");

        flush(&recorder, &storage, &HashMap::new(), &gate).await; // nothing left to write
        assert_eq!(storage.file_history_row_count().unwrap(), 1);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_retry_buffer_is_bounded_and_drops_the_oldest_rows() {
        let (storage, dir) = temp_storage("retry_cap");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcCap"));
        {
            let mut g = gate.lock().await;
            for i in 0..(MAX_PENDING_RECORDS + 50) {
                g.push(rec(&format!(r"C:\f{i}.txt")));
            }
        }
        break_history_table(&dir);
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        let g = gate.lock().await;
        assert_eq!(g.len(), MAX_PENDING_RECORDS);
        assert_eq!(g[0].path, r"C:\f50.txt", "the 50 oldest were dropped");
        drop(g);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn rows_of_a_trace_that_died_are_still_saved() {
        let (storage, dir) = temp_storage("dead_flush");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcDead"));
        recorder.install_detached_session(&[bucket_row(1, r"C:\last\words.txt", 80_000)]);
        recorder.simulate_worker_exit();
        assert!(!recorder.is_active());
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(storage.file_history_row_count().unwrap(), 1);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn clear_also_drops_rows_still_inside_the_recorder() {
        let (storage, dir) = temp_storage("clear_recorder");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcClr2"));
        recorder.install_detached_session(&[bucket_row(1, r"C:\buffered.txt", 90_000)]);
        clear_all(&gate, recorder.as_ref(), &storage).await.unwrap();
        flush(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(storage.file_history_row_count().unwrap(), 0, "buffered pre-clear rows did not come back");
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ---- pid -> app attribution ------------------------------------------------------------

    #[test]
    fn exited_processes_stay_attributable_until_the_map_is_trimmed() {
        let mut map = PidMap::new();
        remember_processes(&mut map, [(10, 1, "a.exe"), (11, 2, "b.exe")]);
        // pid 10 is gone from the next snapshot, but activity captured just before it ended
        // must still be credited to it.
        remember_processes(&mut map, [(11, 2, "b.exe"), (12, 3, "c.exe")]);
        let recs = to_records(vec![row(10, r"C:\x.txt", &["read"])], 1, &map);
        assert_eq!((recs[0].binary_id, recs[0].process_name.as_str()), (Some(1), "a.exe"));
        // A pid that was never seen is the only unattributed case.
        let recs = to_records(vec![row(99, r"C:\y.txt", &["read"])], 1, &map);
        assert_eq!((recs[0].binary_id, recs[0].process_name.as_str()), (None, "(exited)"));
    }

    #[test]
    fn a_reused_pid_is_attributed_to_its_latest_owner() {
        let mut map = PidMap::new();
        remember_processes(&mut map, [(10, 1, "old.exe")]);
        remember_processes(&mut map, [(10, 5, "new.exe")]);
        assert_eq!(map[&10], (Some(5), "new.exe".to_string()));
    }

    #[test]
    fn the_pid_map_is_trimmed_when_it_grows_too_large() {
        let mut map = PidMap::new();
        let many: Vec<(u32, i64, &str)> =
            (0..(MAX_PID_MAP as u32 + 5)).map(|p| (p, 1, "x.exe")).collect();
        remember_processes(&mut map, many.iter().copied());
        assert!(map.len() > MAX_PID_MAP);
        remember_processes(&mut map, [(1_000_000, 2, "fresh.exe")]);
        assert_eq!(map.len(), 1, "trimmed, then only the live process is known");
    }

    // ---- turning history off while a trace is dead ---------------------------------------

    #[tokio::test]
    async fn disabling_history_saves_and_clears_a_session_whose_trace_already_died() {
        let (storage, dir) = temp_storage("disable_dead");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcOff"));
        recorder.install_detached_session(&[bucket_row(1, r"C:\left\behind.txt", 95_000)]);
        recorder.simulate_worker_exit();
        assert!(!recorder.is_active(), "worker is gone, so the trace is not active");
        assert!(recorder.has_session(), "but the retained rows are still there");

        save_and_stop(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(storage.file_history_row_count().unwrap(), 1, "rows were written before stopping");
        assert!(!recorder.has_session(), "the dead session was released");
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn disabling_history_with_nothing_running_is_a_no_op() {
        let (storage, dir) = temp_storage("disable_idle");
        let gate = new_gate();
        let recorder = Arc::new(FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestSvcIdle"));
        assert!(!recorder.has_session());
        save_and_stop(&recorder, &storage, &HashMap::new(), &gate).await;
        assert_eq!(storage.file_history_row_count().unwrap(), 0);
        drop(storage);
        let _ = std::fs::remove_dir_all(dir);
    }
}
