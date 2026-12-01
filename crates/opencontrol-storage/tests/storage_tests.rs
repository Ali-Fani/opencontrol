use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use opencontrol_common::config::{AppConfig, RetentionConfig};
use opencontrol_common::models::{
    AppMetricSample, BinaryUpsertOutcome, DiskSample, EventType, NetIfSample, SecurityEvent,
    Severity, SortMetric, SystemSample,
};
use opencontrol_storage::Storage;
use rusqlite::Connection;

static TEST_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "opencontrol_storage_test_{prefix}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn make_config(dir: &TempDirGuard) -> AppConfig {
    let mut cfg = AppConfig::new(true);
    cfg.data_dir = dir.path().clone();
    cfg
}

#[test]
fn test_open_and_wal_pragmas() {
    let dir = TempDirGuard::new("wal");
    let cfg = make_config(&dir);
    let storage = Storage::open(&cfg).expect("open storage");

    for db_name in ["metadata.db", "metrics.db", "events.db"] {
        let db_path = dir.path().join(db_name);
        assert!(db_path.exists(), "{db_name} should exist");

        let conn = Connection::open(&db_path).expect("open secondary read conn");
        let journal_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .expect("query journal_mode");
        assert_eq!(journal_mode.to_lowercase(), "wal");

        let locking_mode: String = conn
            .query_row("PRAGMA locking_mode;", [], |r| r.get(0))
            .expect("query locking_mode");
        assert_ne!(locking_mode.to_lowercase(), "exclusive");
    }

    assert_eq!(storage.get_stats().expect("stats"), (0, 0, 0, 0));
}

#[test]
fn test_upsert_binary_outcomes_and_list() {
    let dir = TempDirGuard::new("binaries");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (id1, out1) = storage
        .upsert_binary(
            r"C:\Windows\System32\notepad.exe",
            "notepad.exe",
            Some("aaa111"),
            Some(204_800),
            Some("Microsoft Corporation"),
            Some("Notepad"),
            Some("10.0.1"),
            Some("Microsoft Windows"),
            true,
            1_000,
        )
        .expect("first upsert");
    assert_eq!(out1, BinaryUpsertOutcome::FirstSeen);

    let (id2, out2) = storage
        .upsert_binary(
            r"C:\Windows\System32\notepad.exe",
            "notepad.exe",
            Some("aaa111"),
            Some(204_800),
            Some("Microsoft Corporation"),
            Some("Notepad"),
            Some("10.0.1"),
            Some("Microsoft Windows"),
            true,
            2_000,
        )
        .expect("second upsert");
    assert_eq!(id1, id2);
    assert_eq!(out2, BinaryUpsertOutcome::Existing);

    let (id3, out3) = storage
        .upsert_binary(
            r"C:\Windows\System32\notepad.exe",
            "notepad.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            3_000,
        )
        .expect("upsert with none hash");
    assert_eq!(id1, id3);
    assert_eq!(out3, BinaryUpsertOutcome::Existing);

    let (id4, out4) = storage
        .upsert_binary(
            r"C:\Windows\System32\notepad.exe",
            "notepad.exe",
            Some("bbb222"),
            Some(205_000),
            None,
            None,
            None,
            None,
            true,
            4_000,
        )
        .expect("hash changed upsert");
    assert_eq!(id1, id4);
    assert_eq!(out4, BinaryUpsertOutcome::HashChanged);

    let (unsigned_id, unsigned_out) = storage
        .upsert_binary(
            r"C:\Temp\unknown.exe",
            "unknown.exe",
            Some("ccc333"),
            Some(1024),
            None,
            None,
            None,
            None,
            false,
            5_000,
        )
        .expect("unsigned upsert");
    assert_eq!(unsigned_out, BinaryUpsertOutcome::FirstSeen);

    let all = storage.list_binaries(None, false, 10).expect("list all");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, unsigned_id);

    let unsigned = storage
        .list_binaries(None, true, 10)
        .expect("list unsigned");
    assert_eq!(unsigned.len(), 1);
    assert_eq!(unsigned[0].name, "unknown.exe");

    let searched = storage
        .list_binaries(Some("notepad"), false, 10)
        .expect("search notepad");
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].sha256.as_deref(), Some("bbb222"));
    assert_eq!(searched[0].first_seen_ms, 1_000);
    assert_eq!(searched[0].last_seen_ms, 4_000);
}

