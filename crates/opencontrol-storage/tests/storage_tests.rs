use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use opencontrol_common::config::{AppConfig, RetentionConfig};
use opencontrol_common::models::{
    AppMetricSample, BinaryUpsertOutcome, DiskSample, EventType, GpuDeviceSample, NetIfSample,
    SecurityEvent, Severity, SortMetric, SystemSample,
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
                gpu_vram_used_bytes: Some(1_073_741_824),
                gpu_vram_total_bytes: Some(8_589_934_592),
                gpu_power_w: Some(45.5),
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
            gpu_vram_bytes: None,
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
            gpu_vram_bytes: None,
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
            gpu_vram_bytes: None,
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
            gpu_vram_bytes: None,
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
                gpu_vram_used_bytes: None,
                gpu_vram_total_bytes: None,
                gpu_power_w: None,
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
    assert_eq!(user_version, 7);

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
                gpu_vram_used_bytes: None,
                gpu_vram_total_bytes: None,
                gpu_power_w: None,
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
                gpu_vram_bytes: None,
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
    let rollup_budget = Duration::from_millis(2000);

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
                gpu_vram_bytes: None,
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
    assert!(d_rollup < rollup_budget, "inc_rollup took {d_rollup:?}");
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
                gpu_vram_used_bytes: None,
                gpu_vram_total_bytes: None,
                gpu_power_w: None,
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
                gpu_vram_bytes: None,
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
                gpu_vram_bytes: None,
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

fn make_gpu_sample(
    ts_ms: i64,
    gpu_id: &str,
    name: &str,
    vendor: &str,
    utilization_pct: f32,
    vram_used_bytes: u64,
    temp_c: Option<f32>,
    power_w: Option<f32>,
) -> GpuDeviceSample {
    GpuDeviceSample {
        ts_ms,
        gpu_id: gpu_id.to_string(),
        name: name.to_string(),
        vendor: vendor.to_string(),
        utilization_pct,
        engine_3d_pct: Some(utilization_pct * 0.8),
        engine_copy_pct: Some(2.5),
        engine_video_decode_pct: Some(1.0),
        engine_video_encode_pct: Some(0.5),
        engine_compute_pct: Some(5.0),
        vram_used_bytes,
        vram_total_bytes: 24 * 1024 * 1024 * 1024,
        shared_mem_used_bytes: 256 * 1024 * 1024,
        shared_mem_total_bytes: 16 * 1024 * 1024 * 1024,
        temp_c,
        temp_hotspot_c: temp_c.map(|t| t + 10.0),
        power_w,
        power_limit_w: Some(450.0),
        clock_core_mhz: Some(2520),
        clock_mem_mhz: Some(10501),
        fan_speed_pct: Some(40.0),
        fan_rpm: Some(1400),
    }
}

#[test]
fn test_metrics_db_forward_migration_v3_to_v4_preserves_data_and_wal() {
    let dir = TempDirGuard::new("migration_v3_to_v4");
    let metrics_path = dir.path().join("metrics.db");

    // Seed a realistic v3 metrics.db (without v4 gpu_* columns or gpu_metrics_* tables)
    {
        let conn = Connection::open(&metrics_path).expect("open v3 metrics.db");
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
             CREATE TABLE sys_metrics_10s (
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
             CREATE TABLE sys_metrics_1m (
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
             CREATE TABLE app_metrics_1s (
                 ts_ms INTEGER NOT NULL,
                 binary_id INTEGER NOT NULL,
                 cpu_pct REAL NOT NULL,
                 mem_bytes INTEGER NOT NULL,
                 disk_read_bps INTEGER NOT NULL,
                 disk_write_bps INTEGER NOT NULL,
                 net_rx_bps INTEGER NOT NULL,
                 net_tx_bps INTEGER NOT NULL,
                 gpu_pct REAL,
                 instance_count INTEGER NOT NULL,
                 PRIMARY KEY (ts_ms, binary_id)
             );
             CREATE TABLE app_metrics_10s (
                 ts_ms INTEGER NOT NULL,
                 binary_id INTEGER NOT NULL,
                 cpu_pct REAL NOT NULL,
                 mem_bytes INTEGER NOT NULL,
                 disk_read_bps INTEGER NOT NULL,
                 disk_write_bps INTEGER NOT NULL,
                 net_rx_bps INTEGER NOT NULL,
                 net_tx_bps INTEGER NOT NULL,
                 gpu_pct REAL,
                 instance_count INTEGER NOT NULL,
                 PRIMARY KEY (ts_ms, binary_id)
             );
             CREATE TABLE app_metrics_1m (
                 ts_ms INTEGER NOT NULL,
                 binary_id INTEGER NOT NULL,
                 cpu_pct REAL NOT NULL,
                 mem_bytes INTEGER NOT NULL,
                 disk_read_bps INTEGER NOT NULL,
                 disk_write_bps INTEGER NOT NULL,
                 net_rx_bps INTEGER NOT NULL,
                 net_tx_bps INTEGER NOT NULL,
                 gpu_pct REAL,
                 instance_count INTEGER NOT NULL,
                 PRIMARY KEY (ts_ms, binary_id)
             );
             INSERT INTO sys_metrics_1s (
                 ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                 disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                 gpu_pct, temp_cpu_c, temp_gpu_c, process_count
             ) VALUES (1700000000000, 22.5, 4096, 8192, 100, 200, 300, 400, 15.0, 52.0, 48.0, 77);
             INSERT INTO app_metrics_1s (
                 ts_ms, binary_id, cpu_pct, mem_bytes,
                 disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                 gpu_pct, instance_count
             ) VALUES (1700000000000, 1, 10.0, 2048, 50, 25, 10, 5, 12.5, 2);
             PRAGMA user_version = 3;",
        )
        .expect("seed v3 tables");
    }

    let storage = Storage::open(&make_config(&dir)).expect("open storage migrating v3 -> v4");

    // Existing sys_metrics_1s row preserved with None for new GPU columns
    let sys = storage
        .query_system_history(1_699_999_999_000, 1_700_000_001_000, 10)
        .expect("query migrated sys history");
    assert_eq!(sys.len(), 1);
    assert_eq!(sys[0].process_count, 77);
    assert_eq!(sys[0].gpu_pct, Some(15.0));
    assert_eq!(sys[0].gpu_vram_used_bytes, None);
    assert_eq!(sys[0].gpu_vram_total_bytes, None);
    assert_eq!(sys[0].gpu_power_w, None);

    // Existing app_metrics_1s row preserved with 0/None for new gpu_vram_bytes column
    let apps = storage
        .query_top_apps(1_699_999_999_000, 1_700_000_001_000, SortMetric::Gpu, 10)
        .expect("query migrated top apps");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].binary_id, 1);
    assert!((apps[0].avg_gpu_pct - 12.5).abs() < 0.01);
    assert_eq!(apps[0].avg_gpu_vram_bytes, 0);

    // Verify new GPU table accepts writes and reads after migration
    let gpu_sample = make_gpu_sample(
        1_700_000_001_000,
        "gpu:0",
        "RTX 4090",
        "NVIDIA",
        33.0,
        2_000_000_000,
        Some(58.0),
        Some(180.0),
    );
    storage
        .insert_gpu_samples(&[gpu_sample])
        .expect("insert gpu sample after v4 migration");
    let gpus = storage
        .query_gpu_history(1_700_000_000_000, 1_700_000_002_000, None, 10)
        .expect("query gpu history after migration");
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0].gpu_id, "gpu:0");

    let conn = Connection::open(&metrics_path).expect("reopen metrics.db");
    let user_version: i64 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .expect("query user_version");
    assert_eq!(user_version, 7);

    let journal_mode: String = conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .expect("query journal_mode");
    assert_eq!(journal_mode.to_lowercase(), "wal");

    let locking_mode: String = conn
        .query_row("PRAGMA locking_mode;", [], |r| r.get(0))
        .expect("query locking_mode");
    assert_ne!(locking_mode.to_lowercase(), "exclusive");

    for table in ["gpu_metrics_1s", "gpu_metrics_10s", "gpu_metrics_1m"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |r| r.get(0),
            )
            .expect("check gpu table");
        assert_eq!(count, 1, "{table} should exist");
    }
}

