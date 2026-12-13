//! On-demand live file activity via a kernel ETW `FileIo` session (`OpenControlFileTrace`).
//!
//! Requires an elevated service. The session coexists with `OpenControlKernelTrace`
//! (`etw.rs`) because both use `EVENT_TRACE_SYSTEM_LOGGER_MODE`. Events are aggregated in the
//! callback per `(pid, path)` for the *target* PIDs only and bounded, so the cost of an idle or
//! forgotten trace stays small. `FileTraceManager` auto-stops a trace nobody is polling.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use opencontrol_common::{FileActivityEntry, FileTraceSnapshot};
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, CloseTrace, ControlTraceW, EVENT_RECORD, EVENT_TRACE_CONTROL_STOP,
    EVENT_TRACE_FLAG_DISK_FILE_IO, EVENT_TRACE_FLAG_FILE_IO, EVENT_TRACE_FLAG_FILE_IO_INIT,
    EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES, OpenTraceW, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, ProcessTrace, StartTraceW,
};
use windows::core::{GUID, PCWSTR, PWSTR};

use crate::etw::{
    build_trace_properties_with_flags, is_process_elevated, resolve_pid_from_thread,
    stop_session_by_name,
};

const SESSION_NAME: &str = "OpenControlFileTrace";
// FileIo: {90cbdc39-4a3e-11d1-84f4-0000f80464e3}
const FILE_IO_GUID: GUID = GUID::from_u128(0x90cbdc39_4a3e_11d1_84f4_0000f80464e3);

/// Max distinct `(pid, path)` rows kept; further new rows only bump `dropped_events`.
pub const MAX_ENTRIES: usize = 2000;
const MAX_NAME_CACHE: usize = 100_000;
const MAX_TID_CACHE: usize = 20_000;
/// A trace nobody polls for this long is stopped by `reap_idle`.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

pub const OP_CREATE: u8 = 1;
pub const OP_READ: u8 = 2;
pub const OP_WRITE: u8 = 4;
pub const OP_DELETE: u8 = 8;
pub const OP_RENAME: u8 = 16;

const OPCODE_NAME: u8 = 0;
const OPCODE_FILE_CREATE: u8 = 32;
const OPCODE_FILE_DELETE_NAME: u8 = 35;
const OPCODE_FILE_RUNDOWN: u8 = 36;
const OPCODE_CREATE: u8 = 64;
const OPCODE_READ: u8 = 67;
const OPCODE_WRITE: u8 = 68;
const OPCODE_DELETE: u8 = 70;
const OPCODE_RENAME: u8 = 71;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTraceError {
    NeedsElevation,
    Win32(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedFileEvent {
    pub op: u8,
    pub tid: u32,
    pub file_object: u64,
    pub io_size: u32,
    /// Device-form path carried by the event (`Name` / `FileCreate` / `Create`), if any.
    pub name: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Payload parsing (x64 classic-MOF layouts)
// ---------------------------------------------------------------------------------------------

fn rd_u32(d: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(d.get(off..off + 4)?.try_into().ok()?))
}

fn rd_u64(d: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(d.get(off..off + 8)?.try_into().ok()?))
}

fn rd_wstr(d: &[u8], off: usize) -> Option<String> {
    let bytes = d.get(off..)?;
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_ne_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    (!units.is_empty()).then(|| String::from_utf16_lossy(&units))
}

pub fn parse_file_event(opcode: u8, d: &[u8]) -> Option<ParsedFileEvent> {
    match opcode {
        OPCODE_NAME | OPCODE_FILE_CREATE | OPCODE_FILE_DELETE_NAME | OPCODE_FILE_RUNDOWN => {
            Some(ParsedFileEvent {
                op: 0,
                tid: 0,
                file_object: rd_u64(d, 0)?,
                io_size: 0,
                name: Some(rd_wstr(d, 8)?),
            })
        }
        OPCODE_CREATE => Some(ParsedFileEvent {
            op: OP_CREATE,
            tid: rd_u32(d, 8)?,
            file_object: rd_u64(d, 16)?,
            io_size: 0,
            name: rd_wstr(d, 36),
        }),
        OPCODE_READ | OPCODE_WRITE => Some(ParsedFileEvent {
            op: if opcode == OPCODE_READ { OP_READ } else { OP_WRITE },
            tid: rd_u32(d, 16)?,
            file_object: rd_u64(d, 24)?,
            io_size: rd_u32(d, 40)?,
            name: None,
        }),
        OPCODE_DELETE | OPCODE_RENAME => Some(ParsedFileEvent {
            op: if opcode == OPCODE_DELETE { OP_DELETE } else { OP_RENAME },
            tid: rd_u32(d, 8)?,
            file_object: rd_u64(d, 16)?,
            io_size: 0,
            name: None,
        }),
        _ => None,
    }
}

pub fn ops_to_strings(mask: u8) -> Vec<String> {
    [
        (OP_CREATE, "create"),
        (OP_READ, "read"),
        (OP_WRITE, "write"),
        (OP_DELETE, "delete"),
        (OP_RENAME, "rename"),
    ]
    .iter()
    .filter(|(bit, _)| mask & bit != 0)
    .map(|(_, name)| (*name).to_string())
    .collect()
}

/// Maps `\Device\HarddiskVolumeN\...` to `C:\...` using `(device, "C:")` pairs.
pub fn translate_device_path(path: &str, devices: &[(String, String)]) -> String {
    let lower = path.to_ascii_lowercase();
    for (device, drive) in devices {
        let dev = device.to_ascii_lowercase();
        if lower.starts_with(&dev)
            && (path.len() == device.len() || path.as_bytes().get(device.len()) == Some(&b'\\'))
        {
            return format!("{}{}", drive, &path[device.len()..]);
        }
    }
    path.to_string()
}

fn load_dos_devices() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:", letter as char);
        let wide: Vec<u16> = drive.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = vec![0u16; 512];
        let n = unsafe { QueryDosDeviceW(PCWSTR(wide.as_ptr()), Some(&mut buf)) } as usize;
        if n == 0 {
            continue;
        }
        // First string of the double-NUL list is the active target.
        let end = buf[..n].iter().position(|c| *c == 0).unwrap_or(n);
        let device = String::from_utf16_lossy(&buf[..end]);
        if device.starts_with("\\Device\\") {
            out.push((device, drive));
        }
    }
    out
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Aggregation state shared with the ETW callback
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
struct Entry {
    ops: u8,
    read_bytes: u64,
    write_bytes: u64,
    event_count: u64,
    last_seen_ms: i64,
}

