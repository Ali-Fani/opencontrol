use std::collections::HashMap;

use chrono::Utc;
use opencontrol_common::config::RetentionConfig;
use opencontrol_common::models::{
    AppAggregate, AppDiskMetricSample, AppMetricSample, AppNetMetricSample, AppRule, BinaryDetail,
    BinaryInfo, BinaryUpsertOutcome, DiskSample, EventType, GpuDeviceSample, NetIfSample,
    SecurityEvent, Severity, SortMetric, SystemSample, TimelinePin,
};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Value};

use crate::{Result, Storage};

const ONE_HOUR_MS: i64 = 3_600_000;
const ONE_DAY_MS: i64 = 86_400_000;

fn row_to_binary_info(row: &Row<'_>) -> rusqlite::Result<BinaryInfo> {
    let file_size: Option<i64> = row.get(4)?;
    let is_signed: i64 = row.get(9)?;
    Ok(BinaryInfo {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        sha256: row.get(3)?,
        file_size: file_size.map(|v| v.max(0) as u64),
        company: row.get(5)?,
        description: row.get(6)?,
        file_version: row.get(7)?,
        signer_cn: row.get(8)?,
        is_signed: is_signed != 0,
        first_seen_ms: row.get(10)?,
        last_seen_ms: row.get(11)?,
    })
}

fn row_to_system_sample(row: &Row<'_>) -> rusqlite::Result<SystemSample> {
    let cpu_pct: f64 = row.get(1)?;
    let mem_used: i64 = row.get(2)?;
    let mem_total: i64 = row.get(3)?;
    let disk_read: i64 = row.get(4)?;
    let disk_write: i64 = row.get(5)?;
    let net_rx: i64 = row.get(6)?;
    let net_tx: i64 = row.get(7)?;
    let gpu_pct: Option<f64> = row.get(8)?;
    let temp_cpu_c: Option<f64> = row.get(9)?;
    let temp_gpu_c: Option<f64> = row.get(10)?;
    let process_count: i64 = row.get(11)?;
    let gpu_vram_used: Option<i64> = row.get(12)?;
    let gpu_vram_total: Option<i64> = row.get(13)?;
    let gpu_power_w: Option<f64> = row.get(14)?;

    Ok(SystemSample {
        ts_ms: row.get(0)?,
        cpu_pct: cpu_pct as f32,
        mem_used_bytes: mem_used.max(0) as u64,
        mem_total_bytes: mem_total.max(0) as u64,
        disk_read_bps: disk_read.max(0) as u64,
        disk_write_bps: disk_write.max(0) as u64,
        net_rx_bps: net_rx.max(0) as u64,
        net_tx_bps: net_tx.max(0) as u64,
        gpu_pct: gpu_pct.map(|v| v as f32),
        temp_cpu_c: temp_cpu_c.map(|v| v as f32),
        temp_gpu_c: temp_gpu_c.map(|v| v as f32),
        gpu_vram_used_bytes: gpu_vram_used.map(|v| v.max(0) as u64),
        gpu_vram_total_bytes: gpu_vram_total.map(|v| v.max(0) as u64),
        gpu_power_w: gpu_power_w.map(|v| v as f32),
        process_count: process_count.clamp(0, u32::MAX as i64) as u32,
    })
}

/// App CPU/GPU percent is stored as integer hundredths of a percent (see migration v6).
fn to_centi(v: f32) -> i64 {
    if v.is_finite() {
        (f64::from(v) * 100.0).round() as i64
    } else {
        0
    }
}

fn row_to_app_sample(row: &Row<'_>) -> rusqlite::Result<AppMetricSample> {
    let cpu_centi: i64 = row.get(2)?;
    let mem_bytes: i64 = row.get(3)?;
    let disk_read: i64 = row.get(4)?;
    let disk_write: i64 = row.get(5)?;
    let net_rx: i64 = row.get(6)?;
    let net_tx: i64 = row.get(7)?;
    let gpu_centi: Option<i64> = row.get(8)?;
    let instance_count: i64 = row.get(9)?;
    let gpu_vram_bytes: Option<i64> = row.get(10)?;

    Ok(AppMetricSample {
        ts_ms: row.get(0)?,
        binary_id: row.get(1)?,
        cpu_pct: cpu_centi as f32 / 100.0,
        mem_bytes: mem_bytes.max(0) as u64,
        disk_read_bps: disk_read.max(0) as u64,
        disk_write_bps: disk_write.max(0) as u64,
        net_rx_bps: net_rx.max(0) as u64,
        net_tx_bps: net_tx.max(0) as u64,
        gpu_pct: gpu_centi.map(|v| v as f32 / 100.0),
        gpu_vram_bytes: gpu_vram_bytes.map(|v| v.max(0) as u64),
        instance_count: instance_count.clamp(0, u32::MAX as i64) as u32,
    })
}

fn row_to_security_event(row: &Row<'_>) -> rusqlite::Result<SecurityEvent> {
    let event_type_str: String = row.get(2)?;
    let pid: Option<i64> = row.get(4)?;
    let parent_pid: Option<i64> = row.get(5)?;
    let severity_str: String = row.get(6)?;

    Ok(SecurityEvent {
        id: row.get(0)?,
        ts_ms: row.get(1)?,
        event_type: EventType::from_str(&event_type_str).unwrap_or(EventType::ProcessStart),
        binary_id: row.get(3)?,
        pid: pid.map(|v| v.clamp(0, u32::MAX as i64) as u32),
        parent_pid: parent_pid.map(|v| v.clamp(0, u32::MAX as i64) as u32),
        severity: Severity::from_str(&severity_str),
        summary: row.get(7)?,
        details_json: row.get(8)?,
    })
}

fn select_sys_table(span_ms: i64) -> &'static str {
    if span_ms <= ONE_HOUR_MS {
        "sys_metrics_1s"
    } else if span_ms <= 24 * ONE_HOUR_MS {
        "sys_metrics_10s"
    } else {
        "sys_metrics_1m"
    }
}

fn select_app_table(span_ms: i64) -> (&'static str, i64) {
    if span_ms <= ONE_HOUR_MS {
        ("app_metrics_1s", 1)
    } else if span_ms <= 24 * ONE_HOUR_MS {
        ("app_metrics_10s", 10)
    } else {
        ("app_metrics_1m", 60)
    }
}

fn query_sys_table(
    conn: &Connection,
    table: &str,
    from_ms: i64,
    to_ms: i64,
) -> Result<Vec<SystemSample>> {
    let sql = format!(
        "SELECT ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                gpu_pct, temp_cpu_c, temp_gpu_c, process_count,
                gpu_vram_used_bytes, gpu_vram_total_bytes, gpu_power_w
         FROM {table}
         WHERE ts_ms >= ?1 AND ts_ms <= ?2
         ORDER BY ts_ms ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![from_ms, to_ms], row_to_system_sample)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

fn downsample_vec<T: Clone>(samples: Vec<T>, max_points: usize) -> Vec<T> {
    if max_points == 0 || samples.len() <= max_points {
        return samples;
    }
    if max_points == 1 {
        return vec![samples.into_iter().last().unwrap()];
    }
    let len = samples.len();
    let mut result = Vec::with_capacity(max_points);
    for i in 0..max_points {
        let idx = i * (len - 1) / (max_points - 1);
        result.push(samples[idx].clone());
    }
    result
}

fn downsample_samples(samples: Vec<SystemSample>, max_points: usize) -> Vec<SystemSample> {
    downsample_vec(samples, max_points)
}

fn downsample_grouped_by_device<T: Clone, F, K>(
    samples: Vec<T>,
    max_points: usize,
    key_fn: F,
    ts_fn: K,
) -> Vec<T>
where
    F: Fn(&T) -> &str,
    K: Fn(&T) -> i64,
{
    if max_points == 0 || samples.is_empty() {
        return samples;
    }
    let mut groups: HashMap<String, Vec<T>> = HashMap::new();
    for s in samples {
        groups.entry(key_fn(&s).to_string()).or_default().push(s);
    }
    let mut out = Vec::new();
    for (_id, group) in groups {
        out.extend(downsample_vec(group, max_points));
    }
    out.sort_by(|a, b| ts_fn(a).cmp(&ts_fn(b)).then_with(|| key_fn(a).cmp(key_fn(b))));
    out
}

fn select_table_for_span<'a>(
    span_ms: i64,
    t1s: &'a str,
    t10s: &'a str,
    t1m: &'a str,
) -> &'a str {
    if span_ms <= ONE_HOUR_MS {
        t1s
    } else if span_ms <= 24 * ONE_HOUR_MS {
        t10s
    } else {
        t1m
    }
}

fn query_disk_table(
    conn: &Connection,
    table: &str,
    from_ms: i64,
    to_ms: i64,
    disk_id: Option<&str>,
) -> Result<Vec<DiskSample>> {
    let mut out = Vec::new();
    if let Some(id) = disk_id {
        let sql = format!(
            "SELECT ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2 AND disk_id = ?3
             ORDER BY ts_ms ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms, id], |row| {
            let read_bps: i64 = row.get(3)?;
            let write_bps: i64 = row.get(4)?;
            let is_raid_virtual: i64 = row.get(6)?;
            Ok(DiskSample {
                ts_ms: row.get(0)?,
                disk_id: row.get(1)?,
                label: row.get(2)?,
                read_bps: read_bps.max(0) as u64,
                write_bps: write_bps.max(0) as u64,
                raid_group: row.get(5)?,
                is_raid_virtual: is_raid_virtual != 0,
            })
        })?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let sql = format!(
            "SELECT ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2
             ORDER BY ts_ms ASC, disk_id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms], |row| {
            let read_bps: i64 = row.get(3)?;
            let write_bps: i64 = row.get(4)?;
            let is_raid_virtual: i64 = row.get(6)?;
            Ok(DiskSample {
                ts_ms: row.get(0)?,
                disk_id: row.get(1)?,
                label: row.get(2)?,
                read_bps: read_bps.max(0) as u64,
                write_bps: write_bps.max(0) as u64,
                raid_group: row.get(5)?,
                is_raid_virtual: is_raid_virtual != 0,
            })
        })?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

