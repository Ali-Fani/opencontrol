use std::collections::{HashMap, HashSet};
use std::time::Instant;

use opencontrol_common::{BinaryInfo, DiskSample, GpuDeviceSample, NetIfSample, SystemSample};
use sysinfo::{Networks, ProcessesToUpdate, System};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use crate::disk::DiskCollector;
use crate::etw::{EtwCollector, is_process_elevated};
use crate::gpu::GpuCollector;
use crate::network::NetworkTopology;
use crate::pdh_system::SystemPdh;
use crate::process_mem::private_working_set_bytes;
use crate::signature::{AsyncSignatureCache, BinaryMetadata};
use crate::thermal::ThermalCollector;

#[derive(Debug, Clone)]
pub struct CollectedProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub path: String,
    pub user: Option<String>,
    pub start_time_ms: i64,
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    pub disk_read_bps: u64,
    pub disk_write_bps: u64,
    pub net_rx_bps: u64,
    pub net_tx_bps: u64,
    pub gpu_pct: Option<f32>,
    pub gpu_vram_bytes: Option<u64>,
    pub gpu_shared_bytes: Option<u64>,
    pub is_app: bool,
    pub metadata: BinaryMetadata,
}

#[derive(Debug, Clone)]
pub struct CollectorTick {
    pub system: SystemSample,
    pub processes: Vec<CollectedProcess>,
    pub started_pids: Vec<CollectedProcess>,
    pub exited_pids: Vec<(u32, String)>,
    pub disks: Vec<DiskSample>,
    pub interfaces: Vec<NetIfSample>,
    pub gpus: Vec<GpuDeviceSample>,
    /// `(pid, disk_id, read_bps, write_bps)` from ETW when elevated
    pub app_disks: Vec<(u32, String, u64, u64)>,
    /// `(pid, if_id, rx_bps, tx_bps)` from ETW when elevated
    pub app_nets: Vec<(u32, String, u64, u64)>,
    pub etw_active: bool,
}

/// Pluggable process lifecycle source (polling today, ETW in a future phase).
pub trait ProcessEventSource: Send {
    fn diff(&mut self, current: &[CollectedProcess]) -> (Vec<CollectedProcess>, Vec<(u32, String)>);
}

#[derive(Debug, Default)]
pub struct PollingProcessEventSource {
    prev_pids: HashMap<u32, String>,
    initialized: bool,
}

impl PollingProcessEventSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seed(&mut self, current: &[CollectedProcess]) {
        self.prev_pids = current.iter().map(|p| (p.pid, p.name.clone())).collect();
        self.initialized = true;
    }
}

impl ProcessEventSource for PollingProcessEventSource {
    fn diff(&mut self, current: &[CollectedProcess]) -> (Vec<CollectedProcess>, Vec<(u32, String)>) {
        if !self.initialized {
            self.seed(current);
            return (Vec::new(), Vec::new());
        }

        let mut current_map = HashMap::with_capacity(current.len());
        let mut started = Vec::new();

        for proc in current {
            current_map.insert(proc.pid, proc.name.clone());
            if !self.prev_pids.contains_key(&proc.pid) {
                started.push(proc.clone());
            }
        }

        let mut exited = Vec::new();
        for (pid, name) in &self.prev_pids {
            if !current_map.contains_key(pid) {
                exited.push((*pid, name.clone()));
            }
        }

        self.prev_pids = current_map;
        (started, exited)
    }
}

pub struct SystemCollector {
    sys: System,
    networks: Networks,
    gpu: GpuCollector,
    thermal: ThermalCollector,
    disk: Option<DiskCollector>,
    pdh: SystemPdh,
    net_topology: Option<NetworkTopology>,
    etw: Option<EtwCollector>,
    etw_failed: bool,
    sig_cache: AsyncSignatureCache,
    event_source: Box<dyn ProcessEventSource>,
    last_sample_at: Instant,
}

impl SystemCollector {
    pub fn new() -> Self {
        Self::with_event_source(Box::new(PollingProcessEventSource::new()))
    }

    pub fn with_event_source(event_source: Box<dyn ProcessEventSource>) -> Self {
        let mut sys = System::new_all();
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes(ProcessesToUpdate::All, true);
        let networks = Networks::new_with_refreshed_list();

        Self {
            sys,
            networks,
            gpu: GpuCollector::new(),
            thermal: ThermalCollector::new(),
            disk: None,
            pdh: SystemPdh::new(),
            net_topology: None,
            etw: None,
            etw_failed: false,
            sig_cache: AsyncSignatureCache::new(),
            event_source,
            last_sample_at: Instant::now(),
        }
    }

