pub mod db;
mod archive;
mod file_history;
pub mod queries;
pub use archive::ArchiveReport;

use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use opencontrol_common::config::AppConfig;
use rusqlite::Connection;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("database mutex poisoned: {0}")]
    LockPoisoned(String),

    #[error("corrupt compressed metrics chunk: {0}")]
    ArchiveCorrupt(String),
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Debug, Default)]
pub(crate) struct StatsCache {
    sys_1s_rows: AtomicI64,
    app_1s_rows: AtomicI64,
    binary_count: AtomicI64,
    event_count: AtomicI64,
}

impl StatsCache {
    pub(crate) fn add_sys_1s(&self, delta: i64) {
        if delta > 0 {
            self.sys_1s_rows.fetch_add(delta, Ordering::Relaxed);
        }
    }

    pub(crate) fn sub_sys_1s(&self, delta: i64) {
        if delta > 0 {
            let _ = self
                .sys_1s_rows
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                    Some((v - delta).max(0))
                });
        }
    }

    pub(crate) fn add_app_1s(&self, delta: i64) {
        if delta > 0 {
            self.app_1s_rows.fetch_add(delta, Ordering::Relaxed);
        }
    }

    pub(crate) fn sub_app_1s(&self, delta: i64) {
        if delta > 0 {
            let _ = self
                .app_1s_rows
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                    Some((v - delta).max(0))
                });
        }
    }

    pub(crate) fn inc_binary(&self) {
        self.binary_count.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn inc_event(&self) {
        self.event_count.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn sub_events(&self, delta: i64) {
        if delta > 0 {
            let _ = self
                .event_count
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                    Some((v - delta).max(0))
                });
        }
    }

    pub(crate) fn snapshot(&self) -> (i64, i64, i64, i64) {
        (
            self.sys_1s_rows.load(Ordering::Relaxed),
            self.app_1s_rows.load(Ordering::Relaxed),
            self.binary_count.load(Ordering::Relaxed),
            self.event_count.load(Ordering::Relaxed),
        )
    }
}

#[derive(Clone)]
pub struct Storage {
    pub(crate) metadata: Arc<Mutex<Connection>>,
    pub(crate) metrics: Arc<Mutex<Connection>>,
    pub(crate) events: Arc<Mutex<Connection>>,
    pub(crate) stats: Arc<StatsCache>,
}

impl Storage {
    /// Open (or create) the three SQLite WAL databases in `config.data_dir`.
    pub fn open(config: &AppConfig) -> Result<Self> {
        Self::open_in_dir(&config.data_dir)
    }

    /// Open (or create) the three SQLite WAL databases in the given directory.
    pub fn open_in_dir(data_dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(data_dir)?;

        let metadata_conn = db::open_metadata_db(&data_dir.join("metadata.db"))?;
        let metrics_conn = db::open_metrics_db(&data_dir.join("metrics.db"))?;
        let events_conn = db::open_events_db(&data_dir.join("events.db"))?;

        let sys_1s_rows: i64 =
            metrics_conn.query_row("SELECT COUNT(*) FROM sys_metrics_1s", [], |r| r.get(0))?;
        // 1s app rows still in the hot table plus those already moved into compressed chunks.
        let app_1s_rows: i64 = metrics_conn
            .query_row("SELECT COUNT(*) FROM app_metrics_1s", [], |r| r.get::<_, i64>(0))?
            + metrics_conn.query_row(
                "SELECT COALESCE(SUM(row_count), 0) FROM app_metrics_archive WHERE tier = 1",
                [],
                |r| r.get::<_, i64>(0),
            )?;
        let binary_count: i64 =
            metadata_conn.query_row("SELECT COUNT(*) FROM binaries", [], |r| r.get(0))?;
        let event_count: i64 =
            events_conn.query_row("SELECT COUNT(*) FROM security_events", [], |r| r.get(0))?;

        let stats = Arc::new(StatsCache {
            sys_1s_rows: AtomicI64::new(sys_1s_rows),
            app_1s_rows: AtomicI64::new(app_1s_rows),
            binary_count: AtomicI64::new(binary_count),
            event_count: AtomicI64::new(event_count),
        });

        tracing::info!(dir = %data_dir.display(), "opened opencontrol SQLite WAL databases");

        Ok(Self {
            metadata: Arc::new(Mutex::new(metadata_conn)),
            metrics: Arc::new(Mutex::new(metrics_conn)),
            events: Arc::new(Mutex::new(events_conn)),
            stats,
        })
    }

    pub(crate) fn lock_metadata(&self) -> Result<MutexGuard<'_, Connection>> {
        self.metadata
            .lock()
            .map_err(|e| StorageError::LockPoisoned(format!("metadata: {e}")))
    }

    pub(crate) fn lock_metrics(&self) -> Result<MutexGuard<'_, Connection>> {
        self.metrics
            .lock()
            .map_err(|e| StorageError::LockPoisoned(format!("metrics: {e}")))
    }

    pub(crate) fn lock_events(&self) -> Result<MutexGuard<'_, Connection>> {
        self.events
            .lock()
            .map_err(|e| StorageError::LockPoisoned(format!("events: {e}")))
    }
}