#[test]
fn test_gpu_samples_insert_and_query_history_all_and_filtered() {
    let dir = TempDirGuard::new("gpu_history");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let base_ts = 1_700_000_000_000_i64;
    let mut batch = Vec::new();
    for i in 0..20_i64 {
        let ts = base_ts + i * 1_000;
        batch.push(make_gpu_sample(
            ts,
            "gpu:0",
            "NVIDIA GeForce RTX 4090",
            "NVIDIA",
            40.0 + i as f32,
            4_000_000_000 + (i as u64) * 100_000_000,
            Some(62.5),
            Some(220.5),
        ));
        let mut igpu = make_gpu_sample(
            ts,
            "gpu:1",
            "AMD Radeon Graphics",
            "AMD",
            10.0 + i as f32 * 0.5,
            512_000_000,
            None,
            None,
        );
        igpu.engine_compute_pct = None;
        igpu.clock_core_mhz = None;
        igpu.clock_mem_mhz = None;
        igpu.fan_speed_pct = None;
        igpu.fan_rpm = None;
        igpu.power_limit_w = None;
        batch.push(igpu);
    }

    storage.insert_gpu_samples(&batch).expect("insert gpu batch");

    // Unfiltered query returns both GPUs ordered by (ts_ms, gpu_id)
    let all = storage
        .query_gpu_history(base_ts, base_ts + 19_000, None, 0)
        .expect("query all gpus");
    assert_eq!(all.len(), 40);
    assert_eq!(all[0].gpu_id, "gpu:0");
    assert_eq!(all[1].gpu_id, "gpu:1");
    assert_eq!(all[0].name, "NVIDIA GeForce RTX 4090");
    assert_eq!(all[0].vendor, "NVIDIA");
    assert_eq!(all[0].vram_total_bytes, 24 * 1024 * 1024 * 1024);
    assert_eq!(all[0].shared_mem_used_bytes, 256 * 1024 * 1024);
    assert_eq!(all[0].clock_core_mhz, Some(2520));
    assert_eq!(all[0].fan_rpm, Some(1400));
    assert_eq!(all[1].temp_c, None);
    assert_eq!(all[1].fan_rpm, None);

    // Filtered query with downsampling
    let filtered = storage
        .query_gpu_history(base_ts, base_ts + 19_000, Some("gpu:0"), 5)
        .expect("query filtered gpu");
    assert_eq!(filtered.len(), 5);
    assert!(filtered.iter().all(|s| s.gpu_id == "gpu:0"));
    assert_eq!(filtered.first().unwrap().ts_ms, base_ts);
    assert_eq!(filtered.last().unwrap().ts_ms, base_ts + 19_000);
}

#[test]
fn test_gpu_metrics_rollups_and_pruning() {
    let dir = TempDirGuard::new("gpu_rollup_prune");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    // Align base_ts to a 1-minute boundary so 30s falls cleanly into 3x10s buckets and 1x1m bucket
    let base_ts = 1_700_000_040_000_i64;
    assert_eq!(base_ts % 60_000, 0);

    let mut gpu_samples = Vec::new();
    for i in 0..30_i64 {
        let ts = base_ts + i * 1_000;
        let util = if i < 10 {
            20.0
        } else if i < 20 {
            40.0
        } else {
            60.0
        };
        gpu_samples.push(make_gpu_sample(
            ts,
            "gpu:0",
            "RTX 4090",
            "NVIDIA",
            util,
            1_000_000_000 + (i as u64) * 10_000_000,
            Some(60.0),
            Some(200.0),
        ));
        gpu_samples.push(make_gpu_sample(
            ts,
            "gpu:1",
            "Radeon",
            "AMD",
            10.0,
            500_000_000,
            Some(45.0),
            Some(50.0),
        ));

        storage
            .insert_system_sample(&SystemSample {
                ts_ms: ts,
                cpu_pct: 25.0,
                mem_used_bytes: 4_000_000_000,
                mem_total_bytes: 16_000_000_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: Some(util),
                temp_cpu_c: Some(50.0),
                temp_gpu_c: Some(60.0),
                gpu_vram_used_bytes: Some(1_500_000_000),
                gpu_vram_total_bytes: Some(24_000_000_000),
                gpu_power_w: Some(250.0),
                process_count: 100,
            })
            .unwrap();
    }
    storage
        .insert_gpu_samples(&gpu_samples)
        .expect("insert gpu samples");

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

    // 1s rows pruned, 10s has 3 buckets per GPU, 1m has 1 bucket per GPU
    let metrics_path = dir.path().join("metrics.db");
    let conn = Connection::open(&metrics_path).expect("open metrics.db");
    let count_1s: i64 = conn
        .query_row("SELECT COUNT(*) FROM gpu_metrics_1s", [], |r| r.get(0))
        .unwrap();
    let count_10s: i64 = conn
        .query_row("SELECT COUNT(*) FROM gpu_metrics_10s", [], |r| r.get(0))
        .unwrap();
    let count_1m: i64 = conn
        .query_row("SELECT COUNT(*) FROM gpu_metrics_1m", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count_1s, 0, "gpu_metrics_1s should be pruned");
    assert_eq!(count_10s, 6, "3 buckets x 2 GPUs in 10s rollup");
    assert_eq!(count_1m, 2, "1 bucket x 2 GPUs in 1m rollup");

    // Verify 10s query for gpu:0 has bucket averages (20.0, 40.0, 60.0)
    let rolled_10s = storage
        .query_gpu_history(base_ts, base_ts + 7_200_000, Some("gpu:0"), 0)
        .expect("query 10s gpu rollup");
    assert_eq!(rolled_10s.len(), 3);
    assert!((rolled_10s[0].utilization_pct - 20.0).abs() < 0.01);
    assert!((rolled_10s[1].utilization_pct - 40.0).abs() < 0.01);
    assert!((rolled_10s[2].utilization_pct - 60.0).abs() < 0.01);
    assert_eq!(rolled_10s[0].vram_total_bytes, 24 * 1024 * 1024 * 1024);

    // Verify > 24h query uses 1m rollup (average of 20, 40, 60 = 40.0)
    let rolled_1m = storage
        .query_gpu_history(base_ts, base_ts + 2 * 86_400_000, Some("gpu:0"), 0)
        .expect("query 1m gpu rollup");
    assert_eq!(rolled_1m.len(), 1);
    assert!((rolled_1m[0].utilization_pct - 40.0).abs() < 0.01);

    // Verify system 10s rollup retained new GPU columns
    let sys_10s = storage
        .query_system_history(base_ts, base_ts + 7_200_000, 0)
        .expect("query 10s sys rollup");
    assert_eq!(sys_10s.len(), 3);
    assert_eq!(sys_10s[0].gpu_vram_used_bytes, Some(1_500_000_000));
    assert_eq!(sys_10s[0].gpu_vram_total_bytes, Some(24_000_000_000));
    assert_eq!(sys_10s[0].gpu_power_w, Some(250.0));

    // Prune 10s and 1m too by advancing now_ms far into the future
    storage
        .run_rollup_and_prune(base_ts + 40 * 86_400_000, &retention)
        .expect("prune 10s and 1m");
    let count_10s_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM gpu_metrics_10s", [], |r| r.get(0))
        .unwrap();
    let count_1m_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM gpu_metrics_1m", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count_10s_after, 0);
    assert_eq!(count_1m_after, 0);
}

