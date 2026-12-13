pub mod disk;
pub mod etw;
pub mod file_handles;
pub mod file_trace;
pub mod gpu;
pub mod gpu_backends;
pub mod icon;
pub mod network;
pub mod pdh_system;
pub mod process_mem;
pub mod signature;
pub mod system;
pub mod thermal;
pub mod watchers;

pub use disk::DiskCollector;
pub use etw::{EtwCollector, EtwTick, is_process_elevated};
pub use file_trace::{FileHistoryRecorder, FileTraceError, FileTraceManager, FileTraceSession, IDLE_TIMEOUT as FILE_TRACE_IDLE_TIMEOUT};
pub use file_handles::{DEFAULT_FILE_LIMIT, snapshot_open_files};
pub use gpu::{GpuCollector, GpuSample};
pub use gpu_backends::{GpuSensorBackend, VendorGpuTelemetry};
pub use icon::{IconCache, extract_exe_icon_png};
pub use network::{NetworkTopology, NicMeta};
pub use signature::{
    AsyncSignatureCache, BinaryMetadata, SignatureCache, compute_sha256, inspect_binary,
};
pub use system::{
    CollectedProcess, CollectorTick, PollingProcessEventSource, ProcessEventSource,
    SystemCollector,
};
pub use thermal::{ThermalCollector, ThermalSample};
pub use watchers::PrivacyWatcher;