#[derive(Debug, Default)]
struct TraceState {
    targets: HashSet<u32>,
    names: HashMap<u64, String>,
    tid_to_pid: HashMap<u32, u32>,
    entries: HashMap<(u32, String), Entry>,
    dropped: u64,
    unresolved: u64,
}

impl TraceState {
    fn handle(&mut self, raw_pid: u32, ev: ParsedFileEvent) {
        if let Some(name) = ev.name.as_ref() {
            if self.names.len() >= MAX_NAME_CACHE {
                self.names.clear();
            }
            self.names.insert(ev.file_object, name.clone());
        }
        if ev.op == 0 {
            return;
        }
        let pid = if raw_pid != 0 && raw_pid != u32::MAX {
            raw_pid
        } else {
            if self.tid_to_pid.len() >= MAX_TID_CACHE {
                self.tid_to_pid.clear();
            }
            resolve_pid_from_thread(ev.tid, &mut self.tid_to_pid)
        };
        if pid == 0 || !self.targets.contains(&pid) {
            return;
        }
        let Some(path) = self.names.get(&ev.file_object).cloned() else {
            self.unresolved += 1;
            return;
        };
        let key = (pid, path);
        if !self.entries.contains_key(&key) && self.entries.len() >= MAX_ENTRIES {
            self.dropped += 1;
            return;
        }
        let e = self.entries.entry(key).or_default();
        e.ops |= ev.op;
        e.event_count += 1;
        e.last_seen_ms = now_ms();
        match ev.op {
            OP_READ => e.read_bytes = e.read_bytes.saturating_add(ev.io_size as u64),
            OP_WRITE => e.write_bytes = e.write_bytes.saturating_add(ev.io_size as u64),
            _ => {}
        }
    }
}

unsafe extern "system" fn file_event_callback(record_ptr: *mut EVENT_RECORD) {
    if record_ptr.is_null() {
        return;
    }
    let record = unsafe { &*record_ptr };
    if record.EventHeader.ProviderId != FILE_IO_GUID {
        return;
    }
    let state_ptr = record.UserContext as *const Mutex<TraceState>;
    if state_ptr.is_null() {
        return;
    }
    let data = if record.UserData.is_null() || record.UserDataLength == 0 {
        &[][..]
    } else {
        unsafe {
            std::slice::from_raw_parts(record.UserData as *const u8, record.UserDataLength as usize)
        }
    };
    let Some(ev) = parse_file_event(record.EventHeader.EventDescriptor.Opcode, data) else {
        return;
    };
    if let Ok(mut state) = unsafe { &*state_ptr }.lock() {
        state.handle(record.EventHeader.ProcessId, ev);
    }
}