#[test]
fn test_top_apps_sort_by_gpu_and_gpu_vram() {
    let dir = TempDirGuard::new("top_apps_gpu");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (bin_compute, _) = storage
        .upsert_binary(
            r"C:\Apps\shader_heavy.exe",
            "shader_heavy.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            10_000,
        )
        .unwrap();
    let (bin_vram, _) = storage
        .upsert_binary(
            r"C:\Apps\llm_runner.exe",
            "llm_runner.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            true,
            10_000,
        )
        .unwrap();
    let (bin_none, _) = storage
        .upsert_binary(
            r"C:\Apps\idle.exe",
            "idle.exe",
            None,
            None,
            None,
            None,
            None,
            None,
            false,
            10_000,
        )
        .unwrap();

    storage
        .insert_app_samples(&[
            AppMetricSample {
                ts_ms: 10_000,
                binary_id: bin_compute,
                cpu_pct: 15.0,
                mem_bytes: 200_000_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: Some(70.0),
                gpu_vram_bytes: Some(1_000_000_000),
                instance_count: 1,
            },
            AppMetricSample {
                ts_ms: 11_000,
                binary_id: bin_compute,
                cpu_pct: 15.0,
                mem_bytes: 200_000_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: Some(90.0),
                gpu_vram_bytes: Some(2_000_000_000),
                instance_count: 1,
            },
            AppMetricSample {
                ts_ms: 10_000,
                binary_id: bin_vram,
                cpu_pct: 5.0,
                mem_bytes: 500_000_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: Some(20.0),
                gpu_vram_bytes: Some(12_000_000_000),
                instance_count: 1,
            },
            AppMetricSample {
                ts_ms: 10_000,
                binary_id: bin_none,
                cpu_pct: 1.0,
                mem_bytes: 50_000_000,
                disk_read_bps: 0,
                disk_write_bps: 0,
                net_rx_bps: 0,
                net_tx_bps: 0,
                gpu_pct: None,
                gpu_vram_bytes: None,
                instance_count: 1,
            },
        ])
        .unwrap();

    let by_gpu = storage
        .query_top_apps(10_000, 12_000, SortMetric::Gpu, 10)
        .expect("sort by gpu");
    assert_eq!(by_gpu.len(), 3);
    assert_eq!(by_gpu[0].binary_id, bin_compute);
    assert!((by_gpu[0].avg_gpu_pct - 80.0).abs() < 0.01);
    assert!((by_gpu[0].max_gpu_pct - 90.0).abs() < 0.01);
    assert_eq!(by_gpu[0].avg_gpu_vram_bytes, 1_500_000_000);
    assert_eq!(by_gpu[0].max_gpu_vram_bytes, 2_000_000_000);
    assert_eq!(by_gpu[1].binary_id, bin_vram);
    assert_eq!(by_gpu[2].binary_id, bin_none);
    assert_eq!(by_gpu[2].avg_gpu_pct, 0.0);
    assert_eq!(by_gpu[2].avg_gpu_vram_bytes, 0);

    let by_vram = storage
        .query_top_apps(10_000, 12_000, SortMetric::GpuVram, 10)
        .expect("sort by gpu vram");
    assert_eq!(by_vram.len(), 3);
    assert_eq!(by_vram[0].binary_id, bin_vram);
    assert_eq!(by_vram[0].avg_gpu_vram_bytes, 12_000_000_000);
    assert_eq!(by_vram[1].binary_id, bin_compute);
    assert_eq!(by_vram[2].binary_id, bin_none);
}


