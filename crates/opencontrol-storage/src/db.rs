use std::collections::HashSet;
use std::path::Path;

use rusqlite::Connection;

use crate::Result;

fn open_wal_connection(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA busy_timeout=5000;
         PRAGMA cache_size=-16384;
         PRAGMA temp_store=MEMORY;",
    )?;
    Ok(conn)
}

fn table_columns(conn: &Connection, table: &str) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table});"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    let mut cols = HashSet::new();
    for name in rows {
        cols.insert(name?);
    }
    Ok(cols)
}

fn add_columns_if_missing(
    conn: &Connection,
    table: &str,
    columns: &[(&str, &str)],
) -> Result<()> {
    let existing = table_columns(conn, table)?;
    for (col_name, col_type) in columns {
        if !existing.contains(*col_name) {
            conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {col_name} {col_type};"
            ))?;
        }
    }
    Ok(())
}

pub fn open_metadata_db(path: &Path) -> Result<Connection> {
    let conn = open_wal_connection(path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS binaries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            path TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            sha256 TEXT,
            file_size INTEGER,
            company TEXT,
            description TEXT,
            file_version TEXT,
            signer_cn TEXT,
            is_signed INTEGER NOT NULL DEFAULT 0,
            first_seen_ms INTEGER NOT NULL,
            last_seen_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_binaries_name ON binaries(name);
        CREATE INDEX IF NOT EXISTS idx_binaries_is_signed ON binaries(is_signed);
        CREATE INDEX IF NOT EXISTS idx_binaries_last_seen ON binaries(last_seen_ms);

        CREATE TABLE IF NOT EXISTS publishers (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            signer_cn TEXT NOT NULL UNIQUE,
            trust_status TEXT NOT NULL DEFAULT 'unknown',
            first_seen_ms INTEGER NOT NULL,
            last_seen_ms INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS rules (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            binary_path TEXT,
            signer_cn TEXT,
            action TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            created_at_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_rules_enabled ON rules(enabled);

        CREATE TABLE IF NOT EXISTS timeline_pins (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts_ms INTEGER NOT NULL,
            label TEXT NOT NULL,
            note TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_timeline_pins_ts ON timeline_pins(ts_ms);",
    )?;
    Ok(conn)
}

pub fn open_metrics_db(path: &Path) -> Result<Connection> {
    let conn = open_wal_connection(path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sys_metrics_1s (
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

        CREATE TABLE IF NOT EXISTS sys_metrics_10s (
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

        CREATE TABLE IF NOT EXISTS sys_metrics_1m (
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

        CREATE TABLE IF NOT EXISTS app_metrics_1s (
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
        CREATE INDEX IF NOT EXISTS idx_app_metrics_1s_bin_ts ON app_metrics_1s(binary_id, ts_ms);

        CREATE TABLE IF NOT EXISTS app_metrics_10s (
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
        CREATE INDEX IF NOT EXISTS idx_app_metrics_10s_bin_ts ON app_metrics_10s(binary_id, ts_ms);

        CREATE TABLE IF NOT EXISTS app_metrics_1m (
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
        CREATE INDEX IF NOT EXISTS idx_app_metrics_1m_bin_ts ON app_metrics_1m(binary_id, ts_ms);",
    )?;

    let user_version: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if user_version < 1 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS disk_metrics_1s (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                label TEXT NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id)
            );
            CREATE INDEX IF NOT EXISTS idx_disk_metrics_1s_id_ts ON disk_metrics_1s(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS disk_metrics_10s (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                label TEXT NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id)
            );
            CREATE INDEX IF NOT EXISTS idx_disk_metrics_10s_id_ts ON disk_metrics_10s(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS disk_metrics_1m (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                label TEXT NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id)
            );
            CREATE INDEX IF NOT EXISTS idx_disk_metrics_1m_id_ts ON disk_metrics_1m(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS net_if_metrics_1s (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                label TEXT NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id)
            );
            CREATE INDEX IF NOT EXISTS idx_net_if_metrics_1s_id_ts ON net_if_metrics_1s(if_id, ts_ms);

            CREATE TABLE IF NOT EXISTS net_if_metrics_10s (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                label TEXT NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id)
            );
            CREATE INDEX IF NOT EXISTS idx_net_if_metrics_10s_id_ts ON net_if_metrics_10s(if_id, ts_ms);

            CREATE TABLE IF NOT EXISTS net_if_metrics_1m (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                label TEXT NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id)
            );
            CREATE INDEX IF NOT EXISTS idx_net_if_metrics_1m_id_ts ON net_if_metrics_1m(if_id, ts_ms);

            PRAGMA user_version = 1;",
        )?;
    }

    if user_version < 2 {
        for table in ["disk_metrics_1s", "disk_metrics_10s", "disk_metrics_1m"] {
            let has_raid_group: bool = {
                let mut stmt = conn.prepare(&format!("PRAGMA table_info({table});"))?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
                let mut found = false;
                for name in rows {
                    if name? == "raid_group" {
                        found = true;
                        break;
                    }
                }
                found
            };
            if !has_raid_group {
                conn.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN raid_group TEXT;
                     ALTER TABLE {table} ADD COLUMN is_raid_virtual INTEGER NOT NULL DEFAULT 0;"
                ))?;
            }
        }
        conn.execute_batch("PRAGMA user_version = 2;")?;
    }

    if user_version < 3 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_disk_metrics_1s (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_disk_metrics_1s_disk_ts ON app_disk_metrics_1s(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS app_disk_metrics_10s (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_disk_metrics_10s_disk_ts ON app_disk_metrics_10s(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS app_disk_metrics_1m (
                ts_ms INTEGER NOT NULL,
                disk_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                read_bps INTEGER NOT NULL,
                write_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, disk_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_disk_metrics_1m_disk_ts ON app_disk_metrics_1m(disk_id, ts_ms);

            CREATE TABLE IF NOT EXISTS app_net_metrics_1s (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_net_metrics_1s_if_ts ON app_net_metrics_1s(if_id, ts_ms);

            CREATE TABLE IF NOT EXISTS app_net_metrics_10s (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_net_metrics_10s_if_ts ON app_net_metrics_10s(if_id, ts_ms);

            CREATE TABLE IF NOT EXISTS app_net_metrics_1m (
                ts_ms INTEGER NOT NULL,
                if_id TEXT NOT NULL,
                binary_id INTEGER NOT NULL,
                rx_bps INTEGER NOT NULL,
                tx_bps INTEGER NOT NULL,
                PRIMARY KEY (ts_ms, if_id, binary_id)
            );
            CREATE INDEX IF NOT EXISTS idx_app_net_metrics_1m_if_ts ON app_net_metrics_1m(if_id, ts_ms);

            PRAGMA user_version = 3;",
        )?;
    }

    if user_version < 4 {
        for suffix in ["1s", "10s", "1m"] {
            conn.execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS gpu_metrics_{suffix} (
                    ts_ms INTEGER NOT NULL,
                    gpu_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    vendor TEXT NOT NULL,
                    utilization_pct REAL NOT NULL,
                    engine_3d_pct REAL,
                    engine_copy_pct REAL,
                    engine_video_decode_pct REAL,
                    engine_video_encode_pct REAL,
                    engine_compute_pct REAL,
                    vram_used_bytes INTEGER NOT NULL,
                    vram_total_bytes INTEGER NOT NULL,
                    shared_mem_used_bytes INTEGER NOT NULL,
                    shared_mem_total_bytes INTEGER NOT NULL,
                    temp_c REAL,
                    temp_hotspot_c REAL,
                    power_w REAL,
                    power_limit_w REAL,
                    clock_core_mhz INTEGER,
                    clock_mem_mhz INTEGER,
                    fan_speed_pct REAL,
                    fan_rpm INTEGER,
                    PRIMARY KEY (ts_ms, gpu_id)
                );
                CREATE INDEX IF NOT EXISTS idx_gpu_metrics_{suffix}_id_ts ON gpu_metrics_{suffix}(gpu_id, ts_ms);"
            ))?;
        }

        for table in ["sys_metrics_1s", "sys_metrics_10s", "sys_metrics_1m"] {
            add_columns_if_missing(
                &conn,
                table,
                &[
                    ("gpu_vram_used_bytes", "INTEGER"),
                    ("gpu_vram_total_bytes", "INTEGER"),
                    ("gpu_power_w", "REAL"),
                ],
            )?;
        }

        for table in ["app_metrics_1s", "app_metrics_10s", "app_metrics_1m"] {
            add_columns_if_missing(&conn, table, &[("gpu_vram_bytes", "INTEGER")])?;
        }

        conn.execute_batch("PRAGMA user_version = 4;")?;
    }

    if user_version < 5 {
        conn.execute_batch(
            "DROP INDEX IF EXISTS idx_sys_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_sys_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_sys_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_app_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_app_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_app_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_disk_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_disk_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_disk_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_net_if_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_net_if_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_net_if_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_app_disk_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_app_disk_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_app_disk_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_app_net_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_app_net_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_app_net_metrics_1m_ts;
             DROP INDEX IF EXISTS idx_gpu_metrics_1s_ts;
             DROP INDEX IF EXISTS idx_gpu_metrics_10s_ts;
             DROP INDEX IF EXISTS idx_gpu_metrics_1m_ts;
             PRAGMA user_version = 5;",
        )?;
    }

    if user_version < 6 {
        migrate_app_tables_to_compact_layout(&conn)?;
        conn.execute_batch("PRAGMA user_version = 6;")?;
        reclaim_space_if_worthwhile(&conn);
    }

    if user_version < 7 {
        // Cold storage for older per-app history (see `archive.rs`). One row per
        // (tier, time slice); `tier` is the sampling interval in seconds.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_metrics_archive (
                tier INTEGER NOT NULL,
                chunk_start_ms INTEGER NOT NULL,
                chunk_end_ms INTEGER NOT NULL,
                row_count INTEGER NOT NULL,
                codec INTEGER NOT NULL,
                payload BLOB NOT NULL,
                PRIMARY KEY (tier, chunk_start_ms)
             );
             CREATE INDEX IF NOT EXISTS idx_app_metrics_archive_end
                ON app_metrics_archive(tier, chunk_end_ms);
             PRAGMA user_version = 7;",
        )?;
    }

    ensure_incremental_auto_vacuum(&conn);

    Ok(conn)
}

/// Archiving frees whole pages in the hot tables. With `auto_vacuum = INCREMENTAL` the service can
/// give them back to the OS (`PRAGMA incremental_vacuum`) instead of the file only ever growing.
/// Switching an existing database needs one `VACUUM`; it is retried on the next start if it fails.
fn ensure_incremental_auto_vacuum(conn: &Connection) {
    const INCREMENTAL: i64 = 2;
    let mode: i64 = conn
        .query_row("PRAGMA auto_vacuum;", [], |r| r.get(0))
        .unwrap_or(INCREMENTAL);
    if mode != INCREMENTAL {
        tracing::info!("switching metrics.db to incremental auto-vacuum (one-time compaction)");
        let _ = conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;");
    }
}

/// v6: rebuilds `app_metrics_{1s,10s,1m}` as `WITHOUT ROWID` tables that store CPU/GPU percent as
/// integer hundredths of a percent (`cpu_centi_pct`, `gpu_centi_pct`).
///
/// Why: with a rowid table SQLite keeps the data, a hidden rowid, and a *second* B-tree for the
/// `(ts_ms, binary_id)` primary key; `WITHOUT ROWID` makes the primary key the table itself. A REAL
/// is always 8 bytes on disk whereas small integers take 1-2, and 0.01 % is far below what the
/// UI shows. Measured on a real database this cut the 1s app table plus indexes by ~36 %.
///
/// The `(binary_id, ts_ms)` index is only used by the per-app "latest samples" query on the 1s
/// table, so it is kept there and dropped from the 10s/1m tables. Safe to re-run: a table that
/// already has `cpu_centi_pct` is skipped, and missing legacy columns fall back to defaults.
fn migrate_app_tables_to_compact_layout(conn: &Connection) -> Result<()> {
    for table in ["app_metrics_1s", "app_metrics_10s", "app_metrics_1m"] {
        let cols = table_columns(conn, table)?;
        if cols.contains("cpu_centi_pct") {
            continue;
        }
        let pick = |name: &str, expr: &str, default: &str| -> String {
            if cols.contains(name) {
                expr.to_string()
            } else {
                default.to_string()
            }
        };
        let cpu = pick("cpu_pct", "CAST(ROUND(cpu_pct * 100.0) AS INTEGER)", "0");
        let gpu = pick("gpu_pct", "CAST(ROUND(gpu_pct * 100.0) AS INTEGER)", "NULL");
        let mem = pick("mem_bytes", "mem_bytes", "0");
        let disk_r = pick("disk_read_bps", "disk_read_bps", "0");
        let disk_w = pick("disk_write_bps", "disk_write_bps", "0");
        let net_rx = pick("net_rx_bps", "net_rx_bps", "0");
        let net_tx = pick("net_tx_bps", "net_tx_bps", "0");
        let inst = pick("instance_count", "instance_count", "0");
        let vram = pick("gpu_vram_bytes", "gpu_vram_bytes", "NULL");
        let tmp = format!("{table}_v6");

        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&format!(
            "DROP TABLE IF EXISTS {tmp};
             CREATE TABLE {tmp} (
                ts_ms INTEGER NOT NULL,
                binary_id INTEGER NOT NULL,
                cpu_centi_pct INTEGER NOT NULL,
                mem_bytes INTEGER NOT NULL,
                disk_read_bps INTEGER NOT NULL,
                disk_write_bps INTEGER NOT NULL,
                net_rx_bps INTEGER NOT NULL,
                net_tx_bps INTEGER NOT NULL,
                gpu_centi_pct INTEGER,
                instance_count INTEGER NOT NULL,
                gpu_vram_bytes INTEGER,
                PRIMARY KEY (ts_ms, binary_id)
             ) WITHOUT ROWID;"
        ))?;
        if !cols.is_empty() {
            tx.execute_batch(&format!(
                "INSERT INTO {tmp} (
                    ts_ms, binary_id, cpu_centi_pct, mem_bytes, disk_read_bps, disk_write_bps,
                    net_rx_bps, net_tx_bps, gpu_centi_pct, instance_count, gpu_vram_bytes
                 )
                 SELECT ts_ms, binary_id, {cpu}, {mem}, {disk_r}, {disk_w},
                        {net_rx}, {net_tx}, {gpu}, {inst}, {vram}
                 FROM {table};"
            ))?;
        }
        tx.execute_batch(&format!(
            "DROP TABLE IF EXISTS {table};
             ALTER TABLE {tmp} RENAME TO {table};"
        ))?;
        if table == "app_metrics_1s" {
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_app_metrics_1s_bin_ts
                 ON app_metrics_1s(binary_id, ts_ms);",
            )?;
        }
        tx.commit()?;
    }
    Ok(())
}