#[test]
fn test_system_history_downsampling_and_rollup_fallback() {
    let dir = TempDirGuard::new("sys_history");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let base_ts = 1_700_000_000_000_i64;
    for i in 0..100 {
        storage
            .insert_system_sample(&SystemSample {
                ts_ms: base_ts + i * 1_000,
                cpu_pct: i as f32,
                mem_used_bytes: 4_000_000_000,
                mem_total_bytes: 16_000_000_000,
                disk_read_bps: 1000,
                disk_write_bps: 2000,
                net_rx_bps: 3000,
                net_tx_bps: 4000,
                gpu_pct: Some(12.5),
                temp_cpu_c: Some(55.0),
                temp_gpu_c: None,
                process_count: 150,
            })
            .expect("insert system sample");
    }

    let downsampled = storage
        .query_system_history(base_ts, base_ts + 99_000, 20)
        .expect("query downsampled");
    assert_eq!(downsampled.len(), 20);
    assert_eq!(downsampled.first().unwrap().ts_ms, base_ts);
    assert_eq!(downsampled.last().unwrap().ts_ms, base_ts + 99_000);

    // Span > 1h should fall back to 1s when 10s rollup is empty
    let fallback = storage
        .query_system_history(base_ts, base_ts + 7_200_000, 0)
        .expect("query fallback");
    assert_eq!(fallback.len(), 100);

    // After rollup, > 1h span uses 10s table (100 samples -> 10 buckets of 10s)
    storage
        .run_rollup_and_prune(base_ts + 100_000, &RetentionConfig::default())
        .expect("rollup");
    let rolled = storage
        .query_system_history(base_ts, base_ts + 7_200_000, 0)
        .expect("query rolled");
    assert_eq!(rolled.len(), 10);
}

#[test]
fn test_app_samples_and_top_apps() {
    let dir = TempDirGuard::new("top_apps");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (bin_cpu, _) = storage
        .upsert_binary(
            r"C:\Apps\heavy_cpu.exe",
            "heavy_cpu.exe",
            Some("h1"),
            Some(100),
            Some("Acme"),
            None,
            None,
            Some("Acme Signer"),
            true,
            10_000,
        )
        .unwrap();

    let (bin_net, _) = storage
        .upsert_binary(
            r"C:\Apps\heavy_net.exe",
            "heavy_net.exe",
            Some("h2"),
            Some(200),
            None,
            None,
            None,
            None,
            false,
            10_000,
        )
        .unwrap();

    let samples = vec![
        AppMetricSample {
            ts_ms: 10_000,
            binary_id: bin_cpu,
            cpu_pct: 80.0,
            mem_bytes: 500_000_000,
            disk_read_bps: 100,
            disk_write_bps: 200,
            net_rx_bps: 50,
            net_tx_bps: 50,
            gpu_pct: None,
            instance_count: 2,
        },
        AppMetricSample {
            ts_ms: 11_000,
            binary_id: bin_cpu,
            cpu_pct: 60.0,
            mem_bytes: 700_000_000,
            disk_read_bps: 300,
            disk_write_bps: 400,
            net_rx_bps: 50,
            net_tx_bps: 50,
            gpu_pct: None,
            instance_count: 3,
        },
        AppMetricSample {
            ts_ms: 10_000,
            binary_id: bin_net,
            cpu_pct: 5.0,
            mem_bytes: 100_000_000,
            disk_read_bps: 10,
            disk_write_bps: 10,
            net_rx_bps: 50_000,
            net_tx_bps: 25_000,
            gpu_pct: None,
            instance_count: 1,
        },
    ];
    storage
        .insert_app_samples(&samples)
        .expect("insert app samples");

    let by_cpu = storage
        .query_top_apps(10_000, 12_000, SortMetric::Cpu, 10)
        .expect("top by cpu");
    assert_eq!(by_cpu.len(), 2);
    assert_eq!(by_cpu[0].binary_id, bin_cpu);
    assert_eq!(by_cpu[0].name, "heavy_cpu.exe");
    assert!(by_cpu[0].is_signed);
    assert_eq!(by_cpu[0].max_instance_count, 3);
    assert_eq!(by_cpu[0].total_disk_read_bytes, 400);

    let by_net = storage
        .query_top_apps(10_000, 12_000, SortMetric::Net, 10)
        .expect("top by net");
    assert_eq!(by_net[0].binary_id, bin_net);
    assert!(!by_net[0].is_signed);
    assert_eq!(by_net[0].total_net_rx_bytes, 50_000);
}