fn query_net_if_table(
    conn: &Connection,
    table: &str,
    from_ms: i64,
    to_ms: i64,
    if_id: Option<&str>,
) -> Result<Vec<NetIfSample>> {
    let mut out = Vec::new();
    if let Some(id) = if_id {
        let sql = format!(
            "SELECT ts_ms, if_id, label, rx_bps, tx_bps
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2 AND if_id = ?3
             ORDER BY ts_ms ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms, id], |row| {
            let rx_bps: i64 = row.get(3)?;
            let tx_bps: i64 = row.get(4)?;
            Ok(NetIfSample {
                ts_ms: row.get(0)?,
                if_id: row.get(1)?,
                label: row.get(2)?,
                rx_bps: rx_bps.max(0) as u64,
                tx_bps: tx_bps.max(0) as u64,
                parent_if_id: None,
                if_kind: None,
                description: None,
            })
        })?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let sql = format!(
            "SELECT ts_ms, if_id, label, rx_bps, tx_bps
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2
             ORDER BY ts_ms ASC, if_id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms], |row| {
            let rx_bps: i64 = row.get(3)?;
            let tx_bps: i64 = row.get(4)?;
            Ok(NetIfSample {
                ts_ms: row.get(0)?,
                if_id: row.get(1)?,
                label: row.get(2)?,
                rx_bps: rx_bps.max(0) as u64,
                tx_bps: tx_bps.max(0) as u64,
                parent_if_id: None,
                if_kind: None,
                description: None,
            })
        })?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

fn row_to_gpu_sample(row: &Row<'_>) -> rusqlite::Result<GpuDeviceSample> {
    let utilization_pct: f64 = row.get(4)?;
    let engine_3d_pct: Option<f64> = row.get(5)?;
    let engine_copy_pct: Option<f64> = row.get(6)?;
    let engine_video_decode_pct: Option<f64> = row.get(7)?;
    let engine_video_encode_pct: Option<f64> = row.get(8)?;
    let engine_compute_pct: Option<f64> = row.get(9)?;
    let vram_used_bytes: i64 = row.get(10)?;
    let vram_total_bytes: i64 = row.get(11)?;
    let shared_mem_used_bytes: i64 = row.get(12)?;
    let shared_mem_total_bytes: i64 = row.get(13)?;
    let temp_c: Option<f64> = row.get(14)?;
    let temp_hotspot_c: Option<f64> = row.get(15)?;
    let power_w: Option<f64> = row.get(16)?;
    let power_limit_w: Option<f64> = row.get(17)?;
    let clock_core_mhz: Option<i64> = row.get(18)?;
    let clock_mem_mhz: Option<i64> = row.get(19)?;
    let fan_speed_pct: Option<f64> = row.get(20)?;
    let fan_rpm: Option<i64> = row.get(21)?;

    Ok(GpuDeviceSample {
        ts_ms: row.get(0)?,
        gpu_id: row.get(1)?,
        name: row.get(2)?,
        vendor: row.get(3)?,
        utilization_pct: utilization_pct as f32,
        engine_3d_pct: engine_3d_pct.map(|v| v as f32),
        engine_copy_pct: engine_copy_pct.map(|v| v as f32),
        engine_video_decode_pct: engine_video_decode_pct.map(|v| v as f32),
        engine_video_encode_pct: engine_video_encode_pct.map(|v| v as f32),
        engine_compute_pct: engine_compute_pct.map(|v| v as f32),
        vram_used_bytes: vram_used_bytes.max(0) as u64,
        vram_total_bytes: vram_total_bytes.max(0) as u64,
        shared_mem_used_bytes: shared_mem_used_bytes.max(0) as u64,
        shared_mem_total_bytes: shared_mem_total_bytes.max(0) as u64,
        temp_c: temp_c.map(|v| v as f32),
        temp_hotspot_c: temp_hotspot_c.map(|v| v as f32),
        power_w: power_w.map(|v| v as f32),
        power_limit_w: power_limit_w.map(|v| v as f32),
        clock_core_mhz: clock_core_mhz.map(|v| v.clamp(0, u32::MAX as i64) as u32),
        clock_mem_mhz: clock_mem_mhz.map(|v| v.clamp(0, u32::MAX as i64) as u32),
        fan_speed_pct: fan_speed_pct.map(|v| v as f32),
        fan_rpm: fan_rpm.map(|v| v.clamp(0, u32::MAX as i64) as u32),
    })
}

fn query_gpu_table(
    conn: &Connection,
    table: &str,
    from_ms: i64,
    to_ms: i64,
    gpu_id: Option<&str>,
) -> Result<Vec<GpuDeviceSample>> {
    const COLS: &str = "ts_ms, gpu_id, name, vendor, utilization_pct,
        engine_3d_pct, engine_copy_pct, engine_video_decode_pct,
        engine_video_encode_pct, engine_compute_pct,
        vram_used_bytes, vram_total_bytes, shared_mem_used_bytes, shared_mem_total_bytes,
        temp_c, temp_hotspot_c, power_w, power_limit_w,
        clock_core_mhz, clock_mem_mhz, fan_speed_pct, fan_rpm";
    let mut out = Vec::new();
    if let Some(id) = gpu_id {
        let sql = format!(
            "SELECT {COLS}
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2 AND gpu_id = ?3
             ORDER BY ts_ms ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms, id], row_to_gpu_sample)?;
        for r in rows {
            out.push(r?);
        }
    } else {
        let sql = format!(
            "SELECT {COLS}
             FROM {table}
             WHERE ts_ms >= ?1 AND ts_ms <= ?2
             ORDER BY ts_ms ASC, gpu_id ASC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![from_ms, to_ms], row_to_gpu_sample)?;
        for r in rows {
            out.push(r?);
        }
    }
    Ok(out)
}

struct RawAppAggregate {
    binary_id: i64,
    avg_cpu_pct: f32,
    max_cpu_pct: f32,
    avg_mem_bytes: u64,
    max_mem_bytes: u64,
    total_disk_read_bytes: u64,
    total_disk_write_bytes: u64,
    total_net_rx_bytes: u64,
    total_net_tx_bytes: u64,
    avg_gpu_pct: f32,
    max_gpu_pct: f32,
    avg_gpu_vram_bytes: u64,
    max_gpu_vram_bytes: u64,
    max_instance_count: u32,
}

/// Running totals for one app. Hot-table rows (summed in SQL) and rows decoded from compressed
/// chunks merge into the same totals, so a window gives the same answer no matter where each
/// sample currently lives.
#[derive(Default)]
struct AppPartial {
    rows: i128,
    cpu_sum: i128,
    cpu_max: i64,
    mem_sum: i128,
    mem_max: i64,
    disk_read: i128,
    disk_write: i128,
    net_rx: i128,
    net_tx: i128,
    gpu_rows: i128,
    gpu_sum: i128,
    gpu_max: i64,
    vram_rows: i128,
    vram_sum: i128,
    vram_max: i64,
    inst_max: i64,
}

impl AppPartial {
    fn add_archived(&mut self, r: &crate::archive::ArchivedRow) {
        self.rows += 1;
        self.cpu_sum += i128::from(r.cpu_centi_pct);
        self.cpu_max = self.cpu_max.max(r.cpu_centi_pct);
        self.mem_sum += i128::from(r.mem_bytes);
        self.mem_max = self.mem_max.max(r.mem_bytes);
        self.disk_read += i128::from(r.disk_read_bps);
        self.disk_write += i128::from(r.disk_write_bps);
        self.net_rx += i128::from(r.net_rx_bps);
        self.net_tx += i128::from(r.net_tx_bps);
        if let Some(g) = r.gpu_centi_pct {
            self.gpu_rows += 1;
            self.gpu_sum += i128::from(g);
            self.gpu_max = self.gpu_max.max(g);
        }
        if let Some(v) = r.gpu_vram_bytes {
            self.vram_rows += 1;
            self.vram_sum += i128::from(v);
            self.vram_max = self.vram_max.max(v);
        }
        self.inst_max = self.inst_max.max(r.instance_count);
    }

    /// Adds one pre-aggregated row of the hot-table query in [`query_app_aggregates`].
    fn add_sql_row(&mut self, row: &Row<'_>) -> rusqlite::Result<()> {
        self.rows += i128::from(row.get::<_, i64>(1)?);
        self.cpu_sum += i128::from(row.get::<_, i64>(2)?);
        self.cpu_max = self.cpu_max.max(row.get(3)?);
        self.mem_sum += i128::from(row.get::<_, i64>(4)?);
        self.mem_max = self.mem_max.max(row.get(5)?);
        self.disk_read += i128::from(row.get::<_, i64>(6)?);
        self.disk_write += i128::from(row.get::<_, i64>(7)?);
        self.net_rx += i128::from(row.get::<_, i64>(8)?);
        self.net_tx += i128::from(row.get::<_, i64>(9)?);
        self.gpu_rows += i128::from(row.get::<_, i64>(10)?);
        self.gpu_sum += i128::from(row.get::<_, i64>(11)?);
        self.gpu_max = self.gpu_max.max(row.get(12)?);
        self.vram_rows += i128::from(row.get::<_, i64>(13)?);
        self.vram_sum += i128::from(row.get::<_, i64>(14)?);
        self.vram_max = self.vram_max.max(row.get(15)?);
        self.inst_max = self.inst_max.max(row.get(16)?);
        Ok(())
    }