#[test]
fn test_stats_cache_tracks_inserts_and_prunes() {
    let dir = TempDirGuard::new("stats_cache");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    assert_eq!(storage.get_stats().expect("initial stats"), (0, 0, 0, 0));

    let (bin_id, _) = storage
        .upsert_binary(
            r"C:\Tools\app.exe",
            "app.exe",
            Some("hash1"),
            Some(1024),
            None,
            None,
            None,
            None,
            true,
            1_000,
        )
        .expect("upsert binary");

    storage
        .insert_event(&SecurityEvent {
            id: 0,
            ts_ms: 1_000,
            event_type: EventType::BinaryFirstSeen,
            binary_id: Some(bin_id),
            pid: Some(42),
            parent_pid: None,
            severity: Severity::Info,
            summary: "new binary".to_string(),
            details_json: "{}".to_string(),
        })
        .expect("insert event");

    let sys = SystemSample {
        ts_ms: 1_000,
        cpu_pct: 10.0,
        mem_used_bytes: 1_000_000,
        mem_total_bytes: 8_000_000,
        disk_read_bps: 100,
        disk_write_bps: 200,
        net_rx_bps: 300,
        net_tx_bps: 400,
        gpu_pct: None,
        gpu_vram_used_bytes: None,
        gpu_vram_total_bytes: None,
        gpu_power_w: None,
        temp_cpu_c: None,
        temp_gpu_c: None,
        process_count: 10,
    };
    let app = AppMetricSample {
        ts_ms: 1_000,
        binary_id: bin_id,
        cpu_pct: 5.0,
        mem_bytes: 500_000,
        disk_read_bps: 10,
        disk_write_bps: 20,
        net_rx_bps: 30,
        net_tx_bps: 40,
        gpu_pct: None,
        gpu_vram_bytes: None,
        instance_count: 1,
    };
    storage
        .insert_tick_metrics(&sys, &[app], &[], &[], &[], &[])
        .expect("insert_tick_metrics");

    assert_eq!(storage.get_stats().expect("after inserts"), (1, 1, 1, 1));

    // Reopening storage seeds StatsCache from SQLite counts
    drop(storage);
    let reopened = Storage::open(&make_config(&dir)).expect("reopen storage");
    assert_eq!(reopened.get_stats().expect("reopened stats"), (1, 1, 1, 1));

    // Pruning old rows decrements the cached counts
    let retention = RetentionConfig {
        raw_1s_hours: 1,
        rollup_10s_days: 1,
        rollup_1m_days: 1,
        rollup_5m_days: 1,
    };
    let future_now = 1_000 + 2 * 86_400_000;
    reopened
        .run_rollup_and_prune(future_now, &retention)
        .expect("prune");
    assert_eq!(reopened.get_stats().expect("after prune"), (0, 0, 1, 0));
}

#[test]
fn test_touch_binaries_batch_updates_last_seen() {
    let dir = TempDirGuard::new("touch_batch");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let (bin_id, _) = storage
        .upsert_binary(
            r"C:\Tools\svc.exe",
            "svc.exe",
            Some("h1"),
            Some(2048),
            None,
            None,
            None,
            Some("Acme Corp"),
            true,
            1_000,
        )
        .expect("upsert");

    storage
        .touch_binaries_batch(&[(bin_id, Some("Acme Corp".to_string()), 5_000)])
        .expect("touch batch");

    let detail = storage
        .get_binary_detail(bin_id)
        .expect("detail")
        .expect("exists");
    assert_eq!(detail.binary.last_seen_ms, 5_000);

    let meta_conn = Connection::open(dir.path().join("metadata.db")).expect("open metadata");
    let pub_last_seen: i64 = meta_conn
        .query_row(
            "SELECT last_seen_ms FROM publishers WHERE signer_cn = 'Acme Corp'",
            [],
            |r| r.get(0),
        )
        .expect("publisher row");
    assert_eq!(pub_last_seen, 5_000);
}

#[test]
fn test_migration_v5_drops_redundant_ts_indexes() {
    let dir = TempDirGuard::new("mig_v5");
    let metrics_path = dir.path().join("metrics.db");

    {
        let conn = Connection::open(&metrics_path).expect("create v3 metrics db");
        conn.execute_batch(
            "CREATE TABLE sys_metrics_1s (ts_ms INTEGER PRIMARY KEY);
             CREATE INDEX idx_sys_metrics_1s_ts ON sys_metrics_1s(ts_ms);
             CREATE TABLE app_metrics_1s (ts_ms INTEGER NOT NULL, binary_id INTEGER NOT NULL, PRIMARY KEY (ts_ms, binary_id));
             CREATE INDEX idx_app_metrics_1s_ts ON app_metrics_1s(ts_ms);
             CREATE INDEX idx_app_metrics_1s_bin_ts ON app_metrics_1s(binary_id, ts_ms);
             CREATE TABLE sys_metrics_10s (ts_ms INTEGER PRIMARY KEY);
             CREATE TABLE sys_metrics_1m (ts_ms INTEGER PRIMARY KEY);
             CREATE TABLE app_metrics_10s (ts_ms INTEGER NOT NULL, binary_id INTEGER NOT NULL, PRIMARY KEY (ts_ms, binary_id));
             CREATE TABLE app_metrics_1m (ts_ms INTEGER NOT NULL, binary_id INTEGER NOT NULL, PRIMARY KEY (ts_ms, binary_id));
             PRAGMA user_version = 3;",
        )
        .expect("seed v3");
    }

    let _storage = Storage::open(&make_config(&dir)).expect("migrate to v5");

    let conn = Connection::open(&metrics_path).expect("reopen metrics");
    let ver: i64 = conn
        .query_row("PRAGMA user_version;", [], |r| r.get(0))
        .expect("user_version");
    assert_eq!(ver, 7);

    let redundant_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name IN ('idx_sys_metrics_1s_ts', 'idx_app_metrics_1s_ts', 'idx_gpu_metrics_1s_ts')",
            [],
            |r| r.get(0),
        )
        .expect("count redundant");
    assert_eq!(redundant_count, 0);

    let secondary_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name = 'idx_app_metrics_1s_bin_ts'",
            [],
            |r| r.get(0),
        )
        .expect("secondary index");
    assert_eq!(secondary_exists, 1);
}

// ---------------------------------------------------------------------------------------------
// File access history
// ---------------------------------------------------------------------------------------------

fn file_rec(
    ts_ms: i64,
    binary_id: Option<i64>,
    name: &str,
    path: &str,
    ops_mask: u8,
    read_bytes: u64,
    write_bytes: u64,
) -> opencontrol_common::models::FileAccessRecord {
    opencontrol_common::models::FileAccessRecord {
        ts_ms,
        pid: 1234,
        binary_id,
        process_name: name.to_string(),
        path: path.to_string(),
        ops_mask,
        read_bytes,
        write_bytes,
        event_count: 3,
    }
}