/// After a big rebuild the dropped pages sit in the file's free list; `VACUUM` hands them back
/// to the OS. Only worth the pause when a meaningful share of the file is free. Best effort.
fn reclaim_space_if_worthwhile(conn: &Connection) {
    let get = |pragma: &str| -> i64 {
        conn.query_row(&format!("PRAGMA {pragma};"), [], |r| r.get(0))
            .unwrap_or(0)
    };
    let (page_size, free, total) = (get("page_size"), get("freelist_count"), get("page_count"));
    if free * page_size >= 16 * 1024 * 1024 && free * 5 >= total {
        tracing::info!(
            free_mb = free * page_size / (1024 * 1024),
            "compacting metrics.db after storage layout migration"
        );
        let _ = conn.execute_batch("VACUUM;");
    }
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
}

pub fn open_events_db(path: &Path) -> Result<Connection> {
    let conn = open_wal_connection(path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS security_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            ts_ms INTEGER NOT NULL,
            event_type TEXT NOT NULL,
            binary_id INTEGER,
            pid INTEGER,
            parent_pid INTEGER,
            severity TEXT NOT NULL,
            summary TEXT NOT NULL,
            details_json TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_security_events_ts ON security_events(ts_ms);
        CREATE INDEX IF NOT EXISTS idx_security_events_type ON security_events(event_type);
        CREATE INDEX IF NOT EXISTS idx_security_events_binary ON security_events(binary_id);",
    )?;

    let user_version: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
    if user_version < 1 {
        // Opt-in file access history (kernel ETW FileIo), one row per process+path per flush.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS file_access_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts_ms INTEGER NOT NULL,
                pid INTEGER NOT NULL,
                binary_id INTEGER,
                process_name TEXT NOT NULL,
                path TEXT NOT NULL,
                ops INTEGER NOT NULL,
                read_bytes INTEGER NOT NULL DEFAULT 0,
                write_bytes INTEGER NOT NULL DEFAULT 0,
                event_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_file_access_ts ON file_access_history(ts_ms);
            CREATE INDEX IF NOT EXISTS idx_file_access_binary ON file_access_history(binary_id, ts_ms);
            PRAGMA user_version = 1;",
        )?;
    }
    Ok(conn)
}
