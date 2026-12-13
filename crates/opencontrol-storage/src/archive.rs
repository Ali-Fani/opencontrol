//! Cold storage for older per-app metrics.
//!
//! Per-app samples dominate the database. Rows older than a threshold are moved out of the hot
//! `app_metrics_{1s,10s,1m}` tables into **chunks**: one chunk is every row of one tier within a
//! fixed time slice, laid out *by column* (so similar values sit together) as varints and then
//! compressed with zstd. On real data this is ~27x smaller than the hot 1s table, ~11x for 10s
//! and ~6x for 1m, and a chunk decodes in well under a millisecond.
//!
//! Layout of the `app_metrics_archive` table: one row per `(tier, chunk_start_ms)`. A tier is its
//! sampling interval in seconds (1, 10 or 60). Hot rows are deleted in the same transaction that
//! writes their chunk, so a sample lives in exactly one place.

use std::collections::HashMap;

use rusqlite::{Connection, params};

use crate::{Result, Storage, StorageError};

/// Chunk payload format: version byte, row count, then per-column streams (all zigzag varints),
/// the whole body compressed with zstd.
pub const CODEC_COLUMNAR_ZSTD_V1: i64 = 1;
const FORMAT_VERSION: u8 = 1;
const ZSTD_LEVEL: i32 = 3;
/// Upper bound on a decoded chunk body, so a corrupt payload cannot allocate without limit.
const MAX_BODY_BYTES: usize = 256 * 1024 * 1024;

/// One sampling tier of the per-app metrics.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tier {
    /// Sampling interval in seconds; also the `tier` key stored in the archive table.
    pub secs: i64,
    pub table: &'static str,
    /// Length of the time slice one chunk covers (chosen so a chunk holds ~30-50k rows).
    pub span_ms: i64,
}

pub(crate) const TIERS: [Tier; 3] = [
    Tier { secs: 1, table: "app_metrics_1s", span_ms: 5 * 60_000 },
    Tier { secs: 10, table: "app_metrics_10s", span_ms: 60 * 60_000 },
    Tier { secs: 60, table: "app_metrics_1m", span_ms: 6 * 60 * 60_000 },
];

/// One archived sample, in the same units as the hot tables (percent as integer hundredths).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ArchivedRow {
    pub ts_ms: i64,
    pub binary_id: i64,
    pub cpu_centi_pct: i64,
    pub mem_bytes: i64,
    pub disk_read_bps: i64,
    pub disk_write_bps: i64,
    pub net_rx_bps: i64,
    pub net_tx_bps: i64,
    pub gpu_centi_pct: Option<i64>,
    pub instance_count: i64,
    pub gpu_vram_bytes: Option<i64>,
}

// ---------------------------------------------------------------------------------------------
// Codec
// ---------------------------------------------------------------------------------------------

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