    fn finish(&self, binary_id: i64, interval_secs: i64) -> RawAppAggregate {
        let rows = self.rows.max(1);
        let per_sec = |sum: i128| (sum * i128::from(interval_secs)).clamp(0, i128::from(u64::MAX)) as u64;
        RawAppAggregate {
            binary_id,
            avg_cpu_pct: (self.cpu_sum as f64 / rows as f64 / 100.0) as f32,
            max_cpu_pct: (self.cpu_max as f64 / 100.0) as f32,
            avg_mem_bytes: (self.mem_sum / rows).max(0) as u64,
            max_mem_bytes: self.mem_max.max(0) as u64,
            total_disk_read_bytes: per_sec(self.disk_read),
            total_disk_write_bytes: per_sec(self.disk_write),
            total_net_rx_bytes: per_sec(self.net_rx),
            total_net_tx_bytes: per_sec(self.net_tx),
            avg_gpu_pct: if self.gpu_rows > 0 {
                (self.gpu_sum as f64 / self.gpu_rows as f64 / 100.0) as f32
            } else {
                0.0
            },
            max_gpu_pct: (self.gpu_max as f64 / 100.0) as f32,
            avg_gpu_vram_bytes: if self.vram_rows > 0 {
                (self.vram_sum / self.vram_rows).max(0) as u64
            } else {
                0
            },
            max_gpu_vram_bytes: self.vram_max.max(0) as u64,
            max_instance_count: self.inst_max.clamp(0, i64::from(u32::MAX)) as u32,
        }
    }
}

fn query_app_aggregates(
    conn: &Connection,
    table: &str,
    interval_secs: i64,
    from_ms: i64,
    to_ms: i64,
    sort_by: SortMetric,
    limit: usize,
) -> Result<Vec<RawAppAggregate>> {
    let mut partials: HashMap<i64, AppPartial> = HashMap::new();

    // Hot rows: one SQL pass of per-app sums/maxima (a few hundred groups at most).
    let sql = format!(
        "SELECT binary_id,
                COUNT(*),
                COALESCE(SUM(cpu_centi_pct), 0), COALESCE(MAX(cpu_centi_pct), 0),
                COALESCE(SUM(mem_bytes), 0), COALESCE(MAX(mem_bytes), 0),
                COALESCE(SUM(disk_read_bps), 0), COALESCE(SUM(disk_write_bps), 0),
                COALESCE(SUM(net_rx_bps), 0), COALESCE(SUM(net_tx_bps), 0),
                COUNT(gpu_centi_pct), COALESCE(SUM(gpu_centi_pct), 0), COALESCE(MAX(gpu_centi_pct), 0),
                COUNT(gpu_vram_bytes), COALESCE(SUM(gpu_vram_bytes), 0), COALESCE(MAX(gpu_vram_bytes), 0),
                COALESCE(MAX(instance_count), 0)
         FROM {table}
         WHERE ts_ms >= ?1 AND ts_ms <= ?2
         GROUP BY binary_id"
    );
    {
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params![from_ms, to_ms])?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            partials.entry(id).or_default().add_sql_row(row)?;
        }
    }

    // Older rows that were moved into compressed chunks.
    crate::archive::for_each_archived_row(conn, interval_secs, from_ms, to_ms, |r| {
        partials.entry(r.binary_id).or_default().add_archived(r);
    })?;

    let mut out: Vec<RawAppAggregate> = partials
        .iter()
        .map(|(id, p)| p.finish(*id, interval_secs))
        .collect();
    out.sort_by(|a, b| {
        let ord = match sort_by {
            SortMetric::Cpu => b.avg_cpu_pct.total_cmp(&a.avg_cpu_pct),
            SortMetric::Mem => b.avg_mem_bytes.cmp(&a.avg_mem_bytes),
            SortMetric::Disk => (b.total_disk_read_bytes + b.total_disk_write_bytes)
                .cmp(&(a.total_disk_read_bytes + a.total_disk_write_bytes)),
            SortMetric::Net => (b.total_net_rx_bytes + b.total_net_tx_bytes)
                .cmp(&(a.total_net_rx_bytes + a.total_net_tx_bytes)),
            SortMetric::Gpu => b
                .avg_gpu_pct
                .total_cmp(&a.avg_gpu_pct)
                .then(b.avg_gpu_vram_bytes.cmp(&a.avg_gpu_vram_bytes)),
            SortMetric::GpuVram => b
                .avg_gpu_vram_bytes
                .cmp(&a.avg_gpu_vram_bytes)
                .then(b.avg_gpu_pct.total_cmp(&a.avg_gpu_pct)),
        };
        ord.then(a.binary_id.cmp(&b.binary_id))
    });
    out.truncate(limit);
    Ok(out)
}

