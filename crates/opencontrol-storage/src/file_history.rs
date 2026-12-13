//! Persisted file access history (`file_access_history` in `events.db`).

use opencontrol_common::models::{
    FILE_OP_CREATE, FILE_OP_DELETE, FILE_OP_READ, FILE_OP_RENAME, FILE_OP_WRITE, FileAccessRecord,
    FileHistoryEntry, file_ops_to_strings,
};
use rusqlite::params;

use crate::{Result, Storage};

/// Escapes `%`, `_` and `\` so a user search string is matched literally by `LIKE ... ESCAPE '\'`.
fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

impl Storage {
    /// Inserts one flush window of aggregates in a single transaction. Returns rows written.
    pub fn insert_file_access_batch(&self, records: &[FileAccessRecord]) -> Result<usize> {
        if records.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock_events()?;
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO file_access_history (
                    ts_ms, pid, binary_id, process_name, path, ops,
                    read_bytes, write_bytes, event_count
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for r in records {
                stmt.execute(params![
                    r.ts_ms,
                    r.pid as i64,
                    r.binary_id,
                    r.process_name,
                    r.path,
                    r.ops_mask as i64,
                    r.read_bytes.min(i64::MAX as u64) as i64,
                    r.write_bytes.min(i64::MAX as u64) as i64,
                    r.event_count.min(i64::MAX as u64) as i64,
                ])?;
            }
        }
        tx.commit()?;
        Ok(records.len())
    }

    /// File access aggregated per app + path over `[from_ms, to_ms]`, newest first.
    ///
    /// `binary_id` limits to one app; `path_contains` is a literal, case-insensitive substring.
    pub fn query_file_history(
        &self,
        binary_id: Option<i64>,
        from_ms: i64,
        to_ms: i64,
        path_contains: Option<&str>,
        limit: usize,
    ) -> Result<Vec<FileHistoryEntry>> {
        let pattern = path_contains
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", like_escape(s)));
        let conn = self.lock_events()?;
        let mut stmt = conn.prepare_cached(
            "SELECT binary_id, process_name, path,
                    MAX(ops & 1), MAX(ops & 2), MAX(ops & 4), MAX(ops & 8), MAX(ops & 16),
                    SUM(read_bytes), SUM(write_bytes), SUM(event_count),
                    MIN(ts_ms), MAX(ts_ms)
             FROM file_access_history
             WHERE ts_ms >= ?1 AND ts_ms <= ?2
               AND (?3 IS NULL OR binary_id = ?3)
               AND (?4 IS NULL OR path LIKE ?4 ESCAPE '\\')
             GROUP BY binary_id, process_name, path
             ORDER BY MAX(ts_ms) DESC, path ASC
             LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![from_ms, to_ms, binary_id, pattern, limit as i64],
            |r| {
                let mut mask = 0u8;
                for (i, bit) in [
                    FILE_OP_CREATE,
                    FILE_OP_READ,
                    FILE_OP_WRITE,
                    FILE_OP_DELETE,
                    FILE_OP_RENAME,
                ]
                .into_iter()
                .enumerate()
                {
                    if r.get::<_, i64>(3 + i)? != 0 {
                        mask |= bit;
                    }
                }
                Ok(FileHistoryEntry {
                    binary_id: r.get(0)?,
                    process_name: r.get(1)?,
                    path: r.get(2)?,
                    ops: file_ops_to_strings(mask),
                    read_bytes: r.get::<_, i64>(8)?.max(0) as u64,
                    write_bytes: r.get::<_, i64>(9)?.max(0) as u64,
                    event_count: r.get::<_, i64>(10)?.max(0) as u64,
                    first_seen_ms: r.get(11)?,
                    last_seen_ms: r.get(12)?,
                })
            },
        )?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Deletes rows older than `cutoff_ms`. Returns rows removed.
    pub fn prune_file_history(&self, cutoff_ms: i64) -> Result<usize> {
        let conn = self.lock_events()?;
        let deleted = conn.execute(
            "DELETE FROM file_access_history WHERE ts_ms < ?1",
            params![cutoff_ms],
        )?;
        if deleted > 0 {
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        }
        Ok(deleted)
    }

    /// Removes the whole history (user "clear history").
    pub fn clear_file_history(&self) -> Result<usize> {
        let conn = self.lock_events()?;
        let deleted = conn.execute("DELETE FROM file_access_history", [])?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
        Ok(deleted)
    }

    pub fn file_history_row_count(&self) -> Result<i64> {
        let conn = self.lock_events()?;
        Ok(conn.query_row("SELECT COUNT(*) FROM file_access_history", [], |r| r.get(0))?)
    }
}