fn unzigzag(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

fn put_signed(out: &mut Vec<u8>, v: i64) {
    put_varint(out, zigzag(v));
}

/// Bounds-checked varint reader over one column stream.
struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn varint(&mut self) -> Result<u64> {
        let mut shift = 0u32;
        let mut value = 0u64;
        loop {
            let byte = *self
                .buf
                .get(self.pos)
                .ok_or_else(|| StorageError::ArchiveCorrupt("truncated varint".into()))?;
            self.pos += 1;
            if shift >= 64 {
                return Err(StorageError::ArchiveCorrupt("varint too long".into()));
            }
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
        }
    }

    fn signed(&mut self) -> Result<i64> {
        Ok(unzigzag(self.varint()?))
    }

    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .filter(|e| *e <= self.buf.len())
            .ok_or_else(|| StorageError::ArchiveCorrupt("stream length out of range".into()))?;
        let slice = &self.buf[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
}

const COLUMNS: usize = 11;

/// Encodes `rows` (any order, unique `(binary_id, ts_ms)`) into a compressed chunk payload.
/// `chunk_start_ms` anchors the first timestamp delta of each app.
pub(crate) fn encode_chunk(rows: &[ArchivedRow], chunk_start_ms: i64) -> Result<Vec<u8>> {
    let mut sorted: Vec<&ArchivedRow> = rows.iter().collect();
    sorted.sort_by_key(|r| (r.binary_id, r.ts_ms));

    // Column 0: per-app runs (id delta, row count); the rest are per-row streams.
    let mut cols: [Vec<u8>; COLUMNS] = Default::default();
    let mut prev_bin = 0i64;
    let mut i = 0;
    while i < sorted.len() {
        let bin = sorted[i].binary_id;
        let run = sorted[i..].iter().take_while(|r| r.binary_id == bin).count();
        put_signed(&mut cols[0], bin - prev_bin);
        put_varint(&mut cols[0], run as u64);
        prev_bin = bin;

        let (mut prev_ts, mut prev_mem, mut prev_vram) = (chunk_start_ms, 0i64, 0i64);
        for r in &sorted[i..i + run] {
            put_signed(&mut cols[1], r.ts_ms - prev_ts);
            prev_ts = r.ts_ms;
            put_signed(&mut cols[2], r.cpu_centi_pct);
            put_signed(&mut cols[3], r.mem_bytes - prev_mem);
            prev_mem = r.mem_bytes;
            put_signed(&mut cols[4], r.disk_read_bps);
            put_signed(&mut cols[5], r.disk_write_bps);
            put_signed(&mut cols[6], r.net_rx_bps);
            put_signed(&mut cols[7], r.net_tx_bps);
            match r.gpu_centi_pct {
                None => put_varint(&mut cols[8], 0),
                Some(v) => put_varint(&mut cols[8], zigzag(v).saturating_add(1)),
            }
            put_signed(&mut cols[9], r.instance_count);
            match r.gpu_vram_bytes {
                None => put_varint(&mut cols[10], 0),
                Some(v) => {
                    put_varint(&mut cols[10], zigzag(v - prev_vram).saturating_add(1));
                    prev_vram = v;
                }
            }
        }
        i += run;
    }

    let mut body = Vec::with_capacity(sorted.len() * 14 + 64);
    body.push(FORMAT_VERSION);
    put_varint(&mut body, sorted.len() as u64);
    for col in &cols {
        put_varint(&mut body, col.len() as u64);
        body.extend_from_slice(col);
    }
    zstd::bulk::compress(&body, ZSTD_LEVEL)
        .map_err(|e| StorageError::ArchiveCorrupt(format!("zstd compress: {e}")))
}

/// Decodes a payload produced by [`encode_chunk`]. Rows come back sorted by `(binary_id, ts_ms)`.
pub(crate) fn decode_chunk(payload: &[u8], chunk_start_ms: i64) -> Result<Vec<ArchivedRow>> {
    let body = zstd::bulk::decompress(payload, MAX_BODY_BYTES)
        .map_err(|e| StorageError::ArchiveCorrupt(format!("zstd decompress: {e}")))?;
    let mut head = Reader::new(&body);
    let version = head.bytes(1)?[0];
    if version != FORMAT_VERSION {
        return Err(StorageError::ArchiveCorrupt(format!("unknown chunk format {version}")));
    }
    let n_rows = head.varint()? as usize;
    // Every row costs at least one byte in each per-row stream, so a larger claim is corrupt.
    if n_rows > body.len() {
        return Err(StorageError::ArchiveCorrupt("row count exceeds payload".into()));
    }
    let mut streams: Vec<Reader<'_>> = Vec::with_capacity(COLUMNS);
    for _ in 0..COLUMNS {
        let len = head.varint()? as usize;
        streams.push(Reader::new(head.bytes(len)?));
    }
    let [runs, ts, cpu, mem, dr, dw, rx, tx, gpu, inst, vram]: [Reader<'_>; COLUMNS] = streams
        .try_into()
        .map_err(|_| StorageError::ArchiveCorrupt("column count".into()))?;
    let (mut runs, mut ts, mut cpu, mut mem, mut dr, mut dw) = (runs, ts, cpu, mem, dr, dw);
    let (mut rx, mut tx, mut gpu, mut inst, mut vram) = (rx, tx, gpu, inst, vram);

    let mut out = Vec::with_capacity(n_rows);
    let mut bin = 0i64;
    while out.len() < n_rows {
        bin += runs.signed()?;
        let run = runs.varint()? as usize;
        if run == 0 || out.len() + run > n_rows {
            return Err(StorageError::ArchiveCorrupt("bad run length".into()));
        }
        let (mut prev_ts, mut prev_mem, mut prev_vram) = (chunk_start_ms, 0i64, 0i64);
        for _ in 0..run {
            prev_ts += ts.signed()?;
            prev_mem += mem.signed()?;
            let gpu_centi = match gpu.varint()? {
                0 => None,
                v => Some(unzigzag(v - 1)),
            };
            let vram_bytes = match vram.varint()? {
                0 => None,
                v => {
                    prev_vram += unzigzag(v - 1);
                    Some(prev_vram)
                }
            };
            out.push(ArchivedRow {
                ts_ms: prev_ts,
                binary_id: bin,
                cpu_centi_pct: cpu.signed()?,
                mem_bytes: prev_mem,
                disk_read_bps: dr.signed()?,
                disk_write_bps: dw.signed()?,
                net_rx_bps: rx.signed()?,
                net_tx_bps: tx.signed()?,
                gpu_centi_pct: gpu_centi,
                instance_count: inst.signed()?,
                gpu_vram_bytes: vram_bytes,
            });
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Hot -> cold mover
// ---------------------------------------------------------------------------------------------

/// What one [`Storage::archive_old_app_metrics`] pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArchiveReport {
    pub chunks_written: usize,
    pub rows_archived: usize,
    pub compressed_bytes: usize,
    /// More old rows remain; the next pass continues from here.
    pub more_pending: bool,
}

const SELECT_HOT: &str = "SELECT ts_ms, binary_id, cpu_centi_pct, mem_bytes, disk_read_bps,
        disk_write_bps, net_rx_bps, net_tx_bps, gpu_centi_pct, instance_count, gpu_vram_bytes";

fn row_from_sql(r: &rusqlite::Row<'_>) -> rusqlite::Result<ArchivedRow> {
    Ok(ArchivedRow {
        ts_ms: r.get(0)?,
        binary_id: r.get(1)?,
        cpu_centi_pct: r.get(2)?,
        mem_bytes: r.get(3)?,
        disk_read_bps: r.get(4)?,
        disk_write_bps: r.get(5)?,
        net_rx_bps: r.get(6)?,
        net_tx_bps: r.get(7)?,
        gpu_centi_pct: r.get(8)?,
        instance_count: r.get(9)?,
        gpu_vram_bytes: r.get(10)?,
    })
}

/// `PRAGMA incremental_vacuum(n)` frees one page per stepped row, so it must be stepped to the
/// end to take effect. Best effort.
fn incremental_vacuum(conn: &Connection, pages: i64) {
    if let Ok(mut stmt) = conn.prepare(&format!("PRAGMA incremental_vacuum({pages});"))
        && let Ok(mut rows) = stmt.query([])
    {
        while let Ok(Some(_)) = rows.next() {}
    }
}

fn floor_to(ts: i64, span: i64) -> i64 {
    ts.div_euclid(span) * span
}

impl Storage {
    /// Moves per-app rows older than `archive_after_ms` from the hot tables into compressed chunks.
    ///
    /// Only whole time slices that end at or before `now_ms - archive_after_ms` are moved, at most
    /// `max_chunks` per call (the metrics lock is released between chunks so sampling is never
    /// stalled for long). Call repeatedly; [`ArchiveReport::more_pending`] says whether to.
    pub fn archive_old_app_metrics(
        &self,
        now_ms: i64,
        archive_after_ms: i64,
        max_chunks: usize,
    ) -> Result<ArchiveReport> {
        let mut report = ArchiveReport::default();
        'tiers: for tier in TIERS {
            let limit = floor_to(now_ms - archive_after_ms, tier.span_ms);
            loop {
                if report.chunks_written >= max_chunks {
                    report.more_pending = true;
                    break 'tiers;
                }
                let mut conn = self.lock_metrics()?;
                let oldest: Option<i64> = conn.query_row(
                    &format!("SELECT MIN(ts_ms) FROM {}", tier.table),
                    [],
                    |r| r.get(0),
                )?;
                let Some(oldest) = oldest.filter(|m| *m < limit) else {
                    break;
                };
                let start = floor_to(oldest, tier.span_ms);
                let (rows, bytes) = archive_slice(&mut conn, &tier, start)?;
                report.chunks_written += 1;
                report.rows_archived += rows;
                report.compressed_bytes += bytes;
            }
        }
        if report.chunks_written > 0 {
            // Hand the freed pages back to the OS (the database is in incremental auto-vacuum mode).
            let conn = self.lock_metrics()?;
            incremental_vacuum(&conn, 8192);
        }
        Ok(report)
    }

    /// Total compressed bytes and rows currently held in cold chunks (for diagnostics).
    pub fn archive_footprint(&self) -> Result<(i64, i64)> {
        let conn = self.lock_metrics()?;
        Ok(conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(payload)), 0), COALESCE(SUM(row_count), 0)
             FROM app_metrics_archive",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }
}

/// Archives one slice atomically; merges into an existing chunk if late rows show up for it.
fn archive_slice(conn: &mut Connection, tier: &Tier, start: i64) -> Result<(usize, usize)> {
    let end = start + tier.span_ms;
    let tx = conn.transaction()?;

    let mut rows: Vec<ArchivedRow> = {
        let mut stmt = tx.prepare(&format!(
            "{SELECT_HOT} FROM {} WHERE ts_ms >= ?1 AND ts_ms < ?2",
            tier.table
        ))?;
        let iter = stmt.query_map(params![start, end], row_from_sql)?;
        iter.collect::<rusqlite::Result<_>>()?
    };
    let hot_rows = rows.len();

    let existing: Option<Vec<u8>> = tx
        .query_row(
            "SELECT payload FROM app_metrics_archive WHERE tier = ?1 AND chunk_start_ms = ?2",
            params![tier.secs, start],
            |r| r.get(0),
        )
        .map(Some)
        .or_else(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Ok(None),
            other => Err(other),
        })?;
    if let Some(payload) = existing {
        // A row re-written after its slice was archived wins over the archived copy.
        let mut merged: HashMap<(i64, i64), ArchivedRow> = decode_chunk(&payload, start)?
            .into_iter()
            .map(|r| ((r.binary_id, r.ts_ms), r))
            .collect();
        for r in rows.drain(..) {
            merged.insert((r.binary_id, r.ts_ms), r);
        }
        rows = merged.into_values().collect();
    }

    let payload = encode_chunk(&rows, start)?;
    tx.execute(
        "INSERT OR REPLACE INTO app_metrics_archive
            (tier, chunk_start_ms, chunk_end_ms, row_count, codec, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![tier.secs, start, end, rows.len() as i64, CODEC_COLUMNAR_ZSTD_V1, payload],
    )?;
    tx.execute(
        &format!("DELETE FROM {} WHERE ts_ms >= ?1 AND ts_ms < ?2", tier.table),
        params![start, end],
    )?;
    tx.commit()?;
    Ok((hot_rows, payload.len()))
}

/// Decodes every archived row of `tier_secs` with `from_ms <= ts_ms <= to_ms` and feeds it to `f`.
pub(crate) fn for_each_archived_row(
    conn: &Connection,
    tier_secs: i64,
    from_ms: i64,
    to_ms: i64,
    mut f: impl FnMut(&ArchivedRow),
) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "SELECT chunk_start_ms, payload FROM app_metrics_archive
         WHERE tier = ?1 AND chunk_end_ms > ?2 AND chunk_start_ms <= ?3
         ORDER BY chunk_start_ms",
    )?;
    let mut rows = stmt.query(params![tier_secs, from_ms, to_ms])?;
    while let Some(row) = rows.next()? {
        let start: i64 = row.get(0)?;
        let payload: Vec<u8> = row.get(1)?;
        for r in decode_chunk(&payload, start)? {
            if r.ts_ms >= from_ms && r.ts_ms <= to_ms {
                f(&r);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(ts: i64, bin: i64, i: i64) -> ArchivedRow {
        ArchivedRow {
            ts_ms: ts,
            binary_id: bin,
            cpu_centi_pct: (i * 37) % 10_000,
            mem_bytes: 1_000_000 + (i % 7) * 4096 - (i % 3) * 8192, // moves both ways
            disk_read_bps: i * 11,
            disk_write_bps: 0,
            net_rx_bps: (i % 5) * 1000,
            net_tx_bps: 7,
            gpu_centi_pct: (i % 4 != 0).then_some(i % 10_000),
            instance_count: 1 + i % 3,
            gpu_vram_bytes: (i % 2 == 0).then_some(500_000_000 - i * 1024),
        }
    }

    #[test]
    fn varint_zigzag_round_trips_extremes() {
        for v in [0i64, 1, -1, 63, -64, 64, i64::MAX, i64::MIN, 1_700_000_000_000] {
            let mut buf = Vec::new();
            put_signed(&mut buf, v);
            assert_eq!(Reader::new(&buf).signed().unwrap(), v, "{v}");
        }
    }

    #[test]
    fn chunk_round_trips_all_columns_including_nulls() {
        let start = 1_700_000_000_000;
        let mut rows = Vec::new();
        for bin in [3i64, 9, 1_000_000] {
            for s in 0..50 {
                rows.push(row(start + s * 1000 + bin % 5, bin, s + bin));
            }
        }
        let payload = encode_chunk(&rows, start).unwrap();
        let mut expected = rows.clone();
        expected.sort_by_key(|r| (r.binary_id, r.ts_ms));
        assert_eq!(decode_chunk(&payload, start).unwrap(), expected);
    }

    #[test]
    fn empty_and_single_row_chunks_work() {
        assert!(decode_chunk(&encode_chunk(&[], 5).unwrap(), 5).unwrap().is_empty());
        let one = vec![row(10, 1, 1)];
        assert_eq!(decode_chunk(&encode_chunk(&one, 0).unwrap(), 0).unwrap(), one);
    }

    #[test]
    fn extreme_values_survive() {
        let mut r = row(0, i64::MAX / 2, 1);
        r.mem_bytes = i64::MAX;
        r.disk_read_bps = i64::MAX;
        r.gpu_vram_bytes = Some(i64::MIN / 2);
        r.cpu_centi_pct = -5;
        let got = decode_chunk(&encode_chunk(std::slice::from_ref(&r), 0).unwrap(), 0).unwrap();
        assert_eq!(got, vec![r]);
    }

    #[test]
    fn corrupt_payloads_are_errors_not_panics() {
        assert!(decode_chunk(&[], 0).is_err());
        assert!(decode_chunk(b"not zstd at all", 0).is_err());
        let good = encode_chunk(&[row(1, 1, 1), row(2, 1, 2)], 0).unwrap();
        for cut in [1, good.len() / 2, good.len() - 1] {
            assert!(decode_chunk(&good[..cut], 0).is_err(), "cut at {cut}");
        }
        // Valid zstd, wrong content.
        let bogus = zstd::bulk::compress(&[1, 200, 1, 3, 1, 2, 3], 3).unwrap();
        assert!(decode_chunk(&bogus, 0).is_err());
        let wrong_version = zstd::bulk::compress(&[9, 0], 3).unwrap();
        assert!(decode_chunk(&wrong_version, 0).is_err());
    }

    #[test]
    fn compression_beats_a_naive_row_size_by_a_wide_margin() {
        // 60 apps x 300 one-second ticks, mostly idle like a real desktop.
        let start = 1_700_000_000_000;
        let mut rows = Vec::new();
        for bin in 0..60 {
            for s in 0..300i64 {
                let busy = bin < 3;
                let mut r = row(start + s * 1000, bin, if busy { s } else { 0 });
                if !busy {
                    r.cpu_centi_pct = 0;
                    r.disk_read_bps = 0;
                    r.net_rx_bps = 0;
                    r.gpu_centi_pct = None;
                    r.gpu_vram_bytes = None;
                    r.mem_bytes = 50_000_000 + bin * 1_000_000;
                }
                rows.push(r);
            }
        }
        let payload = encode_chunk(&rows, start).unwrap();
        let hot_bytes_estimate = rows.len() * 26; // measured ~26 B/row in the hot table
        assert!(
            payload.len() * 10 < hot_bytes_estimate,
            "{} compressed vs ~{} hot",
            payload.len(),
            hot_bytes_estimate
        );
    }
}
