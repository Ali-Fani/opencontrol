pub mod gpu;
pub mod icon;
pub mod signature;
pub mod system;
pub mod thermal;
pub mod watchers;

pub use gpu::{GpuCollector, GpuSample};
pub use icon::{IconCache, extract_exe_icon_png};
pub use signature::{
    AsyncSignatureCache, BinaryMetadata, SignatureCache, compute_sha256, inspect_binary,
};
pub use system::{
    CollectedProcess, CollectorTick, PollingProcessEventSource, ProcessEventSource,
    SystemCollector,
};
pub use thermal::{ThermalCollector, ThermalSample};
pub use watchers::PrivacyWatcher;