#[test]
fn test_events_detail_pins_and_stats() {
    let dir = TempDirGuard::new("events_pins");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (bin_id, _) = storage
        .upsert_binary(
            r"C:\Temp\tool.exe",
            "tool.exe",
            Some("abc"),
            None,
            None,
            None,
            None,
            None,
            false,
            1_000,
        )
        .unwrap();

    storage
        .insert_app_samples(&[AppMetricSample {
            ts_ms: 1_000,
            binary_id: bin_id,
            cpu_pct: 12.0,
            mem_bytes: 1_024,
            disk_read_bps: 0,
            disk_write_bps: 0,
            net_rx_bps: 0,
            net_tx_bps: 0,
            gpu_pct: None,
            instance_count: 1,
        }])
        .unwrap();

    let ev1 = SecurityEvent {
        id: 0,
        ts_ms: 1_500,
        event_type: EventType::UnsignedLaunch,
        binary_id: Some(bin_id),
        pid: Some(4242),
        parent_pid: Some(1000),
        severity: Severity::Warning,
        summary: "Unsigned binary launched".into(),
        details_json: "{}".into(),
    };
    let ev2 = SecurityEvent {
        id: 0,
        ts_ms: 2_500,
        event_type: EventType::ProcessStart,
        binary_id: Some(bin_id),
        pid: Some(4243),
        parent_pid: Some(1000),
        severity: Severity::Info,
        summary: "Process started".into(),
        details_json: "{}".into(),
    };
    let ev1_id = storage.insert_event(&ev1).expect("insert ev1");
    let ev2_id = storage.insert_event(&ev2).expect("insert ev2");
    assert!(ev2_id > ev1_id);

    let filtered = storage
        .query_events(
            Some(1_000),
            Some(2_000),
            Some(EventType::UnsignedLaunch),
            Some(bin_id),
            10,
        )
        .expect("query events");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, ev1_id);

    let detail = storage
        .get_binary_detail(bin_id)
        .expect("get detail")
        .expect("should exist");
    assert_eq!(detail.binary.id, bin_id);
    assert_eq!(detail.recent_events.len(), 2);
    assert_eq!(detail.recent_metrics.len(), 1);

    assert!(storage.get_binary_detail(999_999).unwrap().is_none());

    let pin1 = storage
        .insert_pin(1_500, "Spike", "Investigating CPU spike")
        .expect("insert pin1");
    let pin2 = storage
        .insert_pin(5_000, "Resolved", "Closed tab")
        .expect("insert pin2");
    assert!(pin2.id > pin1.id);

    let pins = storage
        .list_pins(Some(1_000), Some(3_000))
        .expect("list pins");
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].label, "Spike");

    let stats = storage.get_stats().expect("stats");
    assert_eq!(stats, (0, 1, 1, 2));
}

#[test]
fn test_rollup_and_prune_retention() {
    let dir = TempDirGuard::new("prune");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let now_ms = 10_000_000_000_i64;
    let old_ts = now_ms - 3 * 3_600_000; // 3 hours ago
    let recent_ts = now_ms - 60_000; // 1 minute ago

    for ts in [old_ts, recent_ts] {
        storage
            .insert_system_sample(&SystemSample {
                ts_ms: ts,
                cpu_pct: 25.0,
                mem_used_bytes: 1_000,
                mem_total_bytes: 2_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: None,
                temp_cpu_c: None,
                temp_gpu_c: None,
                process_count: 10,
            })
            .unwrap();
    }

    let retention = RetentionConfig {
        raw_1s_hours: 1,
        rollup_10s_days: 7,
        rollup_1m_days: 30,
        rollup_5m_days: 365,
    };

    storage
        .run_rollup_and_prune(now_ms, &retention)
        .expect("rollup and prune");

    let (sys_1s_rows, _, _, _) = storage.get_stats().unwrap();
    assert_eq!(sys_1s_rows, 1, "only recent 1s sample should remain");

    // Both old and recent should still be queryable via 10s/1m rollups
    let history = storage
        .query_system_history(old_ts - 60_000, now_ms, 0)
        .unwrap();
    assert_eq!(history.len(), 2);
}

#[test]
fn test_rules_upsert_list_and_delete() {
    let dir = TempDirGuard::new("rules_crud");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    storage
        .upsert_rule("chrome.exe", Some(r"C:\Apps\chrome.exe"), None, "priority:low", true)
        .unwrap();
    storage
        .upsert_rule("chrome.exe", Some(r"C:\Apps\chrome.exe"), None, "priority:high", true)
        .unwrap();
    storage
        .upsert_rule("chrome.exe", Some(r"C:\Apps\chrome.exe"), None, "disable", true)
        .unwrap();

    let rules = storage.list_rules(true).unwrap();
    assert_eq!(rules.len(), 2);
    assert!(rules.iter().any(|r| r.action == "priority:high"));
    assert!(rules.iter().any(|r| r.action == "disable"));

    let deleted = storage
        .delete_rule_by_path_and_kind(r"C:\Apps\chrome.exe", "priority:")
        .unwrap();
    assert_eq!(deleted, 1);
    assert_eq!(storage.list_rules(true).unwrap().len(), 1);
}

