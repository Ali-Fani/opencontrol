use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WIN32_ERROR};
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_FLAG_DISK_IO, EVENT_TRACE_FLAG_NETWORK_TCPIP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, EVENT_TRACE_SYSTEM_LOGGER_MODE,
    OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD, PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE,
    ProcessTrace, StartTraceW, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessIdOfThread, OpenProcessToken, OpenThread,
    THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::core::{GUID, PCWSTR, PWSTR};

const SESSION_NAME: &str = "OpenControlKernelTrace";

// DiskIo: {3d6fa8d4-fe05-11d0-9dda-00c04fd7ba7c}
const DISK_IO_GUID: GUID = GUID::from_u128(0x3d6fa8d4_fe05_11d0_9dda_00c04fd7ba7c);
// TcpIp: {9a280ac0-c8e0-11d1-84e2-00c04fb998a2}
const TCPIP_GUID: GUID = GUID::from_u128(0x9a280ac0_c8e0_11d1_84e2_00c04fb998a2);
// UdpIp: {bf3a50c5-a9c9-4988-a005-2df0b7c80f80}
const UDPIP_GUID: GUID = GUID::from_u128(0xbf3a50c5_a9c9_4988_a005_2df0b7c80f80);

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Returns `true` if the current process has an elevated Administrator token.
pub fn is_process_elevated() -> bool {
    let mut token = HANDLE::default();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok.is_err() || token.is_invalid() {
        return false;
    }
    let _guard = HandleGuard(token);

    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len: u32 = 0;
    let info_ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    info_ok.is_ok() && elevation.TokenIsElevated != 0
}

#[derive(Debug, Default)]
struct EtwAccum {
    /// `(pid, issuing_thread_id, disk_number) -> (read_bytes, write_bytes)`
    disk_bytes: HashMap<(u32, u32, u32), (u64, u64)>,
    /// `(pid, local_ip, remote_ip) -> (rx_bytes, tx_bytes)`
    net_bytes: HashMap<(u32, IpAddr, IpAddr), (u64, u64)>,
}

pub(crate) fn resolve_pid_from_thread(tid: u32, cache: &mut HashMap<u32, u32>) -> u32 {
    if tid == 0 || tid == u32::MAX {
        return 0;
    }
    if let Some(&pid) = cache.get(&tid) {
        return pid;
    }
    let pid = unsafe {
        match OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) {
            Ok(h) if !h.is_invalid() => {
                let _guard = HandleGuard(h);
                GetProcessIdOfThread(h)
            }
            _ => 0,
        }
    };
    cache.insert(tid, pid);
    pid
}