#[test]
fn test_file_history_insert_aggregate_and_filter() {
    let dir = TempDirGuard::new("filehist_query");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");

    let batch = vec![
        // Same app + path in two flush windows: ops are OR-ed, bytes summed.
        file_rec(1_000, Some(7), "app.exe", r"C:\data\a.txt", 2, 100, 0),
        file_rec(61_000, Some(7), "app.exe", r"C:\data\a.txt", 4, 0, 50),
        file_rec(61_000, Some(7), "app.exe", r"C:\data\100%_done.txt", 1, 0, 0),
        file_rec(2_000, Some(9), "other.exe", r"C:\data\a.txt", 2, 5, 0),
        file_rec(3_000, None, "ghost.exe", r"D:\x\y.bin", 8, 0, 0),
    ];
    assert_eq!(storage.insert_file_access_batch(&batch).unwrap(), 5);
    assert_eq!(storage.insert_file_access_batch(&[]).unwrap(), 0);
    assert_eq!(storage.file_history_row_count().unwrap(), 5);

    let all = storage.query_file_history(None, 0, 100_000, None, 100).unwrap();
    assert_eq!(all.len(), 4, "grouped per app+path");

    let a = storage
        .query_file_history(Some(7), 0, 100_000, Some("a.txt"), 100)
        .unwrap();
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].ops, vec!["read".to_string(), "write".to_string()]);
    assert_eq!((a[0].read_bytes, a[0].write_bytes, a[0].event_count), (100, 50, 6));
    assert_eq!((a[0].first_seen_ms, a[0].last_seen_ms), (1_000, 61_000));

    // Time window excludes the later flush.
    let early = storage.query_file_history(Some(7), 0, 5_000, None, 100).unwrap();
    assert_eq!(early.len(), 1);
    assert_eq!(early[0].ops, vec!["read".to_string()]);

    // `%` and `_` in the search text are literal, not wildcards.
    let pct = storage
        .query_file_history(None, 0, 100_000, Some("100%_done"), 100)
        .unwrap();
    assert_eq!(pct.len(), 1);
    assert!(storage.query_file_history(None, 0, 100_000, Some("%"), 100).unwrap().len() == 1);

    // Newest first, limit respected, case-insensitive substring.
    assert_eq!(all[0].last_seen_ms, 61_000);
    assert_eq!(storage.query_file_history(None, 0, 100_000, None, 2).unwrap().len(), 2);
    assert_eq!(
        storage.query_file_history(None, 0, 100_000, Some("A.TXT"), 100).unwrap().len(),
        2
    );
}

#[test]
fn test_file_history_prune_and_clear() {
    let dir = TempDirGuard::new("filehist_prune");
    let storage = Storage::open(&make_config(&dir)).expect("open storage");
    storage
        .insert_file_access_batch(&[
            file_rec(1_000, Some(1), "a.exe", r"C:\old.txt", 2, 1, 0),
            file_rec(9_000, Some(1), "a.exe", r"C:\new.txt", 2, 1, 0),
        ])
        .unwrap();

    assert_eq!(storage.prune_file_history(5_000).unwrap(), 1);
    let left = storage.query_file_history(None, 0, 100_000, None, 10).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].path, r"C:\new.txt");

    assert_eq!(storage.clear_file_history().unwrap(), 1);
    assert_eq!(storage.file_history_row_count().unwrap(), 0);
}

#[test]
fn test_events_db_migration_adds_file_history_without_losing_events() {
    let dir = TempDirGuard::new("filehist_migrate");
    // A pre-existing events.db from before this feature: security_events only, user_version 0.
    {
        let conn = Connection::open(dir.path().join("events.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE security_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT, ts_ms INTEGER NOT NULL,
                event_type TEXT NOT NULL, binary_id INTEGER, pid INTEGER, parent_pid INTEGER,
                severity TEXT NOT NULL, summary TEXT NOT NULL, details_json TEXT NOT NULL);
             INSERT INTO security_events (ts_ms, event_type, severity, summary, details_json)
                VALUES (42, 'process_start', 'info', 'legacy row', '{}');",
        )
        .unwrap();
    }

    for _ in 0..2 {
        // Second iteration proves the migration is idempotent on an already-migrated db.
        let storage = Storage::open(&make_config(&dir)).expect("open migrates");
        assert_eq!(storage.file_history_row_count().unwrap(), 0);
        let (_, _, _, events) = storage.get_stats().unwrap();
        assert_eq!(events, 1, "legacy security event preserved");
    }

    let conn = Connection::open(dir.path().join("events.db")).unwrap();
    let version: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 1);
}

// ---------------------------------------------------------------------------------------------
// Compact app metrics layout (migration v6)
// ---------------------------------------------------------------------------------------------

/// Seeds a pre-v6 `metrics.db`: rowid tables with REAL cpu/gpu percent, as older builds wrote.
fn seed_pre_v6_metrics_db(path: &std::path::Path) {
    let conn = Connection::open(path).expect("create pre-v6 metrics db");
    let mut sql = String::new();
    for t in ["app_metrics_1s", "app_metrics_10s", "app_metrics_1m"] {
        sql.push_str(&format!(
            "CREATE TABLE {t} (
                ts_ms INTEGER NOT NULL, binary_id INTEGER NOT NULL, cpu_pct REAL NOT NULL,
                mem_bytes INTEGER NOT NULL, disk_read_bps INTEGER NOT NULL,
                disk_write_bps INTEGER NOT NULL, net_rx_bps INTEGER NOT NULL,
                net_tx_bps INTEGER NOT NULL, gpu_pct REAL, instance_count INTEGER NOT NULL,
                gpu_vram_bytes INTEGER, PRIMARY KEY (ts_ms, binary_id));
             CREATE INDEX idx_{t}_bin_ts ON {t}(binary_id, ts_ms);"
        ));
    }
    sql.push_str(
        "INSERT INTO app_metrics_1s VALUES (1000, 7, 12.3456, 500, 1, 2, 3, 4, NULL, 2, NULL);
         INSERT INTO app_metrics_1s VALUES (2000, 7, 0.0004045548266731203, 600, 0, 0, 0, 0, 33.333, 1, 4096);
         INSERT INTO app_metrics_10s VALUES (10000, 7, 5.5, 700, 0, 0, 0, 0, NULL, 1, NULL);
         INSERT INTO app_metrics_1m VALUES (60000, 8, 99.999, 800, 0, 0, 0, 0, 100.0, 3, 1);
         PRAGMA user_version = 5;",
    );
    conn.execute_batch(&sql).expect("seed pre-v6 tables");
}

fn is_without_rowid(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT wr FROM pragma_table_list WHERE name = ?1",
        [table],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v == 1)
    .unwrap_or(false)
}