// ---------------------------------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------------------------------

pub struct FileTraceSession {
    session_name_w: Vec<u16>,
    session_handle: CONTROLTRACE_HANDLE,
    trace_handle: PROCESSTRACE_HANDLE,
    state: Arc<Mutex<TraceState>>,
    devices: Vec<(String, String)>,
    started_at_ms: i64,
    worker: Option<JoinHandle<()>>,
}

unsafe impl Send for FileTraceSession {}

impl FileTraceSession {
    pub fn start(targets: &[u32]) -> Result<Self, FileTraceError> {
        if !is_process_elevated() {
            return Err(FileTraceError::NeedsElevation);
        }
        let session_name_w: Vec<u16> = SESSION_NAME.encode_utf16().chain(std::iter::once(0)).collect();
        // Clean up an orphan from an earlier ungraceful exit.
        stop_session_by_name(&session_name_w);

        let flags = EVENT_TRACE_FLAG_FILE_IO | EVENT_TRACE_FLAG_FILE_IO_INIT | EVENT_TRACE_FLAG_DISK_FILE_IO;
        let mut props_buf = build_trace_properties_with_flags(&session_name_w, flags);
        let props_ptr = props_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let mut session_handle = CONTROLTRACE_HANDLE::default();
        let err = unsafe {
            StartTraceW(&mut session_handle, PCWSTR(session_name_w.as_ptr()), props_ptr)
        };
        if err != ERROR_SUCCESS {
            return Err(FileTraceError::Win32(err.0));
        }

        let state = Arc::new(Mutex::new(TraceState {
            targets: targets.iter().copied().collect(),
            ..Default::default()
        }));
        let mut logger_name_w = session_name_w.clone();
        let mut logfile = EVENT_TRACE_LOGFILEW::default();
        logfile.LoggerName = PWSTR(logger_name_w.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(file_event_callback);
        logfile.Context = Arc::as_ptr(&state) as *mut _;

        let trace_handle = unsafe { OpenTraceW(&mut logfile) };
        if trace_handle.Value == u64::MAX {
            stop_session_by_name(&session_name_w);
            return Err(FileTraceError::Win32(WIN32_ERROR(1).0));
        }

        let trace_val = trace_handle.Value;
        let keepalive = state.clone();
        let worker = thread::Builder::new()
            .name("opencontrol-file-etw".to_string())
            .spawn(move || {
                let _keep = keepalive;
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
            state,
            devices: load_dos_devices(),
            started_at_ms: now_ms(),
            worker,
        })
    }

    /// Retargets the trace and clears previously captured rows.
    pub fn set_targets(&mut self, targets: &[u32]) {
        if let Ok(mut s) = self.state.lock() {
            s.targets = targets.iter().copied().collect();
            s.entries.clear();
            s.dropped = 0;
            s.unresolved = 0;
        }
        self.started_at_ms = now_ms();
    }

    pub fn snapshot(&self) -> FileTraceSnapshot {
        let Ok(s) = self.state.lock() else {
            return FileTraceSnapshot::default();
        };
        let mut entries: Vec<FileActivityEntry> = s
            .entries
            .iter()
            .map(|((pid, path), e)| FileActivityEntry {
                pid: *pid,
                path: translate_device_path(path, &self.devices),
                ops: ops_to_strings(e.ops),
                read_bytes: e.read_bytes,
                write_bytes: e.write_bytes,
                event_count: e.event_count,
                last_seen_ms: e.last_seen_ms,
            })
            .collect();
        entries.sort_by(|a, b| b.last_seen_ms.cmp(&a.last_seen_ms).then_with(|| a.path.cmp(&b.path)));
        let mut target_pids: Vec<u32> = s.targets.iter().copied().collect();
        target_pids.sort_unstable();
        FileTraceSnapshot {
            active: true,
            requires_elevation: false,
            target_pids,
            started_at_ms: self.started_at_ms,
            dropped_events: s.dropped,
            unresolved_events: s.unresolved,
            entries,
        }
    }
}

impl Drop for FileTraceSession {
    fn drop(&mut self) {
        let mut props_buf = build_trace_properties_with_flags(
            &self.session_name_w,
            EVENT_TRACE_FLAG_FILE_IO | EVENT_TRACE_FLAG_FILE_IO_INIT | EVENT_TRACE_FLAG_DISK_FILE_IO,
        );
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

// ---------------------------------------------------------------------------------------------
// Manager (one shared trace for the service)
// ---------------------------------------------------------------------------------------------

struct ManagerInner {
    session: Option<FileTraceSession>,
    last_poll: Instant,
}

pub struct FileTraceManager {
    inner: Mutex<ManagerInner>,
}

impl Default for FileTraceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl FileTraceManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(ManagerInner {
                session: None,
                last_poll: Instant::now(),
            }),
        }
    }

