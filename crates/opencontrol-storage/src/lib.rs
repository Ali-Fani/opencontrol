pub mod db;
pub mod queries;

use std::path::Path;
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
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Clone)]
pub struct Storage {
    pub(crate) metadata: Arc<Mutex<Connection>>,
    pub(crate) metrics: Arc<Mutex<Connection>>,
    pub(crate) events: Arc<Mutex<Connection>>,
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

        tracing::info!(dir = %data_dir.display(), "opened opencontrol SQLite WAL databases");

        Ok(Self {
            metadata: Arc::new(Mutex::new(metadata_conn)),
            metrics: Arc::new(Mutex::new(metrics_conn)),
            events: Arc::new(Mutex::new(events_conn)),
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