#[derive(Debug, Default)]
pub struct EtwTick {
    /// `(pid, disk_id) -> (read_bps, write_bps)`
    pub per_pid_disk: HashMap<(u32, String), (u64, u64)>,
    /// `(pid, if_id) -> (rx_bps, tx_bps)`
    pub per_pid_net: HashMap<(u32, String), (u64, u64)>,
    /// `pid -> (rx_bps, tx_bps)` across all interfaces
    pub per_pid_total_net: HashMap<u32, (u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskIoEvent {
    pub disk_number: u32,
    pub transfer_size: u32,
    pub issuing_thread_id: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetIoEvent {
    pub pid: u32,
    pub size: u32,
    pub is_send: bool,
    pub daddr: IpAddr,
    pub saddr: IpAddr,
}

pub fn parse_disk_io_payload(data: &[u8]) -> Option<DiskIoEvent> {
    if data.len() < 12 {
        return None;
    }
    let disk_number = u32::from_ne_bytes(data[0..4].try_into().ok()?);
    let transfer_size = u32::from_ne_bytes(data[8..12].try_into().ok()?);
    if transfer_size == 0 {
        return None;
    }
    let issuing_thread_id = if data.len() >= 52 {
        Some(u32::from_ne_bytes(data[48..52].try_into().ok()?))
    } else {
        None
    };
    Some(DiskIoEvent {
        disk_number,
        transfer_size,
        issuing_thread_id,
    })
}

pub fn parse_net_ipv4_payload(data: &[u8], is_send: bool) -> Option<NetIoEvent> {
    if data.len() < 16 {
        return None;
    }
    let pid = u32::from_ne_bytes(data[0..4].try_into().ok()?);
    let size = u32::from_ne_bytes(data[4..8].try_into().ok()?);
    if size == 0 {
        return None;
    }
    let daddr = IpAddr::V4(Ipv4Addr::new(data[8], data[9], data[10], data[11]));
    let saddr = IpAddr::V4(Ipv4Addr::new(data[12], data[13], data[14], data[15]));
    Some(NetIoEvent {
        pid,
        size,
        is_send,
        daddr,
        saddr,
    })
}

pub fn parse_net_ipv6_payload(data: &[u8], is_send: bool) -> Option<NetIoEvent> {
    if data.len() < 40 {
        return None;
    }
    let pid = u32::from_ne_bytes(data[0..4].try_into().ok()?);
    let size = u32::from_ne_bytes(data[4..8].try_into().ok()?);
    if size == 0 {
        return None;
    }
    let daddr_bytes: [u8; 16] = data[8..24].try_into().ok()?;
    let saddr_bytes: [u8; 16] = data[24..40].try_into().ok()?;
    Some(NetIoEvent {
        pid,
        size,
        is_send,
        daddr: IpAddr::V6(Ipv6Addr::from(daddr_bytes)),
        saddr: IpAddr::V6(Ipv6Addr::from(saddr_bytes)),
    })
}

unsafe extern "system" fn event_record_callback(record_ptr: *mut EVENT_RECORD) {
    if record_ptr.is_null() {
        return;
    }
    let record = unsafe { &*record_ptr };
    let accum_ptr = record.UserContext as *const Mutex<EtwAccum>;
    if accum_ptr.is_null() {
        return;
    }
    let accum_mutex = unsafe { &*accum_ptr };
    let data = if record.UserData.is_null() || record.UserDataLength == 0 {
        &[][..]
    } else {
        unsafe {
            std::slice::from_raw_parts(
                record.UserData as *const u8,
                record.UserDataLength as usize,
            )
        }
    };

    let provider = record.EventHeader.ProviderId;
    let opcode = record.EventHeader.EventDescriptor.Opcode;

    if provider == DISK_IO_GUID {
        // Opcode 10 = DiskIo Read, 11 = DiskIo Write
        if opcode != 10 && opcode != 11 {
            return;
        }
        let Some(ev) = parse_disk_io_payload(data) else {
            return;
        };
        let pid = record.EventHeader.ProcessId;
        let tid = ev.issuing_thread_id.unwrap_or(0);
        if let Ok(mut guard) = accum_mutex.lock() {
            let entry = guard
                .disk_bytes
                .entry((pid, tid, ev.disk_number))
                .or_insert((0, 0));
            if opcode == 10 {
                entry.0 = entry.0.saturating_add(ev.transfer_size as u64);
            } else {
                entry.1 = entry.1.saturating_add(ev.transfer_size as u64);
            }
        }
    } else if provider == TCPIP_GUID || provider == UDPIP_GUID {
        let ev = match opcode {
            10 => parse_net_ipv4_payload(data, true),
            11 => parse_net_ipv4_payload(data, false),
            26 => parse_net_ipv6_payload(data, true),
            27 => parse_net_ipv6_payload(data, false),
            _ => None,
        };
        let Some(ev) = ev else {
            return;
        };
        if let Ok(mut guard) = accum_mutex.lock() {
            let entry = guard
                .net_bytes
                .entry((ev.pid, ev.saddr, ev.daddr))
                .or_insert((0, 0));
            if ev.is_send {
                entry.1 = entry.1.saturating_add(ev.size as u64);
            } else {
                entry.0 = entry.0.saturating_add(ev.size as u64);
            }
        }
    }
}

fn build_trace_properties(session_name_w: &[u16]) -> Vec<u8> {
    build_trace_properties_with_flags(
        session_name_w,
        EVENT_TRACE_FLAG_DISK_IO | EVENT_TRACE_FLAG_NETWORK_TCPIP,
    )
}

pub(crate) fn build_trace_properties_with_flags(
    session_name_w: &[u16],
    enable_flags: windows::Win32::System::Diagnostics::Etw::EVENT_TRACE_FLAG,
) -> Vec<u8> {
    let props_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let name_bytes = session_name_w.len() * 2;
    let total_size = props_size + name_bytes + 64;
    let mut buf = vec![0u8; total_size];
    let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    props.Wnode.BufferSize = total_size as u32;
    props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    props.Wnode.ClientContext = 1; // QPC clock
    // Custom-named system logger sessions must leave Wnode.Guid zeroed.
    props.BufferSize = 64;
    props.MinimumBuffers = 8;
    props.MaximumBuffers = 64;
    props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_SYSTEM_LOGGER_MODE;
    props.EnableFlags = enable_flags;
    props.LoggerNameOffset = props_size as u32;
    unsafe {
        std::ptr::copy_nonoverlapping(
            session_name_w.as_ptr() as *const u8,
            buf.as_mut_ptr().add(props_size),
            name_bytes,
        );
    }
    buf
}

pub(crate) fn stop_session_by_name(session_name_w: &[u16]) {
    let mut props_buf = build_trace_properties(session_name_w);
    let props_ptr = props_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(session_name_w.as_ptr()),
            props_ptr,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

pub struct EtwCollector {
    session_name_w: Vec<u16>,
    session_handle: CONTROLTRACE_HANDLE,
    trace_handle: PROCESSTRACE_HANDLE,
    accum: Arc<Mutex<EtwAccum>>,
    worker: Option<JoinHandle<()>>,
}

unsafe impl Send for EtwCollector {}

impl EtwCollector {
    /// Starts a real-time kernel ETW session for per-process DiskIo and TcpIp/UdpIp events.
    /// Requires Administrator privileges.
    pub fn start() -> Result<Self, WIN32_ERROR> {
        let session_name_w: Vec<u16> = SESSION_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        // Clean up any orphaned session from an earlier ungraceful exit.
        stop_session_by_name(&session_name_w);

        let mut props_buf = build_trace_properties(&session_name_w);
        let props_ptr = props_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let mut session_handle = CONTROLTRACE_HANDLE::default();

        let start_err = unsafe {
            StartTraceW(
                &mut session_handle,
                PCWSTR(session_name_w.as_ptr()),
                props_ptr,
            )
        };
        if start_err != ERROR_SUCCESS {
            return Err(start_err);
        }

        let accum = Arc::new(Mutex::new(EtwAccum::default()));
        let mut logger_name_w = session_name_w.clone();

        let mut logfile = EVENT_TRACE_LOGFILEW::default();
        logfile.LoggerName = PWSTR(logger_name_w.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(event_record_callback);
        logfile.Context = Arc::as_ptr(&accum) as *mut _;

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == u64::MAX {
            stop_session_by_name(&session_name_w);
            return Err(WIN32_ERROR(1));
        }

        let trace_val = trace_handle.Value;
        let accum_keepalive = accum.clone();
        let worker = thread::Builder::new()
            .name("opencontrol-etw".to_string())
            .spawn(move || {
                let _keep = accum_keepalive;
                let handles = [PROCESSTRACE_HANDLE { Value: trace_val }];
                unsafe {
                    let _ = ProcessTrace(&handles, None, None);
                }
            })
            .ok();

        Ok(Self {
            session_name_w,
            session_handle,
            trace_handle,
            accum,
            worker,
        })
    }

    pub fn drain(&self, elapsed_secs: f64, ip_to_alias: &HashMap<IpAddr, String>) -> EtwTick {
        let secs = elapsed_secs.max(0.1);
        let swapped = {
            let Ok(mut guard) = self.accum.lock() else {
                return EtwTick::default();
            };
            std::mem::take(&mut *guard)
        };

        let mut out = EtwTick::default();
        let mut tid_cache = HashMap::new();
        for ((raw_pid, tid, disk_num), (read_b, write_b)) in swapped.disk_bytes {
            let read_bps = (read_b as f64 / secs).round() as u64;
            let write_bps = (write_b as f64 / secs).round() as u64;
            if read_bps == 0 && write_bps == 0 {
                continue;
            }
            let pid = if raw_pid != 0 && raw_pid != u32::MAX {
                raw_pid
            } else {
                resolve_pid_from_thread(tid, &mut tid_cache)
            };
            if pid == 0 {
                continue;
            }
            let disk_id = format!("Disk {disk_num}");
            let entry = out.per_pid_disk.entry((pid, disk_id)).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(read_bps);
            entry.1 = entry.1.saturating_add(write_bps);
        }

        for ((pid, saddr, daddr), (rx_b, tx_b)) in swapped.net_bytes {
            let rx_bps = (rx_b as f64 / secs).round() as u64;
            let tx_bps = (tx_b as f64 / secs).round() as u64;
            if rx_bps == 0 && tx_bps == 0 {
                continue;
            }
            let tot = out.per_pid_total_net.entry(pid).or_insert((0, 0));
            tot.0 = tot.0.saturating_add(rx_bps);
            tot.1 = tot.1.saturating_add(tx_bps);

            if let Some(if_id) = ip_to_alias
                .get(&saddr)
                .or_else(|| ip_to_alias.get(&daddr))
            {
                let entry = out
                    .per_pid_net
                    .entry((pid, if_id.clone()))
                    .or_insert((0, 0));
                entry.0 = entry.0.saturating_add(rx_bps);
                entry.1 = entry.1.saturating_add(tx_bps);
            }
        }

        out
    }
}

impl Drop for EtwCollector {
    fn drop(&mut self) {
        let mut props_buf = build_trace_properties(&self.session_name_w);
        let props_ptr = props_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        unsafe {
            let _ = ControlTraceW(
                self.session_handle,
                PCWSTR(self.session_name_w.as_ptr()),
                props_ptr,
                EVENT_TRACE_CONTROL_STOP,
            );
            let _ = CloseTrace(self.trace_handle);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_process_elevated_runs_without_panic() {
        let _ = is_process_elevated();
    }

    #[test]
    fn parse_disk_io_payload_extracts_disk_and_size() {
        let mut buf = [0u8; 52];
        buf[0..4].copy_from_slice(&2u32.to_ne_bytes());
        buf[8..12].copy_from_slice(&4096u32.to_ne_bytes());
        buf[48..52].copy_from_slice(&7777u32.to_ne_bytes());
        let ev = parse_disk_io_payload(&buf).expect("valid 52-byte disk payload");
        assert_eq!(ev.disk_number, 2);
        assert_eq!(ev.transfer_size, 4096);
        assert_eq!(ev.issuing_thread_id, Some(7777));

        let ev_short = parse_disk_io_payload(&buf[..12]).expect("valid 12-byte disk payload");
        assert_eq!(ev_short.issuing_thread_id, None);
        assert_eq!(parse_disk_io_payload(&buf[..8]), None);
    }

    #[test]
    fn parse_net_ipv4_and_ipv6_payloads() {
        let mut v4 = [0u8; 16];
        v4[0..4].copy_from_slice(&1234u32.to_ne_bytes());
        v4[4..8].copy_from_slice(&1500u32.to_ne_bytes());
        v4[8..12].copy_from_slice(&[93, 184, 216, 34]);
        v4[12..16].copy_from_slice(&[192, 168, 1, 50]);
        let ev4 = parse_net_ipv4_payload(&v4, true).expect("valid ipv4");
        assert_eq!(ev4.pid, 1234);
        assert_eq!(ev4.size, 1500);
        assert!(ev4.is_send);
        assert_eq!(ev4.saddr, IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50)));
        assert_eq!(ev4.daddr, IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)));

        let mut v6 = [0u8; 40];
        v6[0..4].copy_from_slice(&5678u32.to_ne_bytes());
        v6[4..8].copy_from_slice(&2048u32.to_ne_bytes());
        v6[8..24].copy_from_slice(&Ipv6Addr::LOCALHOST.octets());
        v6[24..40].copy_from_slice(&Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1).octets());
        let ev6 = parse_net_ipv6_payload(&v6, false).expect("valid ipv6");
        assert_eq!(ev6.pid, 5678);
        assert_eq!(ev6.size, 2048);
        assert!(!ev6.is_send);
        assert_eq!(ev6.daddr, IpAddr::V6(Ipv6Addr::LOCALHOST));
    }
}