#[test]
fn test_metrics_db_forward_migration_from_v0_preserves_data_and_wal() {
    let dir = TempDirGuard::new("migration_v0");
    let metrics_path = dir.path().join("metrics.db");

    // Simulate a legacy v0 metrics.db (user_version = 0) with existing sys_metrics_1s data.
    {
        let conn = Connection::open(&metrics_path).expect("open legacy metrics.db");
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE sys_metrics_1s (
                 ts_ms INTEGER PRIMARY KEY,
                 cpu_pct REAL NOT NULL,
                 mem_used_bytes INTEGER NOT NULL,
                 mem_total_bytes INTEGER NOT NULL,
                 disk_read_bps INTEGER NOT NULL,
                 disk_write_bps INTEGER NOT NULL,
                 net_rx_bps INTEGER NOT NULL,
                 net_tx_bps INTEGER NOT NULL,
                 gpu_pct REAL,
                 temp_cpu_c REAL,
                 temp_gpu_c REAL,
                 process_count INTEGER NOT NULL
             );
             INSERT INTO sys_metrics_1s (
                 ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                 disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                 gpu_pct, temp_cpu_c, temp_gpu_c, process_count
             ) VALUES (1700000000000, 15.0, 1000, 2000, 10, 20, 30, 40, NULL, NULL, NULL, 42);",
        )
        .expect("seed v0 table");
    }

    let storage = Storage::open(&make_config(&dir)).expect("open storage with migration");
    let sys = storage
        .query_system_history(1_699_999_999_000, 1_700_000_001_000, 10)
        .expect("query migrated sys history");
    assert_eq!(sys.len(), 1);
    assert_eq!(sys[0].process_count, 42);

    let conn = Connection::open(&metrics_path).expect("reopen metrics.db");
    let user_version: i64 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .expect("query user_version");
    assert_eq!(user_version, 3);

    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .expect("query journal_mode");
    assert_eq!(journal_mode.to_lowercase(), "wal");
}

#[test]
fn test_disk_and_net_if_history_rollups_and_pruning() {
    let dir = TempDirGuard::new("per_device");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let base_ts = 1_700_000_000_000_i64;
    let mut disk_samples = Vec::new();
    let mut net_samples = Vec::new();
    for i in 0..30 {
        let ts = base_ts + i * 1_000;
        disk_samples.push(DiskSample {
            ts_ms: ts,
            disk_id: "C:".into(),
            label: "C:".into(),
            read_bps: 1000 + i as u64,
            write_bps: 2000 + i as u64,
            raid_group: None,
            is_raid_virtual: false,
        });
        disk_samples.push(DiskSample {
            ts_ms: ts,
            disk_id: "D:".into(),
            label: "D:".into(),
            read_bps: 500,
            write_bps: 250,
            raid_group: None,
            is_raid_virtual: false,
        });
        net_samples.push(NetIfSample {
            ts_ms: ts,
            if_id: "Wi-Fi".into(),
            label: "Wi-Fi".into(),
            rx_bps: 10_000,
            tx_bps: 5_000,
            parent_if_id: None,
            if_kind: None,
            description: None,
        });
        net_samples.push(NetIfSample {
            ts_ms: ts,
            if_id: "Ethernet".into(),
            label: "Ethernet".into(),
            rx_bps: 1_000,
            tx_bps: 500,
            parent_if_id: None,
            if_kind: None,
            description: None,
        });
    }

    storage.insert_disk_samples(&disk_samples).expect("insert disks");
    storage.insert_net_if_samples(&net_samples).expect("insert net ifs");

    // Filtered query for C: with downsampling
    let c_only = storage
        .query_disk_history(base_ts, base_ts + 29_000, Some("C:"), 10)
        .expect("query C: history");
    assert_eq!(c_only.len(), 10);
    assert!(c_only.iter().all(|s| s.disk_id == "C:"));

    // Unfiltered query returns both devices
    let all_ifs = storage
        .query_net_if_history(base_ts, base_ts + 29_000, None, 0)
        .expect("query all net ifs");
    assert_eq!(all_ifs.len(), 60);

    // Run rollup & prune with 1s retention = 0 hours so 1s rows are pruned,
    // while 10s rollup retains the 3 buckets per device.
    let now_ms = base_ts + 3_600_000;
    let retention = RetentionConfig {
        raw_1s_hours: 0,
        rollup_10s_days: 7,
        rollup_1m_days: 30,
        rollup_5m_days: 365,
    };
    storage
        .run_rollup_and_prune(now_ms, &retention)
        .expect("rollup and prune");

    // Span > 1h queries 10s rollup (30s -> 3 buckets of 10s per device)
    let rolled_c = storage
        .query_disk_history(base_ts, base_ts + 7_200_000, Some("C:"), 0)
        .expect("query rolled disk");
    assert_eq!(rolled_c.len(), 3);

    let rolled_wifi = storage
        .query_net_if_history(base_ts, base_ts + 7_200_000, Some("Wi-Fi"), 0)
        .expect("query rolled wifi");
    assert_eq!(rolled_wifi.len(), 3);

    // Insert a brand-new disk only in 1s and verify > 1h query still includes it via missing-device fallback
    storage
        .insert_disk_samples(&[DiskSample {
            ts_ms: base_ts + 3_700_000,
            disk_id: "raid:0+2".into(),
            label: "RAID (Disk 0 + Disk 2)".into(),
            read_bps: 42_000,
            write_bps: 8_000,
            raid_group: Some("RAID (Disk 0 + Disk 2)".into()),
            is_raid_virtual: true,
        }])
        .expect("insert raid virtual sample");

    let all_rolled_and_new = storage
        .query_disk_history(base_ts, base_ts + 7_200_000, None, 0)
        .expect("query all disks with missing-device fallback");
    let raid_rows: Vec<_> = all_rolled_and_new
        .iter()
        .filter(|s| s.disk_id == "raid:0+2")
        .collect();
    assert_eq!(raid_rows.len(), 1);
    assert!(raid_rows[0].is_raid_virtual);
    assert_eq!(
        raid_rows[0].raid_group.as_deref(),
        Some("RAID (Disk 0 + Disk 2)")
    );
}