    pub fn seed_signatures(&self, binaries: &[BinaryInfo]) {
        self.sig_cache.seed_from_binaries(binaries);
    }

    pub fn sample(&mut self, ts_ms: i64) -> CollectorTick {
        self.sample_with_options(ts_ms, false, false)
    }

    pub fn sample_with_options(
        &mut self,
        ts_ms: i64,
        collect_per_device: bool,
        collect_etw: bool,
    ) -> CollectorTick {
        let now = Instant::now();
        let elapsed_secs = now
            .duration_since(self.last_sample_at)
            .as_secs_f64()
            .max(0.1);
        self.last_sample_at = now;

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        self.networks.refresh(true);
        // Topology is always kept (refreshed every 15s) so system totals can exclude
        // virtual / tunnel / filter adapters even when per-device metrics are off.
        self.net_topology
            .get_or_insert_with(NetworkTopology::new)
            .refresh_if_stale();
        let pdh_sample = self.pdh.sample();
        let gpu_sample = self.gpu.sample(ts_ms);
        let thermal_sample = self.thermal.sample();
        let app_pids = visible_window_pids();

        let num_cpus = self.sys.cpus().len().max(1) as f32;
        // Prefer Task Manager's `% Processor Utility`; fall back to GetSystemTimes-based usage.
        let cpu_pct = pdh_sample
            .cpu_utility_pct
            .unwrap_or_else(|| self.sys.global_cpu_usage())
            .clamp(0.0, 100.0);
        let mem_used_bytes = self.sys.used_memory();
        let mem_total_bytes = self.sys.total_memory();

        let mut total_net_rx: u64 = 0;
        let mut total_net_tx: u64 = 0;
        let mut interfaces = Vec::new();
        for (iface, data) in self.networks.iter() {
            let rx = data.received();
            let tx = data.transmitted();
            let meta = self.net_topology.as_ref().and_then(|t| t.meta_for(iface));
            let is_filter = meta
                .map(|m| m.if_kind == "filter")
                .unwrap_or_else(|| iface.contains("Filter Driver") || iface.contains("Packet Driver"));
            if counts_toward_net_total(meta.map(|m| m.if_kind.as_str()), iface) {
                total_net_rx = total_net_rx.saturating_add(rx);
                total_net_tx = total_net_tx.saturating_add(tx);
            }
            if collect_per_device {
                interfaces.push(NetIfSample {
                    ts_ms,
                    if_id: iface.clone(),
                    label: iface.clone(),
                    rx_bps: (rx as f64 / elapsed_secs) as u64,
                    tx_bps: (tx as f64 / elapsed_secs) as u64,
                    parent_if_id: meta.and_then(|m| m.parent_if_id.clone()),
                    if_kind: meta.map(|m| m.if_kind.clone()).or_else(|| {
                        if is_filter {
                            Some("filter".to_string())
                        } else {
                            None
                        }
                    }),
                    description: meta.and_then(|m| m.description.clone()),
                });
            }
        }
        if collect_per_device {
            interfaces.sort_by(|a, b| {
                let rank = |k: Option<&str>| match k {
                    Some("physical") => 0u8,
                    Some("virtual") => 1u8,
                    Some("filter") => 2u8,
                    _ => 3u8,
                };
                rank(a.if_kind.as_deref())
                    .cmp(&rank(b.if_kind.as_deref()))
                    .then_with(|| a.if_id.cmp(&b.if_id))
            });
        }
        let net_rx_bps = (total_net_rx as f64 / elapsed_secs) as u64;
        let net_tx_bps = (total_net_tx as f64 / elapsed_secs) as u64;

        let disks = if collect_per_device {
            if self.disk.as_ref().is_none_or(|d| !d.is_valid()) {
                self.disk = Some(DiskCollector::new());
            }
            self.disk
                .as_mut()
                .map(|d| d.sample(ts_ms))
                .unwrap_or_default()
        } else {
            // Drop PDH query handle when disabled so there is zero overhead.
            self.disk = None;
            Vec::new()
        };

        if collect_per_device && collect_etw {
            if self.etw.is_none() && !self.etw_failed && is_process_elevated() {
                match EtwCollector::start() {
                    Ok(c) => self.etw = Some(c),
                    Err(e) => {
                        eprintln!("ETW start failed: {:?}", e);
                        self.etw_failed = true;
                    }
                }
            }
        } else {
            self.etw = None;
            self.etw_failed = false;
        }

        let etw_active = self.etw.is_some();
        let etw_tick = if let Some(etw) = self.etw.as_ref() {
            let empty_map = HashMap::new();
            let ip_map = self
                .net_topology
                .as_ref()
                .map(|t| t.ip_to_alias())
                .unwrap_or(&empty_map);
            etw.drain(elapsed_secs, ip_map)
        } else {
            Default::default()
        };

        let mut total_disk_read: u64 = 0;
        let mut total_disk_write: u64 = 0;

        let raw_procs = self.sys.processes();
        let mut processes = Vec::with_capacity(raw_procs.len());

        for (pid, proc) in raw_procs {
            let disk = proc.disk_usage();
            let proc_pid = pid.as_u32();
            let proc_read_bps = (disk.read_bytes as f64 / elapsed_secs) as u64;
            let proc_write_bps = (disk.written_bytes as f64 / elapsed_secs) as u64;
            total_disk_read = total_disk_read.saturating_add(proc_read_bps);
            total_disk_write = total_disk_write.saturating_add(proc_write_bps);

            let exe_path = proc
                .exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();

            let metadata = if !exe_path.is_empty() {
                self.sig_cache
                    .get_cached_or_enqueue(std::path::Path::new(&exe_path))
            } else {
                BinaryMetadata::default()
            };

            let name = proc.name().to_string_lossy().into_owned();
            let proc_cpu = (proc.cpu_usage() / num_cpus).clamp(0.0, 100.0);
            let (proc_net_rx, proc_net_tx) = etw_tick
                .per_pid_total_net
                .get(&proc_pid)
                .copied()
                .unwrap_or((0, 0));

            processes.push(CollectedProcess {
                pid: proc_pid,
                parent_pid: proc.parent().map(|p| p.as_u32()),
                name,
                path: exe_path,
                user: proc.user_id().map(|u| u.to_string()),
                start_time_ms: (proc.start_time() as i64).saturating_mul(1000),
                cpu_pct: proc_cpu,
                mem_bytes: private_working_set_bytes(proc_pid).unwrap_or_else(|| proc.memory()),
                disk_read_bps: proc_read_bps,
                disk_write_bps: proc_write_bps,
                net_rx_bps: proc_net_rx,
                net_tx_bps: proc_net_tx,
                gpu_pct: gpu_sample.per_pid_gpu_pct.get(&proc_pid).copied(),
                gpu_vram_bytes: gpu_sample.per_pid_vram_bytes.get(&proc_pid).copied(),
                gpu_shared_bytes: gpu_sample.per_pid_shared_bytes.get(&proc_pid).copied(),
                is_app: app_pids.contains(&proc_pid),
                metadata,
            });
        }

        let app_disks = etw_tick
            .per_pid_disk
            .into_iter()
            .map(|((pid, disk_id), (r, w))| (pid, disk_id, r, w))
            .collect();
        let app_nets = etw_tick
            .per_pid_net
            .into_iter()
            .map(|((pid, if_id), (rx, tx))| (pid, if_id, rx, tx))
            .collect();

        let (started_pids, exited_pids) = self.event_source.diff(&processes);
        let process_count = processes.len() as u32;

        let system = SystemSample {
            ts_ms,
            cpu_pct,
            mem_used_bytes,
            mem_total_bytes,
            // Physical disk throughput from PDH (matches Task Manager); the per-process
            // I/O sum also counts cache/pipe/socket traffic, so it is only a fallback.
            disk_read_bps: pdh_sample.disk_read_bps.unwrap_or(total_disk_read),
            disk_write_bps: pdh_sample.disk_write_bps.unwrap_or(total_disk_write),
            net_rx_bps,
            net_tx_bps,
            gpu_pct: gpu_sample.system_gpu_pct,
            temp_cpu_c: thermal_sample.temp_cpu_c,
            temp_gpu_c: gpu_sample.temp_gpu_c,
            gpu_vram_used_bytes: gpu_sample.vram_used_bytes,
            gpu_vram_total_bytes: gpu_sample.vram_total_bytes,
            gpu_power_w: gpu_sample.power_w,
            process_count,
        };

        CollectorTick {
            system,
            processes,
            started_pids,
            exited_pids,
            disks,
            interfaces,
            gpus: gpu_sample.gpus,
            app_disks,
            app_nets,
            etw_active,
        }
    }
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether an adapter's traffic belongs in the system-wide network total. Only physical NICs
/// count: virtual/tunnel/WSL/Hyper-V adapters re-carry traffic already counted on the
/// physical uplink, and NDIS filters mirror their parent. With no topology info we fall back
/// to name heuristics.
fn counts_toward_net_total(kind: Option<&str>, iface: &str) -> bool {
    match kind {
        Some(k) => k == "physical",
        None => {
            !(iface.contains("Filter Driver")
                || iface.contains("Packet Driver")
                || iface.to_ascii_lowercase().contains("loopback"))
        }
    }
}

/// Returns PIDs that currently own at least one visible, titled, non-tool top-level window.
pub fn visible_window_pids() -> HashSet<u32> {
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
                let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if (ex_style & WS_EX_TOOLWINDOW.0) == 0 {
                    let mut pid: u32 = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if pid != 0 {
                        let set = &mut *(lparam.0 as *mut HashSet<u32>);
                        set.insert(pid);
                    }
                }
            }
            BOOL(1)
        }
    }

    let mut pids = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut pids as *mut HashSet<u32> as isize));
    }
    pids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_collector_samples_valid_metrics() {
        let mut collector = SystemCollector::new();
        let tick = collector.sample(1_700_000_000_000);

        assert!(tick.system.mem_total_bytes > 0, "total memory must be > 0");
        assert!(tick.system.mem_used_bytes > 0, "used memory must be > 0");
        assert!(tick.system.process_count > 0, "process count must be > 0");
        assert_eq!(
            tick.processes.len(),
            tick.system.process_count as usize,
            "processes len should match process_count"
        );
        assert!(
            tick.processes.iter().any(|p| !p.name.is_empty() && p.pid > 0),
            "should have valid running processes"
        );
    }

    #[test]
    fn polling_event_source_diffs_started_and_exited() {
        let mut source = PollingProcessEventSource::new();
        let make_proc = |pid: u32, name: &str| CollectedProcess {
            pid,
            parent_pid: None,
            name: name.to_string(),
            path: String::new(),
            user: None,
            start_time_ms: 0,
            cpu_pct: 0.0,
            mem_bytes: 0,
            disk_read_bps: 0,
            disk_write_bps: 0,
            net_rx_bps: 0,
            net_tx_bps: 0,
            gpu_pct: None,
            gpu_vram_bytes: None,
            gpu_shared_bytes: None,
            is_app: false,
            metadata: BinaryMetadata::default(),
        };

        let tick1 = vec![make_proc(100, "a.exe"), make_proc(200, "b.exe")];
        let (started1, exited1) = source.diff(&tick1);
        assert!(started1.is_empty());
        assert!(exited1.is_empty());

        let tick2 = vec![make_proc(200, "b.exe"), make_proc(300, "c.exe")];
        let (started2, exited2) = source.diff(&tick2);
        assert_eq!(started2.len(), 1);
        assert_eq!(started2[0].pid, 300);
        assert_eq!(exited2, vec![(100, "a.exe".to_string())]);
    }

    #[test]
    fn net_total_counts_only_physical_adapters() {
        assert!(counts_toward_net_total(Some("physical"), "Ethernet"));
        assert!(!counts_toward_net_total(Some("virtual"), "vEthernet (WSL)"));
        assert!(!counts_toward_net_total(Some("filter"), "Ethernet-QoS Packet Scheduler-0000"));
        assert!(counts_toward_net_total(None, "Ethernet"));
        assert!(!counts_toward_net_total(None, "Loopback Pseudo-Interface 1"));
        assert!(!counts_toward_net_total(None, "Ethernet-WFP Native MAC Layer LightWeight Filter Driver-0000"));
    }

    #[test]
    fn visible_window_pids_runs_without_panic() {
        let _pids = visible_window_pids();
    }

    #[test]
    fn system_collector_per_device_toggle_respects_flag() {
        let mut collector = SystemCollector::new();
        let disabled_tick = collector.sample_with_options(1_700_000_000_000, false, false);
        assert!(disabled_tick.disks.is_empty());
        assert!(disabled_tick.interfaces.is_empty());

        let enabled_tick = collector.sample_with_options(1_700_000_001_000, true, false);
        assert!(
            enabled_tick
                .disks
                .iter()
                .all(|d| !d.disk_id.eq_ignore_ascii_case("_Total"))
        );
    }
}