    /// Starts (or retargets) the trace. Returns an inactive snapshot with `requires_elevation`
    /// when the service is not elevated.
    pub fn start(&self, pids: &[u32]) -> FileTraceSnapshot {
        let Ok(mut inner) = self.inner.lock() else {
            return FileTraceSnapshot::default();
        };
        inner.last_poll = Instant::now();
        if let Some(session) = inner.session.as_mut() {
            session.set_targets(pids);
            return session.snapshot();
        }
        match FileTraceSession::start(pids) {
            Ok(session) => {
                let snap = session.snapshot();
                inner.session = Some(session);
                snap
            }
            Err(FileTraceError::NeedsElevation) => FileTraceSnapshot {
                requires_elevation: true,
                target_pids: pids.to_vec(),
                ..Default::default()
            },
            Err(FileTraceError::Win32(_)) => FileTraceSnapshot {
                target_pids: pids.to_vec(),
                ..Default::default()
            },
        }
    }

    /// Current snapshot; polling keeps the trace alive.
    pub fn snapshot(&self) -> FileTraceSnapshot {
        let Ok(mut inner) = self.inner.lock() else {
            return FileTraceSnapshot::default();
        };
        inner.last_poll = Instant::now();
        match inner.session.as_ref() {
            Some(s) => s.snapshot(),
            None => FileTraceSnapshot {
                requires_elevation: !is_process_elevated(),
                ..Default::default()
            },
        }
    }

    pub fn stop(&self) -> FileTraceSnapshot {
        if let Ok(mut inner) = self.inner.lock() {
            inner.session = None;
        }
        FileTraceSnapshot::default()
    }