#[test]
fn test_app_disk_and_net_attribution_rollups_and_sorting() {
    use opencontrol_common::models::{AppDiskMetricSample, AppNetMetricSample};

    let dir = TempDirGuard::new("app_device_attr");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (bin_a, _) = storage
        .upsert_binary(
            r"C:\app_a.exe",
            "app_a.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            1_000,
        )
        .unwrap();
    let (bin_b, _) = storage
        .upsert_binary(
            r"C:\app_b.exe",
            "app_b.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            1_000,
        )
        .unwrap();

    let base_ts = 1_700_000_000_000_i64;
    storage
        .insert_app_disk_samples(&[
            AppDiskMetricSample {
                ts_ms: base_ts,
                disk_id: "Disk 1".into(),
                binary_id: bin_a,
                read_bps: 100,
                write_bps: 200,
            },
            AppDiskMetricSample {
                ts_ms: base_ts,
                disk_id: "Disk 1".into(),
                binary_id: bin_b,
                read_bps: 5_000,
                write_bps: 1_000,
            },
            AppDiskMetricSample {
                ts_ms: base_ts,
                disk_id: "Disk 0".into(),
                binary_id: bin_a,
                read_bps: 99_000,
                write_bps: 0,
            },
        ])
        .unwrap();

    storage
        .insert_app_net_samples(&[
            AppNetMetricSample {
                ts_ms: base_ts,
                if_id: "Wi-Fi".into(),
                binary_id: bin_a,
                rx_bps: 300,
                tx_bps: 100,
            },
            AppNetMetricSample {
                ts_ms: base_ts,
                if_id: "Wi-Fi".into(),
                binary_id: bin_b,
                rx_bps: 10_000,
                tx_bps: 2_000,
            },
        ])
        .unwrap();

    let disk1_apps = storage
        .query_top_apps_for_disk(base_ts - 1_000, base_ts + 1_000, "Disk 1", 10)
        .unwrap();
    assert_eq!(disk1_apps.len(), 2);
    assert_eq!(disk1_apps[0].binary_id, bin_b);
    assert_eq!(disk1_apps[0].total_disk_read_bytes, 5_000);
    assert_eq!(disk1_apps[1].binary_id, bin_a);

    let wifi_apps = storage
        .query_top_apps_for_net_if(base_ts - 1_000, base_ts + 1_000, "Wi-Fi", 10)
        .unwrap();
    assert_eq!(wifi_apps.len(), 2);
    assert_eq!(wifi_apps[0].binary_id, bin_b);
    assert_eq!(wifi_apps[0].total_net_rx_bytes, 10_000);

    let retention = RetentionConfig {
        raw_1s_hours: 0,
        rollup_10s_days: 7,
        rollup_1m_days: 30,
        rollup_5m_days: 365,
    };
    storage
        .run_rollup_and_prune(base_ts + 3_600_000, &retention)
        .unwrap();

    let rolled_disk1 = storage
        .query_top_apps_for_disk(base_ts - 1_000, base_ts + 7_200_000, "Disk 1", 10)
        .unwrap();
    assert_eq!(rolled_disk1.len(), 2);
    assert_eq!(rolled_disk1[0].binary_id, bin_b);
}