impl Storage {
    /// Insert or update a binary record by path, detecting `FirstSeen`, `HashChanged`, or `Existing`.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_binary(
        &self,
        path: &str,
        name: &str,
        sha256: Option<&str>,
        file_size: Option<u64>,
        company: Option<&str>,
        description: Option<&str>,
        file_version: Option<&str>,
        signer_cn: Option<&str>,
        is_signed: bool,
        ts_ms: i64,
    ) -> Result<(i64, BinaryUpsertOutcome)> {
        let conn = self.lock_metadata()?;

        let existing: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT id, sha256 FROM binaries WHERE path = ?1",
                params![path],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        let file_size_i64 = file_size.map(|v| v as i64);
        let is_signed_i64 = i64::from(is_signed);

        if let Some(cn) = signer_cn {
            conn.execute(
                "INSERT INTO publishers (signer_cn, trust_status, first_seen_ms, last_seen_ms)
                 VALUES (?1, 'unknown', ?2, ?2)
                 ON CONFLICT(signer_cn) DO UPDATE SET last_seen_ms = MAX(last_seen_ms, excluded.last_seen_ms)",
                params![cn, ts_ms],
            )?;
        }

        match existing {
            None => {
                conn.execute(
                    "INSERT INTO binaries (
                        path, name, sha256, file_size, company, description,
                        file_version, signer_cn, is_signed, first_seen_ms, last_seen_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                    params![
                        path,
                        name,
                        sha256,
                        file_size_i64,
                        company,
                        description,
                        file_version,
                        signer_cn,
                        is_signed_i64,
                        ts_ms,
                    ],
                )?;
                let id = conn.last_insert_rowid();
                self.stats.inc_binary();
                Ok((id, BinaryUpsertOutcome::FirstSeen))
            }
            Some((id, existing_sha256)) => {
                let outcome = match (existing_sha256.as_deref(), sha256) {
                    (Some(old), Some(new)) if old != new => BinaryUpsertOutcome::HashChanged,
                    _ => BinaryUpsertOutcome::Existing,
                };

                conn.execute(
                    "UPDATE binaries
                     SET name = ?2,
                         sha256 = COALESCE(?3, sha256),
                         file_size = COALESCE(?4, file_size),
                         company = COALESCE(?5, company),
                         description = COALESCE(?6, description),
                         file_version = COALESCE(?7, file_version),
                         signer_cn = COALESCE(?8, signer_cn),
                         is_signed = ?9,
                         last_seen_ms = MAX(last_seen_ms, ?10)
                     WHERE id = ?1",
                    params![
                        id,
                        name,
                        sha256,
                        file_size_i64,
                        company,
                        description,
                        file_version,
                        signer_cn,
                        is_signed_i64,
                        ts_ms,
                    ],
                )?;
                Ok((id, outcome))
            }
        }
    }

    /// Insert a single 1s system metric sample.
    pub fn insert_system_sample(&self, sample: &SystemSample) -> Result<()> {
        let conn = self.lock_metrics()?;
        conn.execute(
            "INSERT OR REPLACE INTO sys_metrics_1s (
                ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                gpu_pct, temp_cpu_c, temp_gpu_c, process_count,
                gpu_vram_used_bytes, gpu_vram_total_bytes, gpu_power_w
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                sample.ts_ms,
                sample.cpu_pct as f64,
                sample.mem_used_bytes as i64,
                sample.mem_total_bytes as i64,
                sample.disk_read_bps as i64,
                sample.disk_write_bps as i64,
                sample.net_rx_bps as i64,
                sample.net_tx_bps as i64,
                sample.gpu_pct.map(|v| v as f64),
                sample.temp_cpu_c.map(|v| v as f64),
                sample.temp_gpu_c.map(|v| v as f64),
                sample.process_count as i64,
                sample.gpu_vram_used_bytes.map(|v| v as i64),
                sample.gpu_vram_total_bytes.map(|v| v as i64),
                sample.gpu_power_w.map(|v| v as f64),
            ],
        )?;
        self.stats.add_sys_1s(1);
        Ok(())
    }

    /// Insert a batch of 1s per-app metric samples in a single transaction.
    pub fn insert_app_samples(&self, samples: &[AppMetricSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_metrics_1s (
                    ts_ms, binary_id, cpu_centi_pct, mem_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_centi_pct, instance_count, gpu_vram_bytes
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.binary_id,
                    to_centi(s.cpu_pct),
                    s.mem_bytes as i64,
                    s.disk_read_bps as i64,
                    s.disk_write_bps as i64,
                    s.net_rx_bps as i64,
                    s.net_tx_bps as i64,
                    s.gpu_pct.map(to_centi),
                    s.instance_count as i64,
                    s.gpu_vram_bytes.map(|v| v as i64),
                ])?;
            }
        }
        tx.commit()?;
        self.stats.add_app_1s(samples.len() as i64);
        Ok(())
    }

    /// Insert a batch of 1s per-GPU metric samples in a single transaction.
    pub fn insert_gpu_samples(&self, samples: &[GpuDeviceSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO gpu_metrics_1s (
                    ts_ms, gpu_id, name, vendor, utilization_pct,
                    engine_3d_pct, engine_copy_pct, engine_video_decode_pct,
                    engine_video_encode_pct, engine_compute_pct,
                    vram_used_bytes, vram_total_bytes,
                    shared_mem_used_bytes, shared_mem_total_bytes,
                    temp_c, temp_hotspot_c, power_w, power_limit_w,
                    clock_core_mhz, clock_mem_mhz, fan_speed_pct, fan_rpm
                ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
                    ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22
                )",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.gpu_id,
                    s.name,
                    s.vendor,
                    s.utilization_pct as f64,
                    s.engine_3d_pct.map(|v| v as f64),
                    s.engine_copy_pct.map(|v| v as f64),
                    s.engine_video_decode_pct.map(|v| v as f64),
                    s.engine_video_encode_pct.map(|v| v as f64),
                    s.engine_compute_pct.map(|v| v as f64),
                    s.vram_used_bytes as i64,
                    s.vram_total_bytes as i64,
                    s.shared_mem_used_bytes as i64,
                    s.shared_mem_total_bytes as i64,
                    s.temp_c.map(|v| v as f64),
                    s.temp_hotspot_c.map(|v| v as f64),
                    s.power_w.map(|v| v as f64),
                    s.power_limit_w.map(|v| v as f64),
                    s.clock_core_mhz.map(|v| v as i64),
                    s.clock_mem_mhz.map(|v| v as i64),
                    s.fan_speed_pct.map(|v| v as f64),
                    s.fan_rpm.map(|v| v as i64),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert a batch of 1s per-disk metric samples in a single transaction.
    pub fn insert_disk_samples(&self, samples: &[DiskSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO disk_metrics_1s (
                    ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.disk_id,
                    s.label,
                    s.read_bps as i64,
                    s.write_bps as i64,
                    s.raid_group.as_deref(),
                    i64::from(s.is_raid_virtual),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert a batch of 1s per-network-interface metric samples in a single transaction.
    pub fn insert_net_if_samples(&self, samples: &[NetIfSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO net_if_metrics_1s (
                    ts_ms, if_id, label, rx_bps, tx_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.if_id,
                    s.label,
                    s.rx_bps as i64,
                    s.tx_bps as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert a batch of 1s per-disk per-binary metric samples (from ETW) in a single transaction.
    pub fn insert_app_disk_samples(&self, samples: &[AppDiskMetricSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_disk_metrics_1s (
                    ts_ms, disk_id, binary_id, read_bps, write_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.disk_id,
                    s.binary_id,
                    s.read_bps as i64,
                    s.write_bps as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert a batch of 1s per-interface per-binary metric samples (from ETW) in a single transaction.
    pub fn insert_app_net_samples(&self, samples: &[AppNetMetricSample]) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_net_metrics_1s (
                    ts_ms, if_id, binary_id, rx_bps, tx_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in samples {
                stmt.execute(params![
                    s.ts_ms,
                    s.if_id,
                    s.binary_id,
                    s.rx_bps as i64,
                    s.tx_bps as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Insert all per-tick 1-second metrics (system, apps, disks, network interfaces, and ETW
    /// per-device app metrics) in a single SQLite transaction.
    pub fn insert_tick_metrics(
        &self,
        system: &SystemSample,
        apps: &[AppMetricSample],
        disks: &[DiskSample],
        net_ifs: &[NetIfSample],
        app_disks: &[AppDiskMetricSample],
        app_nets: &[AppNetMetricSample],
    ) -> Result<()> {
        let mut conn = self.lock_metrics()?;
        let tx = conn.transaction()?;

        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO sys_metrics_1s (
                    ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_pct, temp_cpu_c, temp_gpu_c, process_count,
                    gpu_vram_used_bytes, gpu_vram_total_bytes, gpu_power_w
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )?;
            stmt.execute(params![
                system.ts_ms,
                system.cpu_pct as f64,
                system.mem_used_bytes as i64,
                system.mem_total_bytes as i64,
                system.disk_read_bps as i64,
                system.disk_write_bps as i64,
                system.net_rx_bps as i64,
                system.net_tx_bps as i64,
                system.gpu_pct.map(|v| v as f64),
                system.temp_cpu_c.map(|v| v as f64),
                system.temp_gpu_c.map(|v| v as f64),
                system.process_count as i64,
                system.gpu_vram_used_bytes.map(|v| v as i64),
                system.gpu_vram_total_bytes.map(|v| v as i64),
                system.gpu_power_w.map(|v| v as f64),
            ])?;
        }

        if !apps.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_metrics_1s (
                    ts_ms, binary_id, cpu_centi_pct, mem_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_centi_pct, instance_count, gpu_vram_bytes
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for s in apps {
                stmt.execute(params![
                    s.ts_ms,
                    s.binary_id,
                    to_centi(s.cpu_pct),
                    s.mem_bytes as i64,
                    s.disk_read_bps as i64,
                    s.disk_write_bps as i64,
                    s.net_rx_bps as i64,
                    s.net_tx_bps as i64,
                    s.gpu_pct.map(to_centi),
                    s.instance_count as i64,
                    s.gpu_vram_bytes.map(|v| v as i64),
                ])?;
            }
        }

        if !disks.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO disk_metrics_1s (
                    ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for s in disks {
                stmt.execute(params![
                    s.ts_ms,
                    s.disk_id,
                    s.label,
                    s.read_bps as i64,
                    s.write_bps as i64,
                    s.raid_group.as_deref(),
                    i64::from(s.is_raid_virtual),
                ])?;
            }
        }

        if !net_ifs.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO net_if_metrics_1s (
                    ts_ms, if_id, label, rx_bps, tx_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in net_ifs {
                stmt.execute(params![
                    s.ts_ms,
                    s.if_id,
                    s.label,
                    s.rx_bps as i64,
                    s.tx_bps as i64,
                ])?;
            }
        }

        if !app_disks.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_disk_metrics_1s (
                    ts_ms, disk_id, binary_id, read_bps, write_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in app_disks {
                stmt.execute(params![
                    s.ts_ms,
                    s.disk_id,
                    s.binary_id,
                    s.read_bps as i64,
                    s.write_bps as i64,
                ])?;
            }
        }

        if !app_nets.is_empty() {
            let mut stmt = tx.prepare_cached(
                "INSERT OR REPLACE INTO app_net_metrics_1s (
                    ts_ms, if_id, binary_id, rx_bps, tx_bps
                ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for s in app_nets {
                stmt.execute(params![
                    s.ts_ms,
                    s.if_id,
                    s.binary_id,
                    s.rx_bps as i64,
                    s.tx_bps as i64,
                ])?;
            }
        }

        tx.commit()?;
        self.stats.add_sys_1s(1);
        self.stats.add_app_1s(apps.len() as i64);
        Ok(())
    }

    /// Batch-update `last_seen_ms` for binaries and their publishers in a single transaction.
    pub fn touch_binaries_batch(&self, touches: &[(i64, Option<String>, i64)]) -> Result<()> {
        if touches.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_metadata()?;
        let tx = conn.transaction()?;
        let mut publisher_ts: HashMap<&str, i64> = HashMap::new();
        {
            let mut stmt = tx.prepare_cached(
                "UPDATE binaries SET last_seen_ms = MAX(last_seen_ms, ?2) WHERE id = ?1",
            )?;
            for (binary_id, signer_cn, ts_ms) in touches {
                stmt.execute(params![binary_id, ts_ms])?;
                if let Some(cn) = signer_cn.as_deref()
                    && !cn.is_empty()
                {
                    publisher_ts
                        .entry(cn)
                        .and_modify(|prev| {
                            if *ts_ms > *prev {
                                *prev = *ts_ms;
                            }
                        })
                        .or_insert(*ts_ms);
                }
            }
        }
        if !publisher_ts.is_empty() {
            let mut pub_stmt = tx.prepare_cached(
                "UPDATE publishers SET last_seen_ms = MAX(last_seen_ms, ?2) WHERE signer_cn = ?1",
            )?;
            for (cn, ts_ms) in publisher_ts {
                pub_stmt.execute(params![cn, ts_ms])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Run a non-blocking passive WAL checkpoint on `metadata.db`.
    pub fn checkpoint_metadata_wal(&self) -> Result<()> {
        let conn = self.lock_metadata()?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(())
    }

    /// Insert a security event and return its assigned row ID.
    pub fn insert_event(&self, event: &SecurityEvent) -> Result<i64> {
        let conn = self.lock_events()?;
        conn.execute(
            "INSERT INTO security_events (
                ts_ms, event_type, binary_id, pid, parent_pid,
                severity, summary, details_json
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                event.ts_ms,
                event.event_type.as_str(),
                event.binary_id,
                event.pid.map(|v| v as i64),
                event.parent_pid.map(|v| v as i64),
                event.severity.as_str(),
                event.summary,
                event.details_json,
            ],
        )?;
        let id = conn.last_insert_rowid();
        self.stats.inc_event();
        Ok(id)
    }

    /// Query system metric history over `[from_ms, to_ms]`, auto-selecting `1s`, `10s`, or `1m`
    /// rollup tables based on span and falling back to `1s` if the rollup table is empty.
    pub fn query_system_history(
        &self,
        from_ms: i64,
        to_ms: i64,
        max_points: usize,
    ) -> Result<Vec<SystemSample>> {
        let conn = self.lock_metrics()?;
        let span_ms = (to_ms - from_ms).max(0);
        let preferred = select_sys_table(span_ms);

        let mut samples = query_sys_table(&conn, preferred, from_ms, to_ms)?;
        if samples.is_empty() && preferred != "sys_metrics_1s" {
            samples = query_sys_table(&conn, "sys_metrics_1s", from_ms, to_ms)?;
        }

        Ok(downsample_samples(samples, max_points))
    }

    /// Query per-disk metric history over `[from_ms, to_ms]`, optionally filtered to a single `disk_id`.
    pub fn query_disk_history(
        &self,
        from_ms: i64,
        to_ms: i64,
        disk_id: Option<&str>,
        max_points: usize,
    ) -> Result<Vec<DiskSample>> {
        let conn = self.lock_metrics()?;
        let span_ms = (to_ms - from_ms).max(0);
        let preferred = select_table_for_span(
            span_ms,
            "disk_metrics_1s",
            "disk_metrics_10s",
            "disk_metrics_1m",
        );

        let mut samples = query_disk_table(&conn, preferred, from_ms, to_ms, disk_id)?;
        if samples.is_empty() {
            for table in ["disk_metrics_1s", "disk_metrics_10s", "disk_metrics_1m"] {
                if table == preferred {
                    continue;
                }
                samples = query_disk_table(&conn, table, from_ms, to_ms, disk_id)?;
                if !samples.is_empty() {
                    break;
                }
            }
        } else if preferred == "disk_metrics_10s" && disk_id.is_none() {
            let present: std::collections::HashSet<String> =
                samples.iter().map(|s| s.disk_id.clone()).collect();
            let mut stmt = conn.prepare(
                "SELECT DISTINCT disk_id FROM disk_metrics_1s WHERE ts_ms >= ?1 AND ts_ms <= ?2",
            )?;
            let ids = stmt.query_map(params![from_ms, to_ms], |r| r.get::<_, String>(0))?;
            for id_res in ids {
                let id = id_res?;
                if !present.contains(&id) {
                    samples.extend(query_disk_table(
                        &conn,
                        "disk_metrics_1s",
                        from_ms,
                        to_ms,
                        Some(&id),
                    )?);
                }
            }
        }

        Ok(downsample_grouped_by_device(
            samples,
            max_points,
            |s| &s.disk_id,
            |s| s.ts_ms,
        ))
    }

    /// Query per-network-interface metric history over `[from_ms, to_ms]`, optionally filtered to `if_id`.
    pub fn query_net_if_history(
        &self,
        from_ms: i64,
        to_ms: i64,
        if_id: Option<&str>,
        max_points: usize,
    ) -> Result<Vec<NetIfSample>> {
        let conn = self.lock_metrics()?;
        let span_ms = (to_ms - from_ms).max(0);
        let preferred = select_table_for_span(
            span_ms,
            "net_if_metrics_1s",
            "net_if_metrics_10s",
            "net_if_metrics_1m",
        );

        let mut samples = query_net_if_table(&conn, preferred, from_ms, to_ms, if_id)?;
        if samples.is_empty() {
            for table in [
                "net_if_metrics_1s",
                "net_if_metrics_10s",
                "net_if_metrics_1m",
            ] {
                if table == preferred {
                    continue;
                }
                samples = query_net_if_table(&conn, table, from_ms, to_ms, if_id)?;
                if !samples.is_empty() {
                    break;
                }
            }
        } else if preferred == "net_if_metrics_10s" && if_id.is_none() {
            let present: std::collections::HashSet<String> =
                samples.iter().map(|s| s.if_id.clone()).collect();
            let mut stmt = conn.prepare(
                "SELECT DISTINCT if_id FROM net_if_metrics_1s WHERE ts_ms >= ?1 AND ts_ms <= ?2",
            )?;
            let ids = stmt.query_map(params![from_ms, to_ms], |r| r.get::<_, String>(0))?;
            for id_res in ids {
                let id = id_res?;
                if !present.contains(&id) {
                    samples.extend(query_net_if_table(
                        &conn,
                        "net_if_metrics_1s",
                        from_ms,
                        to_ms,
                        Some(&id),
                    )?);
                }
            }
        }

        Ok(downsample_grouped_by_device(
            samples,
            max_points,
            |s| &s.if_id,
            |s| s.ts_ms,
        ))
    }

    /// Query per-GPU metric history over `[from_ms, to_ms]`, optionally filtered to `gpu_id`.
    pub fn query_gpu_history(
        &self,
        from_ms: i64,
        to_ms: i64,
        gpu_id: Option<&str>,
        max_points: usize,
    ) -> Result<Vec<GpuDeviceSample>> {
        let conn = self.lock_metrics()?;
        let span_ms = (to_ms - from_ms).max(0);
        let preferred = select_table_for_span(
            span_ms,
            "gpu_metrics_1s",
            "gpu_metrics_10s",
            "gpu_metrics_1m",
        );

        let mut samples = query_gpu_table(&conn, preferred, from_ms, to_ms, gpu_id)?;
        if samples.is_empty() {
            for table in ["gpu_metrics_1s", "gpu_metrics_10s", "gpu_metrics_1m"] {
                if table == preferred {
                    continue;
                }
                samples = query_gpu_table(&conn, table, from_ms, to_ms, gpu_id)?;
                if !samples.is_empty() {
                    break;
                }
            }
        } else if preferred == "gpu_metrics_10s" && gpu_id.is_none() {
            let present: std::collections::HashSet<String> =
                samples.iter().map(|s| s.gpu_id.clone()).collect();
            let mut stmt = conn.prepare(
                "SELECT DISTINCT gpu_id FROM gpu_metrics_1s WHERE ts_ms >= ?1 AND ts_ms <= ?2",
            )?;
            let ids = stmt.query_map(params![from_ms, to_ms], |r| r.get::<_, String>(0))?;
            for id_res in ids {
                let id = id_res?;
                if !present.contains(&id) {
                    samples.extend(query_gpu_table(
                        &conn,
                        "gpu_metrics_1s",
                        from_ms,
                        to_ms,
                        Some(&id),
                    )?);
                }
            }
        }

        Ok(downsample_grouped_by_device(
            samples,
            max_points,
            |s| &s.gpu_id,
            |s| s.ts_ms,
        ))
    }

    /// Query top applications attributed to a specific physical `disk_id` over `[from_ms, to_ms]`.
    pub fn query_top_apps_for_disk(
        &self,
        from_ms: i64,
        to_ms: i64,
        disk_id: &str,
        limit: usize,
    ) -> Result<Vec<AppAggregate>> {
        self.query_top_apps_for_device(
            from_ms,
            to_ms,
            disk_id,
            limit,
            true,
        )
    }

    /// Query top applications attributed to a specific network `if_id` over `[from_ms, to_ms]`.
    pub fn query_top_apps_for_net_if(
        &self,
        from_ms: i64,
        to_ms: i64,
        if_id: &str,
        limit: usize,
    ) -> Result<Vec<AppAggregate>> {
        self.query_top_apps_for_device(
            from_ms,
            to_ms,
            if_id,
            limit,
            false,
        )
    }

    fn query_top_apps_for_device(
        &self,
        from_ms: i64,
        to_ms: i64,
        device_id: &str,
        limit: usize,
        is_disk: bool,
    ) -> Result<Vec<AppAggregate>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let span_ms = (to_ms - from_ms).max(0);
        let (t1s, t10s, t1m, id_col, col_a, col_b) = if is_disk {
            (
                "app_disk_metrics_1s",
                "app_disk_metrics_10s",
                "app_disk_metrics_1m",
                "disk_id",
                "read_bps",
                "write_bps",
            )
        } else {
            (
                "app_net_metrics_1s",
                "app_net_metrics_10s",
                "app_net_metrics_1m",
                "if_id",
                "rx_bps",
                "tx_bps",
            )
        };
        let (preferred_table, interval_secs) = if span_ms <= ONE_HOUR_MS {
            (t1s, 1i64)
        } else if span_ms <= 24 * ONE_HOUR_MS {
            (t10s, 10i64)
        } else {
            (t1m, 60i64)
        };

        let run_query = |conn: &Connection, table: &str, secs: i64| -> Result<Vec<RawAppAggregate>> {
            let sql = format!(
                "SELECT binary_id,
                        COALESCE(SUM({col_a}), 0) * ?4 AS total_a,
                        COALESCE(SUM({col_b}), 0) * ?4 AS total_b
                 FROM {table}
                 WHERE ts_ms >= ?1 AND ts_ms <= ?2 AND {id_col} = ?3
                 GROUP BY binary_id
                 ORDER BY (total_a + total_b) DESC, binary_id ASC
                 LIMIT ?5"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(
                params![from_ms, to_ms, device_id, secs, limit as i64],
                |row| {
                    let a: i64 = row.get(1)?;
                    let b: i64 = row.get(2)?;
                    let va = a.max(0) as u64;
                    let vb = b.max(0) as u64;
                    Ok(RawAppAggregate {
                        binary_id: row.get(0)?,
                        avg_cpu_pct: 0.0,
                        max_cpu_pct: 0.0,
                        avg_mem_bytes: 0,
                        max_mem_bytes: 0,
                        total_disk_read_bytes: if is_disk { va } else { 0 },
                        total_disk_write_bytes: if is_disk { vb } else { 0 },
                        total_net_rx_bytes: if is_disk { 0 } else { va },
                        total_net_tx_bytes: if is_disk { 0 } else { vb },
                        avg_gpu_pct: 0.0,
                        max_gpu_pct: 0.0,
                        avg_gpu_vram_bytes: 0,
                        max_gpu_vram_bytes: 0,
                        max_instance_count: 1,
                    })
                },
            )?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            Ok(out)
        };

        let raw_aggs = {
            let conn = self.lock_metrics()?;
            let mut aggs = run_query(&conn, preferred_table, interval_secs)?;
            if aggs.is_empty() && preferred_table != t1s {
                aggs = run_query(&conn, t1s, 1)?;
            }
            aggs
        };

        self.attach_binary_metadata(raw_aggs)
    }

    fn attach_binary_metadata(&self, raw_aggs: Vec<RawAppAggregate>) -> Result<Vec<AppAggregate>> {
        if raw_aggs.is_empty() {
            return Ok(Vec::new());
        }

        let meta_map = {
            let conn = self.lock_metadata()?;
            let placeholders: Vec<String> = (1..=raw_aggs.len()).map(|i| format!("?{i}")).collect();
            let sql = format!(
                "SELECT id, path, name, sha256, file_size, company, description,
                        file_version, signer_cn, is_signed, first_seen_ms, last_seen_ms
                 FROM binaries
                 WHERE id IN ({})",
                placeholders.join(", ")
            );
            let mut stmt = conn.prepare(&sql)?;
            let params_vec: Vec<Value> = raw_aggs
                .iter()
                .map(|a| Value::Integer(a.binary_id))
                .collect();
            let rows = stmt.query_map(rusqlite::params_from_iter(params_vec), row_to_binary_info)?;
            let mut map = HashMap::with_capacity(raw_aggs.len());
            for r in rows {
                let info = r?;
                map.insert(info.id, info);
            }
            map
        };

        let result = raw_aggs
            .into_iter()
            .map(|agg| {
                if let Some(info) = meta_map.get(&agg.binary_id) {
                    AppAggregate {
                        binary_id: agg.binary_id,
                        name: info.name.clone(),
                        path: info.path.clone(),
                        company: info.company.clone(),
                        signer_cn: info.signer_cn.clone(),
                        is_signed: info.is_signed,
                        avg_cpu_pct: agg.avg_cpu_pct,
                        max_cpu_pct: agg.max_cpu_pct,
                        avg_mem_bytes: agg.avg_mem_bytes,
                        max_mem_bytes: agg.max_mem_bytes,
                        total_disk_read_bytes: agg.total_disk_read_bytes,
                        total_disk_write_bytes: agg.total_disk_write_bytes,
                        total_net_rx_bytes: agg.total_net_rx_bytes,
                        total_net_tx_bytes: agg.total_net_tx_bytes,
                        avg_gpu_pct: agg.avg_gpu_pct,
                        max_gpu_pct: agg.max_gpu_pct,
                        avg_gpu_vram_bytes: agg.avg_gpu_vram_bytes,
                        max_gpu_vram_bytes: agg.max_gpu_vram_bytes,
                        max_instance_count: agg.max_instance_count,
                    }
                } else {
                    AppAggregate {
                        binary_id: agg.binary_id,
                        name: format!("binary_{}", agg.binary_id),
                        path: String::new(),
                        company: None,
                        signer_cn: None,
                        is_signed: false,
                        avg_cpu_pct: agg.avg_cpu_pct,
                        max_cpu_pct: agg.max_cpu_pct,
                        avg_mem_bytes: agg.avg_mem_bytes,
                        max_mem_bytes: agg.max_mem_bytes,
                        total_disk_read_bytes: agg.total_disk_read_bytes,
                        total_disk_write_bytes: agg.total_disk_write_bytes,
                        total_net_rx_bytes: agg.total_net_rx_bytes,
                        total_net_tx_bytes: agg.total_net_tx_bytes,
                        avg_gpu_pct: agg.avg_gpu_pct,
                        max_gpu_pct: agg.max_gpu_pct,
                        avg_gpu_vram_bytes: agg.avg_gpu_vram_bytes,
                        max_gpu_vram_bytes: agg.max_gpu_vram_bytes,
                        max_instance_count: agg.max_instance_count,
                    }
                }
            })
            .collect();

        Ok(result)
    }

    /// Aggregate top applications over `[from_ms, to_ms]` and join binary metadata.
    pub fn query_top_apps(
        &self,
        from_ms: i64,
        to_ms: i64,
        sort_by: SortMetric,
        limit: usize,
    ) -> Result<Vec<AppAggregate>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let span_ms = (to_ms - from_ms).max(0);
        let (preferred_table, interval_secs) = select_app_table(span_ms);

        let raw_aggs = {
            let conn = self.lock_metrics()?;
            let mut aggs = query_app_aggregates(
                &conn,
                preferred_table,
                interval_secs,
                from_ms,
                to_ms,
                sort_by,
                limit,
            )?;
            if aggs.is_empty() && preferred_table != "app_metrics_1s" {
                aggs = query_app_aggregates(
                    &conn,
                    "app_metrics_1s",
                    1,
                    from_ms,
                    to_ms,
                    sort_by,
                    limit,
                )?;
            }
            aggs
        };

        self.attach_binary_metadata(raw_aggs)
    }

    /// List known binaries with optional substring search and unsigned-only filter.
    pub fn list_binaries(
        &self,
        search: Option<&str>,
        unsigned_only: bool,
        limit: usize,
    ) -> Result<Vec<BinaryInfo>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let conn = self.lock_metadata()?;
        let mut conditions = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        if unsigned_only {
            conditions.push("is_signed = 0".to_string());
        }

        if let Some(q) = search.map(str::trim).filter(|s| !s.is_empty()) {
            let idx = bind_values.len() + 1;
            conditions.push(format!(
                "(name LIKE ?{idx} OR path LIKE ?{idx} OR COALESCE(company, '') LIKE ?{idx} OR COALESCE(signer_cn, '') LIKE ?{idx})"
            ));
            bind_values.push(Value::Text(format!("%{q}%")));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let limit_idx = bind_values.len() + 1;
        bind_values.push(Value::Integer(limit as i64));

        let sql = format!(
            "SELECT id, path, name, sha256, file_size, company, description,
                    file_version, signer_cn, is_signed, first_seen_ms, last_seen_ms
             FROM binaries
             {where_clause}
             ORDER BY last_seen_ms DESC, id DESC
             LIMIT ?{limit_idx}"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), row_to_binary_info)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Fetch full details for a binary, including recent security events and 1s metrics.
    pub fn get_binary_detail(&self, binary_id: i64) -> Result<Option<BinaryDetail>> {
        let binary = {
            let conn = self.lock_metadata()?;
            conn.query_row(
                "SELECT id, path, name, sha256, file_size, company, description,
                        file_version, signer_cn, is_signed, first_seen_ms, last_seen_ms
                 FROM binaries WHERE id = ?1",
                params![binary_id],
                row_to_binary_info,
            )
            .optional()?
        };

        let Some(binary) = binary else {
            return Ok(None);
        };

        let recent_events = self.query_events(None, None, None, Some(binary_id), 50)?;

        let mut recent_metrics = {
            let conn = self.lock_metrics()?;
            let mut stmt = conn.prepare(
                "SELECT ts_ms, binary_id, cpu_centi_pct, mem_bytes,
                        disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                        gpu_centi_pct, instance_count, gpu_vram_bytes
                 FROM app_metrics_1s
                 WHERE binary_id = ?1
                 ORDER BY ts_ms DESC
                 LIMIT 120",
            )?;
            let rows = stmt.query_map(params![binary_id], row_to_app_sample)?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            out
        };
        recent_metrics.reverse();

        Ok(Some(BinaryDetail {
            binary,
            recent_events,
            recent_metrics,
        }))
    }

    /// Query security events with optional time range, event type, and binary filters.
    pub fn query_events(
        &self,
        from_ms: Option<i64>,
        to_ms: Option<i64>,
        event_type: Option<EventType>,
        binary_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<SecurityEvent>> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let conn = self.lock_events()?;
        let mut conditions = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        if let Some(from) = from_ms {
            let idx = bind_values.len() + 1;
            conditions.push(format!("ts_ms >= ?{idx}"));
            bind_values.push(Value::Integer(from));
        }
        if let Some(to) = to_ms {
            let idx = bind_values.len() + 1;
            conditions.push(format!("ts_ms <= ?{idx}"));
            bind_values.push(Value::Integer(to));
        }
        if let Some(et) = event_type {
            let idx = bind_values.len() + 1;
            conditions.push(format!("event_type = ?{idx}"));
            bind_values.push(Value::Text(et.as_str().to_string()));
        }
        if let Some(bid) = binary_id {
            let idx = bind_values.len() + 1;
            conditions.push(format!("binary_id = ?{idx}"));
            bind_values.push(Value::Integer(bid));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let limit_idx = bind_values.len() + 1;
        bind_values.push(Value::Integer(limit as i64));

        let sql = format!(
            "SELECT id, ts_ms, event_type, binary_id, pid, parent_pid,
                    severity, summary, details_json
             FROM security_events
             {where_clause}
             ORDER BY ts_ms DESC, id DESC
             LIMIT ?{limit_idx}"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), row_to_security_event)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Insert a user-created timeline annotation pin.
    pub fn insert_pin(&self, ts_ms: i64, label: &str, note: &str) -> Result<TimelinePin> {
        let created_at_ms = Utc::now().timestamp_millis();
        let conn = self.lock_metadata()?;
        conn.execute(
            "INSERT INTO timeline_pins (ts_ms, label, note, created_at_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![ts_ms, label, note, created_at_ms],
        )?;
        let id = conn.last_insert_rowid();
        Ok(TimelinePin {
            id,
            ts_ms,
            label: label.to_string(),
            note: note.to_string(),
            created_at_ms,
        })
    }

    /// List timeline pins, optionally filtered to `[from_ms, to_ms]`.
    pub fn list_pins(&self, from_ms: Option<i64>, to_ms: Option<i64>) -> Result<Vec<TimelinePin>> {
        let conn = self.lock_metadata()?;
        let mut conditions = Vec::new();
        let mut bind_values: Vec<Value> = Vec::new();

        if let Some(from) = from_ms {
            let idx = bind_values.len() + 1;
            conditions.push(format!("ts_ms >= ?{idx}"));
            bind_values.push(Value::Integer(from));
        }
        if let Some(to) = to_ms {
            let idx = bind_values.len() + 1;
            conditions.push(format!("ts_ms <= ?{idx}"));
            bind_values.push(Value::Integer(to));
        }

        let where_clause = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };

        let sql = format!(
            "SELECT id, ts_ms, label, note, created_at_ms
             FROM timeline_pins
             {where_clause}
             ORDER BY ts_ms ASC, id ASC"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), |row| {
            Ok(TimelinePin {
                id: row.get(0)?,
                ts_ms: row.get(1)?,
                label: row.get(2)?,
                note: row.get(3)?,
                created_at_ms: row.get(4)?,
            })
        })?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Return `(sys_1s_rows, app_1s_rows, binary_count, event_count)` from in-memory counters.
    pub fn get_stats(&self) -> Result<(i64, i64, i64, i64)> {
        Ok(self.stats.snapshot())
    }

    /// Roll up `1s -> 10s -> 1m` metrics and prune expired rows according to `retention`.
    pub fn run_rollup_and_prune(&self, now_ms: i64, retention: &RetentionConfig) -> Result<()> {
        let cutoff_1s = now_ms - retention.raw_1s_hours * ONE_HOUR_MS;
        let cutoff_10s = now_ms - retention.rollup_10s_days * ONE_DAY_MS;
        let cutoff_1m = now_ms - retention.rollup_1m_days * ONE_DAY_MS;
        let cutoff_events = now_ms - retention.rollup_5m_days * ONE_DAY_MS;

        {
            let mut conn = self.lock_metrics()?;
            let tx = conn.transaction()?;

            // Rollup 1s -> 10s (system)
            tx.execute(
                "INSERT OR REPLACE INTO sys_metrics_10s (
                    ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_pct, temp_cpu_c, temp_gpu_c, process_count,
                    gpu_vram_used_bytes, gpu_vram_total_bytes, gpu_power_w
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       AVG(cpu_pct),
                       CAST(AVG(mem_used_bytes) AS INTEGER),
                       MAX(mem_total_bytes),
                       CAST(AVG(disk_read_bps) AS INTEGER),
                       CAST(AVG(disk_write_bps) AS INTEGER),
                       CAST(AVG(net_rx_bps) AS INTEGER),
                       CAST(AVG(net_tx_bps) AS INTEGER),
                       AVG(gpu_pct),
                       AVG(temp_cpu_c),
                       AVG(temp_gpu_c),
                       CAST(AVG(process_count) AS INTEGER),
                       CAST(AVG(gpu_vram_used_bytes) AS INTEGER),
                       MAX(gpu_vram_total_bytes),
                       AVG(gpu_power_w)
                FROM sys_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM sys_metrics_10s), 0) - 10000
                GROUP BY bucket_ts",
                [],
            )?;

            // Rollup 1s -> 10s (app)
            tx.execute(
                "INSERT OR REPLACE INTO app_metrics_10s (
                    ts_ms, binary_id, cpu_centi_pct, mem_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_centi_pct, instance_count, gpu_vram_bytes
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       binary_id,
                       CAST(ROUND(AVG(cpu_centi_pct)) AS INTEGER),
                       CAST(AVG(mem_bytes) AS INTEGER),
                       CAST(AVG(disk_read_bps) AS INTEGER),
                       CAST(AVG(disk_write_bps) AS INTEGER),
                       CAST(AVG(net_rx_bps) AS INTEGER),
                       CAST(AVG(net_tx_bps) AS INTEGER),
                       CAST(ROUND(AVG(gpu_centi_pct)) AS INTEGER),
                       MAX(instance_count),
                       CAST(AVG(gpu_vram_bytes) AS INTEGER)
                FROM app_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, binary_id",
                [],
            )?;

            // Rollup 10s -> 1m (system)
            tx.execute(
                "INSERT OR REPLACE INTO sys_metrics_1m (
                    ts_ms, cpu_pct, mem_used_bytes, mem_total_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_pct, temp_cpu_c, temp_gpu_c, process_count,
                    gpu_vram_used_bytes, gpu_vram_total_bytes, gpu_power_w
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       AVG(cpu_pct),
                       CAST(AVG(mem_used_bytes) AS INTEGER),
                       MAX(mem_total_bytes),
                       CAST(AVG(disk_read_bps) AS INTEGER),
                       CAST(AVG(disk_write_bps) AS INTEGER),
                       CAST(AVG(net_rx_bps) AS INTEGER),
                       CAST(AVG(net_tx_bps) AS INTEGER),
                       AVG(gpu_pct),
                       AVG(temp_cpu_c),
                       AVG(temp_gpu_c),
                       CAST(AVG(process_count) AS INTEGER),
                       CAST(AVG(gpu_vram_used_bytes) AS INTEGER),
                       MAX(gpu_vram_total_bytes),
                       AVG(gpu_power_w)
                FROM sys_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM sys_metrics_1m), 0) - 60000
                GROUP BY bucket_ts",
                [],
            )?;

            // Rollup 10s -> 1m (app)
            tx.execute(
                "INSERT OR REPLACE INTO app_metrics_1m (
                    ts_ms, binary_id, cpu_centi_pct, mem_bytes,
                    disk_read_bps, disk_write_bps, net_rx_bps, net_tx_bps,
                    gpu_centi_pct, instance_count, gpu_vram_bytes
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       binary_id,
                       CAST(ROUND(AVG(cpu_centi_pct)) AS INTEGER),
                       CAST(AVG(mem_bytes) AS INTEGER),
                       CAST(AVG(disk_read_bps) AS INTEGER),
                       CAST(AVG(disk_write_bps) AS INTEGER),
                       CAST(AVG(net_rx_bps) AS INTEGER),
                       CAST(AVG(net_tx_bps) AS INTEGER),
                       CAST(ROUND(AVG(gpu_centi_pct)) AS INTEGER),
                       MAX(instance_count),
                       CAST(AVG(gpu_vram_bytes) AS INTEGER)
                FROM app_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, binary_id",
                [],
            )?;

            let cutoff_1s_aligned = (cutoff_1s / 10_000) * 10_000;
            let cutoff_10s_aligned = (cutoff_10s / 60_000) * 60_000;

            // Rollup 1s -> 10s (disk)
            tx.execute(
                "INSERT OR REPLACE INTO disk_metrics_10s (
                    ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       disk_id,
                       MAX(label),
                       CAST(AVG(read_bps) AS INTEGER),
                       CAST(AVG(write_bps) AS INTEGER),
                       MAX(raid_group),
                       MAX(is_raid_virtual)
                FROM disk_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM disk_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, disk_id",
                [],
            )?;

            // Rollup 10s -> 1m (disk)
            tx.execute(
                "INSERT OR REPLACE INTO disk_metrics_1m (
                    ts_ms, disk_id, label, read_bps, write_bps, raid_group, is_raid_virtual
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       disk_id,
                       MAX(label),
                       CAST(AVG(read_bps) AS INTEGER),
                       CAST(AVG(write_bps) AS INTEGER),
                       MAX(raid_group),
                       MAX(is_raid_virtual)
                FROM disk_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM disk_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, disk_id",
                [],
            )?;

            // Rollup 1s -> 10s (net_if)
            tx.execute(
                "INSERT OR REPLACE INTO net_if_metrics_10s (
                    ts_ms, if_id, label, rx_bps, tx_bps
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       if_id,
                       MAX(label),
                       CAST(AVG(rx_bps) AS INTEGER),
                       CAST(AVG(tx_bps) AS INTEGER)
                FROM net_if_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM net_if_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, if_id",
                [],
            )?;

            // Rollup 10s -> 1m (net_if)
            tx.execute(
                "INSERT OR REPLACE INTO net_if_metrics_1m (
                    ts_ms, if_id, label, rx_bps, tx_bps
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       if_id,
                       MAX(label),
                       CAST(AVG(rx_bps) AS INTEGER),
                       CAST(AVG(tx_bps) AS INTEGER)
                FROM net_if_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM net_if_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, if_id",
                [],
            )?;

            // Rollup 1s -> 10s (app_disk)
            tx.execute(
                "INSERT OR REPLACE INTO app_disk_metrics_10s (
                    ts_ms, disk_id, binary_id, read_bps, write_bps
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       disk_id,
                       binary_id,
                       CAST(AVG(read_bps) AS INTEGER),
                       CAST(AVG(write_bps) AS INTEGER)
                FROM app_disk_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_disk_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, disk_id, binary_id",
                [],
            )?;

            // Rollup 10s -> 1m (app_disk)
            tx.execute(
                "INSERT OR REPLACE INTO app_disk_metrics_1m (
                    ts_ms, disk_id, binary_id, read_bps, write_bps
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       disk_id,
                       binary_id,
                       CAST(AVG(read_bps) AS INTEGER),
                       CAST(AVG(write_bps) AS INTEGER)
                FROM app_disk_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_disk_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, disk_id, binary_id",
                [],
            )?;

            // Rollup 1s -> 10s (app_net)
            tx.execute(
                "INSERT OR REPLACE INTO app_net_metrics_10s (
                    ts_ms, if_id, binary_id, rx_bps, tx_bps
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       if_id,
                       binary_id,
                       CAST(AVG(rx_bps) AS INTEGER),
                       CAST(AVG(tx_bps) AS INTEGER)
                FROM app_net_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_net_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, if_id, binary_id",
                [],
            )?;

            // Rollup 10s -> 1m (app_net)
            tx.execute(
                "INSERT OR REPLACE INTO app_net_metrics_1m (
                    ts_ms, if_id, binary_id, rx_bps, tx_bps
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       if_id,
                       binary_id,
                       CAST(AVG(rx_bps) AS INTEGER),
                       CAST(AVG(tx_bps) AS INTEGER)
                FROM app_net_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM app_net_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, if_id, binary_id",
                [],
            )?;

            // Rollup 1s -> 10s (gpu)
            tx.execute(
                "INSERT OR REPLACE INTO gpu_metrics_10s (
                    ts_ms, gpu_id, name, vendor, utilization_pct,
                    engine_3d_pct, engine_copy_pct, engine_video_decode_pct,
                    engine_video_encode_pct, engine_compute_pct,
                    vram_used_bytes, vram_total_bytes,
                    shared_mem_used_bytes, shared_mem_total_bytes,
                    temp_c, temp_hotspot_c, power_w, power_limit_w,
                    clock_core_mhz, clock_mem_mhz, fan_speed_pct, fan_rpm
                )
                SELECT (ts_ms / 10000) * 10000 AS bucket_ts,
                       gpu_id,
                       MAX(name),
                       MAX(vendor),
                       AVG(utilization_pct),
                       AVG(engine_3d_pct),
                       AVG(engine_copy_pct),
                       AVG(engine_video_decode_pct),
                       AVG(engine_video_encode_pct),
                       AVG(engine_compute_pct),
                       CAST(AVG(vram_used_bytes) AS INTEGER),
                       MAX(vram_total_bytes),
                       CAST(AVG(shared_mem_used_bytes) AS INTEGER),
                       MAX(shared_mem_total_bytes),
                       AVG(temp_c),
                       AVG(temp_hotspot_c),
                       AVG(power_w),
                       AVG(power_limit_w),
                       CAST(AVG(clock_core_mhz) AS INTEGER),
                       CAST(AVG(clock_mem_mhz) AS INTEGER),
                       AVG(fan_speed_pct),
                       CAST(AVG(fan_rpm) AS INTEGER)
                FROM gpu_metrics_1s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM gpu_metrics_10s), 0) - 10000
                GROUP BY bucket_ts, gpu_id",
                [],
            )?;

            // Rollup 10s -> 1m (gpu)
            tx.execute(
                "INSERT OR REPLACE INTO gpu_metrics_1m (
                    ts_ms, gpu_id, name, vendor, utilization_pct,
                    engine_3d_pct, engine_copy_pct, engine_video_decode_pct,
                    engine_video_encode_pct, engine_compute_pct,
                    vram_used_bytes, vram_total_bytes,
                    shared_mem_used_bytes, shared_mem_total_bytes,
                    temp_c, temp_hotspot_c, power_w, power_limit_w,
                    clock_core_mhz, clock_mem_mhz, fan_speed_pct, fan_rpm
                )
                SELECT (ts_ms / 60000) * 60000 AS bucket_ts,
                       gpu_id,
                       MAX(name),
                       MAX(vendor),
                       AVG(utilization_pct),
                       AVG(engine_3d_pct),
                       AVG(engine_copy_pct),
                       AVG(engine_video_decode_pct),
                       AVG(engine_video_encode_pct),
                       AVG(engine_compute_pct),
                       CAST(AVG(vram_used_bytes) AS INTEGER),
                       MAX(vram_total_bytes),
                       CAST(AVG(shared_mem_used_bytes) AS INTEGER),
                       MAX(shared_mem_total_bytes),
                       AVG(temp_c),
                       AVG(temp_hotspot_c),
                       AVG(power_w),
                       AVG(power_limit_w),
                       CAST(AVG(clock_core_mhz) AS INTEGER),
                       CAST(AVG(clock_mem_mhz) AS INTEGER),
                       AVG(fan_speed_pct),
                       CAST(AVG(fan_rpm) AS INTEGER)
                FROM gpu_metrics_10s
                WHERE ts_ms >= COALESCE((SELECT MAX(ts_ms) FROM gpu_metrics_1m), 0) - 60000
                GROUP BY bucket_ts, gpu_id",
                [],
            )?;

            // Prune expired rows
            let deleted_sys_1s = tx.execute(
                "DELETE FROM sys_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s],
            )? as i64;
            let deleted_app_1s = tx.execute(
                "DELETE FROM app_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s],
            )? as i64;
            // Compressed chunks expire with their tier; count the 1s rows that leave with them.
            let archived_1s_removed: i64 = tx.query_row(
                "SELECT COALESCE(SUM(row_count), 0) FROM app_metrics_archive
                 WHERE tier = 1 AND chunk_end_ms <= ?1",
                params![cutoff_1s],
                |r| r.get(0),
            )?;
            for (tier, cutoff) in [(1_i64, cutoff_1s), (10, cutoff_10s), (60, cutoff_1m)] {
                tx.execute(
                    "DELETE FROM app_metrics_archive WHERE tier = ?1 AND chunk_end_ms <= ?2",
                    params![tier, cutoff],
                )?;
            }
            tx.execute(
                "DELETE FROM disk_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s_aligned],
            )?;
            tx.execute(
                "DELETE FROM net_if_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s_aligned],
            )?;
            tx.execute(
                "DELETE FROM gpu_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s_aligned],
            )?;
            tx.execute(
                "DELETE FROM sys_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s],
            )?;
            tx.execute(
                "DELETE FROM app_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s],
            )?;
            tx.execute(
                "DELETE FROM disk_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s_aligned],
            )?;
            tx.execute(
                "DELETE FROM net_if_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s_aligned],
            )?;
            tx.execute(
                "DELETE FROM gpu_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s_aligned],
            )?;
            tx.execute(
                "DELETE FROM sys_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM app_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM disk_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM net_if_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM gpu_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM app_disk_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s],
            )?;
            tx.execute(
                "DELETE FROM app_disk_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s],
            )?;
            tx.execute(
                "DELETE FROM app_disk_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;
            tx.execute(
                "DELETE FROM app_net_metrics_1s WHERE ts_ms < ?1",
                params![cutoff_1s],
            )?;
            tx.execute(
                "DELETE FROM app_net_metrics_10s WHERE ts_ms < ?1",
                params![cutoff_10s],
            )?;
            tx.execute(
                "DELETE FROM app_net_metrics_1m WHERE ts_ms < ?1",
                params![cutoff_1m],
            )?;

            tx.commit()?;
            self.stats.sub_sys_1s(deleted_sys_1s);
            self.stats.sub_app_1s(deleted_app_1s + archived_1s_removed);
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }

        {
            let conn = self.lock_events()?;
            let deleted_events = conn.execute(
                "DELETE FROM security_events WHERE ts_ms < ?1",
                params![cutoff_events],
            )? as i64;
            self.stats.sub_events(deleted_events);
            if deleted_events > 0 {
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            }
        }

        Ok(())
    }

    /// Insert or replace a rule for `(binary_path, action_prefix)` (e.g. `"disable"`, `"block_network"`, `"priority:"`).
    pub fn upsert_rule(
        &self,
        name: &str,
        binary_path: Option<&str>,
        signer_cn: Option<&str>,
        action: &str,
        enabled: bool,
    ) -> Result<AppRule> {
        let created_at_ms = Utc::now().timestamp_millis();
        let action_prefix = if action.starts_with("priority:") {
            "priority:"
        } else {
            action
        };
        let conn = self.lock_metadata()?;
        if let Some(path) = binary_path {
            conn.execute(
                "DELETE FROM rules WHERE binary_path = ?1 AND action LIKE ?2",
                params![path, format!("{action_prefix}%")],
            )?;
        }
        conn.execute(
            "INSERT INTO rules (name, binary_path, signer_cn, action, enabled, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                name,
                binary_path,
                signer_cn,
                action,
                if enabled { 1 } else { 0 },
                created_at_ms
            ],
        )?;
        let id = conn.last_insert_rowid();
        Ok(AppRule {
            id,
            name: name.to_string(),
            binary_path: binary_path.map(ToString::to_string),
            signer_cn: signer_cn.map(ToString::to_string),
            action: action.to_string(),
            enabled,
            created_at_ms,
        })
    }

    pub fn delete_rule_by_path_and_kind(
        &self,
        binary_path: &str,
        action_prefix: &str,
    ) -> Result<usize> {
        let conn = self.lock_metadata()?;
        let affected = conn.execute(
            "DELETE FROM rules WHERE binary_path = ?1 AND action LIKE ?2",
            params![binary_path, format!("{action_prefix}%")],
        )?;
        Ok(affected)
    }

    pub fn list_rules(&self, enabled_only: bool) -> Result<Vec<AppRule>> {
        let conn = self.lock_metadata()?;
        let sql = if enabled_only {
            "SELECT id, name, binary_path, signer_cn, action, enabled, created_at_ms
             FROM rules WHERE enabled = 1 ORDER BY id DESC"
        } else {
            "SELECT id, name, binary_path, signer_cn, action, enabled, created_at_ms
             FROM rules ORDER BY id DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            let enabled: i64 = row.get(5)?;
            Ok(AppRule {
                id: row.get(0)?,
                name: row.get(1)?,
                binary_path: row.get(2)?,
                signer_cn: row.get(3)?,
                action: row.get(4)?,
                enabled: enabled != 0,
                created_at_ms: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}