    /// Stops the trace if nobody polled it for `max_idle`. Returns `true` if it stopped one.
    pub fn reap_idle(&self, max_idle: Duration) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        if inner.session.is_some() && inner.last_poll.elapsed() >= max_idle {
            inner.session = None;
            return true;
        }
        false
    }

    pub fn is_active(&self) -> bool {
        self.inner.lock().map(|i| i.session.is_some()).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wstr(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(|u| u.to_ne_bytes())
            .collect()
    }

    #[test]
    fn parses_name_event() {
        let mut d = Vec::new();
        d.extend_from_slice(&0xDEAD_u64.to_ne_bytes());
        d.extend(wstr(r"\Device\HarddiskVolume3\a.txt"));
        let ev = parse_file_event(OPCODE_FILE_CREATE, &d).unwrap();
        assert_eq!(ev.file_object, 0xDEAD);
        assert_eq!(ev.op, 0);
        assert_eq!(ev.name.as_deref(), Some(r"\Device\HarddiskVolume3\a.txt"));
    }

    #[test]
    fn parses_create_read_write_and_delete_layouts() {
        // Create: IrpPtr@0, TTID@8, FileObject@16, ..., OpenPath@36
        let mut c = vec![0u8; 36];
        c[8..12].copy_from_slice(&77u32.to_ne_bytes());
        c[16..24].copy_from_slice(&0xBEEF_u64.to_ne_bytes());
        c.extend(wstr(r"\Device\HarddiskVolume3\new.txt"));
        let ev = parse_file_event(OPCODE_CREATE, &c).unwrap();
        assert_eq!((ev.op, ev.tid, ev.file_object), (OP_CREATE, 77, 0xBEEF));
        assert!(ev.name.unwrap().ends_with("new.txt"));

        // Read/Write: TTID@16, FileObject@24, IoSize@40
        let mut rw = vec![0u8; 48];
        rw[16..20].copy_from_slice(&9u32.to_ne_bytes());
        rw[24..32].copy_from_slice(&0xBEEF_u64.to_ne_bytes());
        rw[40..44].copy_from_slice(&4096u32.to_ne_bytes());
        let r = parse_file_event(OPCODE_READ, &rw).unwrap();
        assert_eq!((r.op, r.tid, r.io_size), (OP_READ, 9, 4096));
        assert_eq!(parse_file_event(OPCODE_WRITE, &rw).unwrap().op, OP_WRITE);

        // Delete/Rename: TTID@8, FileObject@16
        let mut info = vec![0u8; 48];
        info[8..12].copy_from_slice(&5u32.to_ne_bytes());
        info[16..24].copy_from_slice(&0xCAFE_u64.to_ne_bytes());
        let d = parse_file_event(OPCODE_DELETE, &info).unwrap();
        assert_eq!((d.op, d.tid, d.file_object), (OP_DELETE, 5, 0xCAFE));
        assert_eq!(parse_file_event(OPCODE_RENAME, &info).unwrap().op, OP_RENAME);
    }

    #[test]
    fn rejects_short_payloads_and_unknown_opcodes() {
        assert!(parse_file_event(OPCODE_READ, &[0u8; 10]).is_none());
        assert!(parse_file_event(OPCODE_FILE_CREATE, &[0u8; 8]).is_none());
        assert!(parse_file_event(250, &[0u8; 64]).is_none());
    }

    #[test]
    fn translates_device_paths_to_drive_letters() {
        let devs = vec![
            (r"\Device\HarddiskVolume3".to_string(), "C:".to_string()),
            (r"\Device\HarddiskVolume30".to_string(), "D:".to_string()),
        ];
        assert_eq!(
            translate_device_path(r"\Device\HarddiskVolume3\Users\x.txt", &devs),
            r"C:\Users\x.txt"
        );
        assert_eq!(
            translate_device_path(r"\Device\HarddiskVolume30\y", &devs),
            r"D:\y"
        );
        assert_eq!(translate_device_path(r"\Device\Other\z", &devs), r"\Device\Other\z");
    }

    #[test]
    fn ops_mask_to_strings() {
        assert_eq!(ops_to_strings(OP_READ | OP_WRITE), vec!["read", "write"]);
        assert!(ops_to_strings(0).is_empty());
    }

    fn ev(op: u8, fo: u64, size: u32, name: Option<&str>) -> ParsedFileEvent {
        ParsedFileEvent {
            op,
            tid: 1,
            file_object: fo,
            io_size: size,
            name: name.map(str::to_string),
        }
    }

    #[test]
    fn state_aggregates_only_target_pids_and_resolves_names() {
        let mut s = TraceState::default();
        s.targets.insert(100);
        s.handle(100, ev(0, 1, 0, Some(r"\Device\V\a")));
        s.handle(100, ev(OP_READ, 1, 10, None));
        s.handle(100, ev(OP_READ, 1, 5, None));
        s.handle(100, ev(OP_WRITE, 1, 7, None));
        s.handle(200, ev(OP_READ, 1, 99, None)); // not a target
        s.handle(100, ev(OP_READ, 2, 1, None)); // unknown file object
        let e = &s.entries[&(100, r"\Device\V\a".to_string())];
        assert_eq!((e.read_bytes, e.write_bytes, e.event_count), (15, 7, 3));
        assert_eq!(e.ops, OP_READ | OP_WRITE);
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.unresolved, 1);
    }

    #[test]
    fn state_caps_entries_and_counts_drops() {
        let mut s = TraceState::default();
        s.targets.insert(1);
        for i in 0..(MAX_ENTRIES as u64 + 5) {
            s.handle(1, ev(0, i, 0, Some(&format!("\\Device\\V\\f{i}"))));
            s.handle(1, ev(OP_READ, i, 1, None));
        }
        assert_eq!(s.entries.len(), MAX_ENTRIES);
        assert_eq!(s.dropped, 5);
    }

    #[test]
    fn manager_without_elevation_reports_requirement_and_reaps_nothing() {
        let m = FileTraceManager::new();
        assert!(!m.reap_idle(Duration::ZERO));
        if !is_process_elevated() {
            let snap = m.start(&[std::process::id()]);
            assert!(snap.requires_elevation && !snap.active);
            assert!(!m.is_active());
        }
        let _ = m.stop();
    }

    #[test]
    fn live_trace_sees_own_file_writes_when_elevated() {
        if !is_process_elevated() {
            eprintln!("skipped: needs an elevated shell");
            return;
        }
        let me = std::process::id();
        let session = FileTraceSession::start(&[me]).expect("elevated trace starts");
        let path = std::env::temp_dir().join(format!("oc_filetrace_{me}.tmp"));
        for _ in 0..20 {
            std::fs::write(&path, vec![b'x'; 8192]).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            let snap = session.snapshot();
            if snap.entries.iter().any(|e| {
                e.path.to_lowercase().ends_with(&format!("oc_filetrace_{me}.tmp"))
                    && e.write_bytes > 0
            }) {
                let _ = std::fs::remove_file(&path);
                return;
            }
        }
        let _ = std::fs::remove_file(&path);
        panic!("did not observe own file write via ETW");
    }
}