#[test]
fn test_query_and_rollup_performance_budget() {
    use opencontrol_common::models::AppDiskMetricSample;
    use std::time::{Duration, Instant};

    let dir = TempDirGuard::new("perf_budget");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let mut bin_ids = Vec::with_capacity(10);
    for i in 0..10 {
        let (id, _) = storage
            .upsert_binary(
                &format!(r"C:\perf\app_{i}.exe"),
                &format!("app_{i}.exe"),
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                1_000,
            )
            .unwrap();
        bin_ids.push(id);
    }

    // 1,800 seconds (30 min): 1,800 sys rows, 18,000 app rows, 3,600 disk rows, 3,600 app_disk rows.
    let base_ts = 1_700_000_000_000_i64;
    let mut app_batch = Vec::with_capacity(18_000);
    let mut disk_batch = Vec::with_capacity(3_600);
    let mut app_disk_batch = Vec::with_capacity(3_600);
    for sec in 0..1_800_i64 {
        let ts = base_ts + sec * 1_000;
        storage
            .insert_system_sample(&SystemSample {
                ts_ms: ts,
                cpu_pct: 25.0,
                mem_used_bytes: 8_000_000_000,
                mem_total_bytes: 16_000_000_000,
                disk_read_bps: 1_000_000,
                disk_write_bps: 500_000,
                net_rx_bps: 100_000,
                net_tx_bps: 50_000,
                gpu_pct: Some(15.0),
                temp_cpu_c: None,
                temp_gpu_c: None,
                process_count: 100,
            })
            .unwrap();

        for (idx, &bin_id) in bin_ids.iter().enumerate() {
            app_batch.push(AppMetricSample {
                ts_ms: ts,
                binary_id: bin_id,
                cpu_pct: idx as f32,
                mem_bytes: (idx as u64 + 1) * 1_000_000,
                disk_read_bps: (idx as u64 + 1) * 10_000,
                disk_write_bps: (idx as u64 + 1) * 5_000,
                net_rx_bps: 1_000,
                net_tx_bps: 500,
                gpu_pct: None,
                instance_count: 1,
            });
        }

        for d in 0..2 {
            disk_batch.push(DiskSample {
                ts_ms: ts,
                disk_id: format!("Disk {d}"),
                label: format!("Disk {d}"),
                read_bps: 500_000,
                write_bps: 250_000,
                raid_group: None,
                is_raid_virtual: false,
            });
            app_disk_batch.push(AppDiskMetricSample {
                ts_ms: ts,
                disk_id: format!("Disk {d}"),
                binary_id: bin_ids[d],
                read_bps: 500_000,
                write_bps: 250_000,
            });
        }
    }
    storage.insert_app_samples(&app_batch).unwrap();
    storage.insert_disk_samples(&disk_batch).unwrap();
    storage.insert_app_disk_samples(&app_disk_batch).unwrap();

    let end_ts = base_ts + 1_799_000;
    let budget = Duration::from_millis(500);

    let t0 = Instant::now();
    let sys_hist = storage
        .query_system_history(base_ts, end_ts, 1200)
        .unwrap();
    let d_sys = t0.elapsed();
    assert!(!sys_hist.is_empty());

    let t1 = Instant::now();
    let moment_apps = storage
        .query_top_apps(end_ts - 500, end_ts + 500, SortMetric::Disk, 100)
        .unwrap();
    let d_moment = t1.elapsed();
    assert_eq!(moment_apps.len(), 10);

    let t2 = Instant::now();
    let window_apps = storage
        .query_top_apps(end_ts - 300_000, end_ts, SortMetric::Disk, 100)
        .unwrap();
    let d_window = t2.elapsed();
    assert_eq!(window_apps.len(), 10);

    let t3 = Instant::now();
    let disk_hist = storage
        .query_disk_history(base_ts, end_ts, Some("Disk 1"), 1200)
        .unwrap();
    let d_disk = t3.elapsed();
    assert!(!disk_hist.is_empty());

    let t4 = Instant::now();
    let disk_apps = storage
        .query_top_apps_for_disk(end_ts - 500, end_ts + 500, "Disk 1", 100)
        .unwrap();
    let d_disk_apps = t4.elapsed();
    assert_eq!(disk_apps.len(), 1);

    let retention = RetentionConfig::default();
    storage.run_rollup_and_prune(end_ts, &retention).unwrap();

    // Add 60s of new data and measure incremental rollup speed
    let mut new_apps = Vec::with_capacity(600);
    for sec in 1_800..1_860_i64 {
        let ts = base_ts + sec * 1_000;
        for &bin_id in &bin_ids {
            new_apps.push(AppMetricSample {
                ts_ms: ts,
                binary_id: bin_id,
                cpu_pct: 5.0,
                mem_bytes: 1_000_000,
                disk_read_bps: 10_000,
                disk_write_bps: 5_000,
                net_rx_bps: 1_000,
                net_tx_bps: 500,
                gpu_pct: None,
                instance_count: 1,
            });
        }
    }
    storage.insert_app_samples(&new_apps).unwrap();
    let t5 = Instant::now();
    storage
        .run_rollup_and_prune(base_ts + 1_859_000, &retention)
        .unwrap();
    let d_rollup = t5.elapsed();

    println!(
        "perf_budget: sys_30m={:?} top_apps_1s={:?} top_apps_5m={:?} disk_30m={:?} disk_apps_1s={:?} inc_rollup={:?}",
        d_sys, d_moment, d_window, d_disk, d_disk_apps, d_rollup
    );

    assert!(d_sys < budget, "sys_30m took {d_sys:?}");
    assert!(d_moment < budget, "top_apps_1s took {d_moment:?}");
    assert!(d_window < budget, "top_apps_5m took {d_window:?}");
    assert!(d_disk < budget, "disk_30m took {d_disk:?}");
    assert!(d_disk_apps < budget, "disk_apps_1s took {d_disk_apps:?}");
    assert!(d_rollup < budget, "inc_rollup took {d_rollup:?}");
}