#[test]
fn test_v6_migration_converts_app_tables_and_preserves_data() {
    let dir = TempDirGuard::new("mig_v6");
    let path = dir.path().join("metrics.db");
    seed_pre_v6_metrics_db(&path);

    let storage = Storage::open(&make_config(&dir)).expect("migrate to v6");
    drop(storage);

    let conn = Connection::open(&path).unwrap();
    let ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
    assert_eq!(ver, 7);

    for t in ["app_metrics_1s", "app_metrics_10s", "app_metrics_1m"] {
        assert!(is_without_rowid(&conn, t), "{t} should be WITHOUT ROWID");
        let has_old: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM pragma_table_info('{t}') WHERE name IN ('cpu_pct','gpu_pct')"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has_old, 0, "{t} keeps no REAL percent columns");
    }

    // Values: rounded to hundredths, NULL preserved, other columns untouched.
    let (cpu, gpu, mem, rx): (i64, Option<i64>, i64, i64) = conn
        .query_row(
            "SELECT cpu_centi_pct, gpu_centi_pct, mem_bytes, net_rx_bps FROM app_metrics_1s WHERE ts_ms = 1000",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((cpu, gpu, mem, rx), (1235, None, 500, 3));
    let (cpu, gpu, vram): (i64, Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT cpu_centi_pct, gpu_centi_pct, gpu_vram_bytes FROM app_metrics_1s WHERE ts_ms = 2000",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((cpu, gpu, vram), (0, Some(3333), Some(4096)));
    let n_10s: i64 = conn.query_row("SELECT COUNT(*) FROM app_metrics_10s", [], |r| r.get(0)).unwrap();
    let cpu_1m: i64 = conn
        .query_row("SELECT cpu_centi_pct FROM app_metrics_1m WHERE binary_id = 8", [], |r| r.get(0))
        .unwrap();
    assert_eq!((n_10s, cpu_1m), (1, 10000));

    // Only the 1s table keeps the per-app index (it serves the "latest samples of one app" query).
    let idx = |name: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(idx("idx_app_metrics_1s_bin_ts"), 1);
    assert_eq!(idx("idx_app_metrics_10s_bin_ts"), 0);
    assert_eq!(idx("idx_app_metrics_1m_bin_ts"), 0);
}

#[test]
fn test_v6_migration_is_idempotent_and_recovers_from_interrupted_run() {
    let dir = TempDirGuard::new("mig_v6_resume");
    let path = dir.path().join("metrics.db");
    seed_pre_v6_metrics_db(&path);
    {
        // A crash after creating the temp table but before swapping it in.
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("CREATE TABLE app_metrics_1s_v6 (junk INTEGER);").unwrap();
    }
    for _ in 0..3 {
        let storage = Storage::open(&make_config(&dir)).expect("open + migrate");
        let (_, app_rows, _, _) = storage.get_stats().unwrap();
        assert_eq!(app_rows, 2, "no row lost or duplicated across reopen");
    }
    let conn = Connection::open(&path).unwrap();
    let leftovers: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name LIKE '%_v6'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(leftovers, 0);
}

#[test]
fn test_fresh_database_uses_compact_app_layout() {
    let dir = TempDirGuard::new("compact_fresh");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    drop(storage);
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    for t in ["app_metrics_1s", "app_metrics_10s", "app_metrics_1m"] {
        assert!(is_without_rowid(&conn, t), "{t}");
    }
}

#[test]
fn test_app_percentages_round_trip_through_compact_storage_and_rollups() {
    let dir = TempDirGuard::new("compact_roundtrip");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let (bin, _) = storage
        .upsert_binary(r"C:\Apps\x.exe", "x.exe", Some("h"), Some(1), None, None, None, None, true, 1_000)
        .unwrap();

    let now_ms = 10_000_000_000_i64;
    let base = now_ms - 2 * 3_600_000; // old enough to be rolled up and past the 1s window
    let mk = |ts_ms: i64, cpu: f32, gpu: Option<f32>| AppMetricSample {
        ts_ms,
        binary_id: bin,
        cpu_pct: cpu,
        mem_bytes: 1_000_000,
        disk_read_bps: 0,
        disk_write_bps: 0,
        net_rx_bps: 0,
        net_tx_bps: 0,
        gpu_pct: gpu,
        gpu_vram_bytes: None,
        instance_count: 1,
    };
    // Ten 1s samples in one 10s bucket: cpu 10.00 .. 19.00, gpu 50.55 on half of them.
    let samples: Vec<_> = (0..10)
        .map(|i| mk(base + i * 1_000, 10.0 + i as f32, (i % 2 == 0).then_some(50.55)))
        .collect();
    storage.insert_app_samples(&samples).unwrap();

    // Reads return hundredths-precision values, not noisy floats.
    let detail = storage.get_binary_detail(bin).unwrap().expect("detail");
    assert_eq!(detail.recent_metrics.len(), 10);
    assert!((detail.recent_metrics[0].cpu_pct - 10.0).abs() < 0.005);
    assert_eq!(detail.recent_metrics[0].gpu_pct.map(|g| (g * 100.0).round() as i32), Some(5055));
    assert!(detail.recent_metrics[1].gpu_pct.is_none());

    // Sub-hundredth noise is dropped on the way in (the common idle case).
    storage.insert_app_samples(&[mk(base + 20_000, 0.0004045, None)]).unwrap();
    let idle = storage.get_binary_detail(bin).unwrap().unwrap();
    assert_eq!(idle.recent_metrics.last().unwrap().cpu_pct, 0.0);

    // Aggregation over the raw tier: average of 10..19 is 14.5.
    let aggs = storage
        .query_top_apps(base, base + 9_000, SortMetric::Cpu, 5)
        .unwrap();
    assert_eq!(aggs.len(), 1);
    assert!((aggs[0].avg_cpu_pct - 14.5).abs() < 0.01, "avg {}", aggs[0].avg_cpu_pct);
    assert!((aggs[0].max_cpu_pct - 19.0).abs() < 0.01);
    assert!((aggs[0].max_gpu_pct - 50.55).abs() < 0.01);

    // Rollup 1s -> 10s keeps integer hundredths and the right average.
    storage.run_rollup_and_prune(now_ms, &RetentionConfig::default()).unwrap();
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    let (cpu, ty): (i64, String) = conn
        .query_row(
            "SELECT cpu_centi_pct, typeof(cpu_centi_pct) FROM app_metrics_10s WHERE binary_id = ?1 AND ts_ms = ?2",
            rusqlite::params![bin, (base / 10_000) * 10_000],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(ty, "integer");
    assert_eq!(cpu, 1450);
}

// ---------------------------------------------------------------------------------------------
// Cold storage: compressed per-app chunks (migration v7)
// ---------------------------------------------------------------------------------------------

const MIN_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;

/// 5 apps with varied CPU/memory/disk/GPU (some NULL) sampled every 30 s for `hours` hours from
/// `base`. Returns the binary ids.
fn seed_app_history(storage: &Storage, base: i64, hours: i64) -> Vec<i64> {
    let ids: Vec<i64> = (0..5)
        .map(|i| {
            storage
                .upsert_binary(
                    &format!(r"C:\Apps\app{i}.exe"),
                    &format!("app{i}.exe"),
                    Some(&format!("h{i}")),
                    Some(100 + i as u64),
                    None,
                    None,
                    None,
                    None,
                    true,
                    base,
                )
                .unwrap()
                .0
        })
        .collect();
    let ticks = hours * HOUR_MS / 30_000;
    let mut samples = Vec::new();
    for t in 0..ticks {
        for (i, id) in ids.iter().enumerate() {
            let i = i as i64;
            samples.push(AppMetricSample {
                ts_ms: base + t * 30_000,
                binary_id: *id,
                cpu_pct: ((t * (i + 1)) % 97) as f32 / 3.0,
                mem_bytes: (100_000_000 + i * 50_000_000 + (t % 13) * 1_000_000) as u64,
                disk_read_bps: ((t * 7 + i) % 5_000) as u64,
                disk_write_bps: ((t * 3) % 900) as u64,
                net_rx_bps: ((t + i) % 40) as u64 * 100,
                net_tx_bps: (i as u64) * 10,
                gpu_pct: (i % 2 == 0 && t % 3 != 0).then_some(((t % 50) as f32) / 2.0),
                gpu_vram_bytes: (i % 2 == 0).then_some((300_000_000 + t * 1024) as u64),
                instance_count: 1 + (t % 4) as u32,
            });
        }
    }
    storage.insert_app_samples(&samples).unwrap();
    ids
}

fn all_sorts() -> [SortMetric; 6] {
    [
        SortMetric::Cpu,
        SortMetric::Mem,
        SortMetric::Disk,
        SortMetric::Net,
        SortMetric::Gpu,
        SortMetric::GpuVram,
    ]
}

fn snapshot_top_apps(storage: &Storage, windows: &[(i64, i64)]) -> Vec<String> {
    let mut out = Vec::new();
    for (from, to) in windows {
        for sort in all_sorts() {
            let apps = storage.query_top_apps(*from, *to, sort, 100).unwrap();
            out.push(format!("{from}-{to} {sort:?} {apps:?}"));
        }
    }
    out
}

fn hot_rows(dir: &TempDirGuard, table: &str) -> i64 {
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
}

#[test]
fn test_archive_keeps_every_query_result_identical() {
    let dir = TempDirGuard::new("archive_parity");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let base = 10 * HOUR_MS; // slice-aligned
    seed_app_history(&storage, base, 3);
    let now = base + 3 * HOUR_MS;
    let archive_after = 30 * MIN_MS; // hot boundary at base + 2.5h

    // Windows inside the cold zone, exactly on chunk edges, straddling the hot/cold boundary,
    // and entirely hot. Each is <= 1h so the 1s tier answers.
    let windows = [
        (base + 10 * MIN_MS, base + 15 * MIN_MS),
        (base + 5 * MIN_MS, base + 10 * MIN_MS),                 // exact chunk edges
        (base + 5 * MIN_MS + 1, base + 10 * MIN_MS - 1),         // strictly inside one chunk
        (base + 2 * HOUR_MS + 20 * MIN_MS, base + 2 * HOUR_MS + 40 * MIN_MS), // straddles boundary
        (base + 2 * HOUR_MS + 40 * MIN_MS, base + 2 * HOUR_MS + 55 * MIN_MS), // hot only
        (base, base + HOUR_MS),                                   // a full hour of cold data
    ];
    let before = snapshot_top_apps(&storage, &windows);
    assert!(before.iter().all(|s| s.contains("app")), "query returns data");

    let total_before = hot_rows(&dir, "app_metrics_1s");
    let report = storage.archive_old_app_metrics(now, archive_after, usize::MAX).unwrap();
    assert!(report.chunks_written > 0 && report.rows_archived > 0);
    assert!(!report.more_pending);
    // Everything older than the cutoff left the hot table; the rest stayed.
    let hot_after = hot_rows(&dir, "app_metrics_1s");
    assert_eq!(hot_after + report.rows_archived as i64, total_before);
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    let oldest_hot: i64 = conn
        .query_row("SELECT MIN(ts_ms) FROM app_metrics_1s", [], |r| r.get(0))
        .unwrap();
    assert!(oldest_hot >= base + 2 * HOUR_MS + 25 * MIN_MS, "hot starts at the last full slice");

    let after = snapshot_top_apps(&storage, &windows);
    assert_eq!(before, after, "results must not depend on where a sample is stored");

    // Smaller than what it replaced (~26 B/row hot) even for this noisy synthetic data in tiny
    // 50-row chunks; real, mostly-idle data compresses ~10-27x (see the archive codec tests).
    let (bytes, rows) = storage.archive_footprint().unwrap();
    assert_eq!(rows as usize, report.rows_archived);
    assert!((bytes as usize) * 2 < report.rows_archived * 26, "{bytes} B for {rows} rows");
}

#[test]
fn test_archive_is_idempotent_resumable_and_leaves_recent_data_alone() {
    let dir = TempDirGuard::new("archive_resume");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let base = 10 * HOUR_MS;
    seed_app_history(&storage, base, 3);
    let now = base + 3 * HOUR_MS;

    // Budgeted passes make progress and report that more remains.
    let first = storage.archive_old_app_metrics(now, 30 * MIN_MS, 3).unwrap();
    assert_eq!(first.chunks_written, 3);
    assert!(first.more_pending);
    let mut passes = 1;
    loop {
        let r = storage.archive_old_app_metrics(now, 30 * MIN_MS, 3).unwrap();
        passes += 1;
        if !r.more_pending {
            break;
        }
        assert!(passes < 100, "must converge");
    }
    // A finished archive does nothing more.
    let again = storage.archive_old_app_metrics(now, 30 * MIN_MS, usize::MAX).unwrap();
    assert_eq!(again, opencontrol_storage::ArchiveReport::default());

    // Data newer than the cutoff stays hot.
    let recent: i64 = hot_rows(&dir, "app_metrics_1s");
    assert!(recent > 0);
    // A bigger "keep hot" window archives nothing.
    let none = storage.archive_old_app_metrics(now, 100 * HOUR_MS, usize::MAX).unwrap();
    assert_eq!(none.chunks_written, 0);
}

#[test]
fn test_late_rows_for_an_archived_slice_are_merged() {
    let dir = TempDirGuard::new("archive_late");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let base = 10 * HOUR_MS;
    let ids = seed_app_history(&storage, base, 1);
    let now = base + 4 * HOUR_MS;
    storage.archive_old_app_metrics(now, 30 * MIN_MS, usize::MAX).unwrap();
    assert_eq!(hot_rows(&dir, "app_metrics_1s"), 0);
    let (_, rows_before) = storage.archive_footprint().unwrap();

    // A re-written existing sample (same key) and a brand-new one, both inside archived slices.
    let mk = |ts_ms: i64, cpu: f32| AppMetricSample {
        ts_ms,
        binary_id: ids[0],
        cpu_pct: cpu,
        mem_bytes: 1,
        disk_read_bps: 0,
        disk_write_bps: 0,
        net_rx_bps: 0,
        net_tx_bps: 0,
        gpu_pct: None,
        gpu_vram_bytes: None,
        instance_count: 1,
    };
    storage.insert_app_samples(&[mk(base, 55.0), mk(base + 7_000, 11.0)]).unwrap();
    let r = storage.archive_old_app_metrics(now, 30 * MIN_MS, usize::MAX).unwrap();
    assert_eq!(r.rows_archived, 2);
    assert_eq!(hot_rows(&dir, "app_metrics_1s"), 0);
    let (_, rows_after) = storage.archive_footprint().unwrap();
    assert_eq!(rows_after, rows_before + 1, "overwrite replaced, new row added");

    // The overwritten value is the one that is read back.
    let apps = storage.query_top_apps(base, base, SortMetric::Cpu, 10).unwrap();
    let hit = apps.iter().find(|a| a.binary_id == ids[0]).expect("app present");
    assert!((hit.avg_cpu_pct - 55.0).abs() < 0.01, "got {}", hit.avg_cpu_pct);
}

#[test]
fn test_archive_covers_10s_and_1m_tiers() {
    let dir = TempDirGuard::new("archive_tiers");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let base = 100 * HOUR_MS;
    let (bin, _) = storage
        .upsert_binary(r"C:\Apps\t.exe", "t.exe", Some("h"), Some(1), None, None, None, None, true, base)
        .unwrap();
    {
        let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
        for i in 0..(20 * HOUR_MS / 10_000) {
            conn.execute(
                "INSERT INTO app_metrics_10s VALUES (?1, ?2, ?3, ?4, 0, 0, 0, 0, NULL, 1, NULL)",
                rusqlite::params![base + i * 10_000, bin, (i % 100) * 10, 1_000 + i],
            )
            .unwrap();
        }
        for i in 0..(48 * 60) {
            conn.execute(
                "INSERT INTO app_metrics_1m VALUES (?1, ?2, ?3, ?4, 5, 5, 0, 0, 250, 2, 77)",
                rusqlite::params![base + i * MIN_MS, bin, (i % 50) * 20, 2_000 + i],
            )
            .unwrap();
        }
    }
    let now = base + 50 * HOUR_MS;
    // 10s tier is used for spans of 1h..24h, the 1m tier beyond that.
    let windows = [
        (base + HOUR_MS, base + 10 * HOUR_MS),
        (base + 2 * HOUR_MS + 17, base + 19 * HOUR_MS + 99),
        (base, base + 40 * HOUR_MS),
        (base + 3 * HOUR_MS, base + 47 * HOUR_MS),
    ];
    let before = snapshot_top_apps(&storage, &windows);
    let r = storage.archive_old_app_metrics(now, HOUR_MS, usize::MAX).unwrap();
    assert!(r.chunks_written > 0);
    assert_eq!(hot_rows(&dir, "app_metrics_10s") + hot_rows(&dir, "app_metrics_1m") > 0, true);
    assert_eq!(before, snapshot_top_apps(&storage, &windows));

    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    let tiers: Vec<i64> = conn
        .prepare("SELECT DISTINCT tier FROM app_metrics_archive ORDER BY tier")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(tiers, vec![10, 60]);
}

#[test]
fn test_retention_prunes_expired_chunks_and_keeps_stats_consistent() {
    let dir = TempDirGuard::new("archive_prune");
    let cfg = make_config(&dir);
    let storage = Storage::open(&cfg).expect("open");
    let base = 10 * HOUR_MS;
    seed_app_history(&storage, base, 2); // 2h x 5 apps x 120 ticks/h = 1200 rows
    let seeded_rows = 1200;
    let now = base + 3 * HOUR_MS;
    storage.archive_old_app_metrics(now, 30 * MIN_MS, usize::MAX).unwrap();
    let (_, archived) = storage.archive_footprint().unwrap();
    assert!(archived > 0);
    let (_, app_rows, _, _) = storage.get_stats().unwrap();
    assert_eq!(app_rows, seeded_rows, "archiving moves rows, it does not lose them");

    // A restart recounts hot + archived rows.
    drop(storage);
    let storage = Storage::open(&cfg).expect("reopen");
    assert_eq!(storage.get_stats().unwrap().1, seeded_rows);

    // Far in the future everything is past the 24h raw-1s retention: chunks expire too.
    let retention = RetentionConfig::default();
    storage.run_rollup_and_prune(base + 100 * HOUR_MS, &retention).unwrap();
    let (bytes, rows) = storage.archive_footprint().unwrap();
    assert_eq!((bytes, rows), (0, 0));
    assert_eq!(storage.get_stats().unwrap().1, 0);
}

#[test]
fn test_incremental_auto_vacuum_returns_freed_pages() {
    let dir = TempDirGuard::new("archive_vacuum");
    let storage = Storage::open(&make_config(&dir)).expect("open");
    let base = 10 * HOUR_MS;
    seed_app_history(&storage, base, 3);
    storage
        .archive_old_app_metrics(base + 4 * HOUR_MS, 30 * MIN_MS, usize::MAX)
        .unwrap();
    drop(storage);
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    let mode: i64 = conn.query_row("PRAGMA auto_vacuum;", [], |r| r.get(0)).unwrap();
    assert_eq!(mode, 2, "incremental");
    let free: i64 = conn.query_row("PRAGMA freelist_count;", [], |r| r.get(0)).unwrap();
    assert_eq!(free, 0, "freed pages were handed back");
}

#[test]
fn test_existing_database_is_switched_to_incremental_auto_vacuum() {
    let dir = TempDirGuard::new("archive_switch_vacuum");
    {
        // A database from before this feature: default auto_vacuum (none), version 6.
        let storage = Storage::open(&make_config(&dir)).expect("open");
        drop(storage);
        let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
        conn.execute_batch("PRAGMA auto_vacuum = NONE; VACUUM; DROP TABLE app_metrics_archive; PRAGMA user_version = 6;")
            .unwrap();
        let mode: i64 = conn.query_row("PRAGMA auto_vacuum;", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, 0);
    }
    let _storage = Storage::open(&make_config(&dir)).expect("migrate");
    let conn = Connection::open(dir.path().join("metrics.db")).unwrap();
    let mode: i64 = conn.query_row("PRAGMA auto_vacuum;", [], |r| r.get(0)).unwrap();
    let ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0)).unwrap();
    let has_archive: i64 = conn
        .query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'app_metrics_archive'", [], |r| r.get(0))
        .unwrap();
    assert_eq!((mode, ver, has_archive), (2, 7, 1));
}
