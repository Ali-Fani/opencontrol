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

    Ok(conn)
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
    Ok(conn)
}