#[test]
#[ignore = "heavy 470k-row stress benchmark; run with --ignored --nocapture"]
fn test_heavy_storage_query_and_rollup_stress() {
    use opencontrol_common::models::{AppDiskMetricSample, AppNetMetricSample, NetIfSample};
    use std::time::{Duration, Instant};

    let dir = TempDirGuard::new("heavy_stress");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let mut bin_ids = Vec::with_capacity(30);
    for i in 0..30 {
        let (id, _) = storage
            .upsert_binary(
                &format!(r"C:\stress\app_{i}.exe"),
                &format!("app_{i}.exe"),
                None,
                None,
                None,
                None,
                None,
                None,
                true,
                1_000,
            )
            .unwrap();
        bin_ids.push(id);
    }

    let base_ts = 1_700_000_000_000_i64;
    let total_secs = 10_000_i64;
    let mut app_batch = Vec::with_capacity(30_000);
    let mut disk_batch = Vec::with_capacity(4_000);
    let mut app_disk_batch = Vec::with_capacity(4_000);
    let mut net_batch = Vec::with_capacity(4_000);
    let mut app_net_batch = Vec::with_capacity(4_000);

    let seed_start = Instant::now();
    for sec in 0..total_secs {
        let ts = base_ts + sec * 1_000;
        storage
            .insert_system_sample(&SystemSample {
                ts_ms: ts,
                cpu_pct: 32.0,
                mem_used_bytes: 10_000_000_000,
                mem_total_bytes: 16_000_000_000,
                disk_read_bps: 2_000_000,
                disk_write_bps: 1_000_000,
                net_rx_bps: 500_000,
                net_tx_bps: 250_000,
                gpu_pct: Some(20.0),
                temp_cpu_c: None,
                temp_gpu_c: None,
                process_count: 150,
            })
            .unwrap();

        for (idx, &bin_id) in bin_ids.iter().enumerate() {
            app_batch.push(AppMetricSample {
                ts_ms: ts,
                binary_id: bin_id,
                cpu_pct: idx as f32,
                mem_bytes: (idx as u64 + 1) * 1_000_000,
                disk_read_bps: (idx as u64 + 1) * 10_000,
                disk_write_bps: (idx as u64 + 1) * 5_000,
                net_rx_bps: (idx as u64 + 1) * 2_000,
                net_tx_bps: (idx as u64 + 1) * 1_000,
                gpu_pct: None,
                instance_count: 1,
            });
        }
        if app_batch.len() >= 30_000 {
            storage.insert_app_samples(&app_batch).unwrap();
            app_batch.clear();
        }

        for d in 0..4 {
            let disk_id = format!("Disk {d}");
            disk_batch.push(DiskSample {
                ts_ms: ts,
                disk_id: disk_id.clone(),
                label: disk_id.clone(),
                read_bps: 500_000,
                write_bps: 250_000,
                raid_group: None,
                is_raid_virtual: false,
            });
            app_disk_batch.push(AppDiskMetricSample {
                ts_ms: ts,
                disk_id,
                binary_id: bin_ids[d],
                read_bps: 500_000,
                write_bps: 250_000,
            });
            let if_id = format!("NIC {d}");
            net_batch.push(NetIfSample {
                ts_ms: ts,
                if_id: if_id.clone(),
                label: if_id.clone(),
                rx_bps: 125_000,
                tx_bps: 62_500,
                parent_if_id: None,
                if_kind: None,
                description: None,
            });
            app_net_batch.push(AppNetMetricSample {
                ts_ms: ts,
                if_id,
                binary_id: bin_ids[d],
                rx_bps: 125_000,
                tx_bps: 62_500,
            });
        }
        if disk_batch.len() >= 4_000 {
            storage.insert_disk_samples(&disk_batch).unwrap();
            storage.insert_app_disk_samples(&app_disk_batch).unwrap();
            storage.insert_net_if_samples(&net_batch).unwrap();
            storage.insert_app_net_samples(&app_net_batch).unwrap();
            disk_batch.clear();
            app_disk_batch.clear();
            net_batch.clear();
            app_net_batch.clear();
        }
    }
    if !app_batch.is_empty() {
        storage.insert_app_samples(&app_batch).unwrap();
    }
    if !disk_batch.is_empty() {
        storage.insert_disk_samples(&disk_batch).unwrap();
        storage.insert_app_disk_samples(&app_disk_batch).unwrap();
        storage.insert_net_if_samples(&net_batch).unwrap();
        storage.insert_app_net_samples(&app_net_batch).unwrap();
    }
    let seed_elapsed = seed_start.elapsed();

    let end_ts = base_ts + (total_secs - 1) * 1_000;

    let t = Instant::now();
    let s1h = storage
        .query_system_history(end_ts - 3_600_000, end_ts, 1200)
        .unwrap();
    let d_sys_1h = t.elapsed();
    assert!(!s1h.is_empty());

    let t = Instant::now();
    let a_1s = storage
        .query_top_apps(end_ts - 500, end_ts + 500, SortMetric::Disk, 100)
        .unwrap();
    let d_apps_1s = t.elapsed();
    assert_eq!(a_1s.len(), 30);

    let t = Instant::now();
    let a_5m = storage
        .query_top_apps(end_ts - 300_000, end_ts, SortMetric::Disk, 100)
        .unwrap();
    let d_apps_5m = t.elapsed();
    assert_eq!(a_5m.len(), 30);

    let t = Instant::now();
    let a_1h = storage
        .query_top_apps(end_ts - 3_600_000, end_ts, SortMetric::Cpu, 100)
        .unwrap();
    let d_apps_1h = t.elapsed();
    assert_eq!(a_1h.len(), 30);

    let t = Instant::now();
    let disk_1h = storage
        .query_disk_history(end_ts - 3_600_000, end_ts, Some("Disk 1"), 1200)
        .unwrap();
    let d_disk_1h = t.elapsed();
    assert!(!disk_1h.is_empty());

    let t = Instant::now();
    let disk_all_1h = storage
        .query_disk_history(end_ts - 3_600_000, end_ts, None, 1200)
        .unwrap();
    let d_disk_all_1h = t.elapsed();
    assert!(!disk_all_1h.is_empty());

    let t = Instant::now();
    let net_1h = storage
        .query_net_if_history(end_ts - 3_600_000, end_ts, Some("NIC 1"), 1200)
        .unwrap();
    let d_net_1h = t.elapsed();
    assert!(!net_1h.is_empty());

    let t = Instant::now();
    let disk_apps_1s = storage
        .query_top_apps_for_disk(end_ts - 500, end_ts + 500, "Disk 1", 100)
        .unwrap();
    let d_disk_apps_1s = t.elapsed();
    assert_eq!(disk_apps_1s.len(), 1);

    let t = Instant::now();
    let disk_apps_5m = storage
        .query_top_apps_for_disk(end_ts - 300_000, end_ts, "Disk 1", 100)
        .unwrap();
    let d_disk_apps_5m = t.elapsed();
    assert_eq!(disk_apps_5m.len(), 1);

    let t = Instant::now();
    let net_apps_1s = storage
        .query_top_apps_for_net_if(end_ts - 500, end_ts + 500, "NIC 1", 100)
        .unwrap();
    let d_net_apps_1s = t.elapsed();
    assert_eq!(net_apps_1s.len(), 1);

    let retention = RetentionConfig::default();
    let t = Instant::now();
    storage.run_rollup_and_prune(end_ts, &retention).unwrap();
    let d_full_rollup = t.elapsed();

    // Verify 3h query uses 10s rollup
    let t = Instant::now();
    let s3h = storage
        .query_system_history(base_ts, end_ts, 1200)
        .unwrap();
    let d_sys_3h = t.elapsed();
    assert!(!s3h.is_empty());

    // Append 60s of new data and measure incremental 60s rollup
    let mut new_apps = Vec::with_capacity(1_800);
    for sec in total_secs..(total_secs + 60) {
        let ts = base_ts + sec * 1_000;
        for &bin_id in &bin_ids {
            new_apps.push(AppMetricSample {
                ts_ms: ts,
                binary_id: bin_id,
                cpu_pct: 5.0,
                mem_bytes: 1_000_000,
                disk_read_bps: 10_000,
                disk_write_bps: 5_000,
                net_rx_bps: 1_000,
                net_tx_bps: 500,
                gpu_pct: None,
                instance_count: 1,
            });
        }
    }
    storage.insert_app_samples(&new_apps).unwrap();
    let t = Instant::now();
    storage
        .run_rollup_and_prune(base_ts + (total_secs + 59) * 1_000, &retention)
        .unwrap();
    let d_inc_rollup = t.elapsed();

    println!(
        "heavy_stress (470k rows, seeded in {seed_elapsed:?}):\n  sys_1h={d_sys_1h:?} sys_3h={d_sys_3h:?}\n  top_apps_1s={d_apps_1s:?} top_apps_5m={d_apps_5m:?} top_apps_1h={d_apps_1h:?}\n  disk_1h={d_disk_1h:?} disk_all_1h={d_disk_all_1h:?} net_1h={d_net_1h:?}\n  disk_apps_1s={d_disk_apps_1s:?} disk_apps_5m={d_disk_apps_5m:?} net_apps_1s={d_net_apps_1s:?}\n  full_rollup={d_full_rollup:?} inc_rollup={d_inc_rollup:?}"
    );

    assert!(d_apps_1s < Duration::from_millis(100));
    assert!(d_apps_5m < Duration::from_millis(250));
    assert!(d_apps_1h < Duration::from_millis(500));
    assert!(d_disk_1h < Duration::from_millis(250));
    assert!(d_net_1h < Duration::from_millis(250));
    assert!(d_disk_apps_1s < Duration::from_millis(100));
    assert!(d_net_apps_1s < Duration::from_millis(100));
    assert!(d_inc_rollup < Duration::from_millis(250));
}
