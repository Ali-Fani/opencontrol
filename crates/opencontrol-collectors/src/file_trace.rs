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

use opencontrol_common::{FILE_HISTORY_BUCKET_MS, FileActivityEntry, FileTraceSnapshot};
use windows::Win32::Foundation::{ERROR_NOT_ENOUGH_MEMORY, ERROR_SUCCESS, WIN32_ERROR};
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
/// Separate kernel-logger session for the opt-in background recorder, so it never collides with
/// (or gets retargeted by) the on-demand "Live Activity" trace.
const HISTORY_SESSION_NAME: &str = "OpenControlFileHistory";
// FileIo: {90cbdc39-4a3e-11d1-84f4-0000f80464e3}
const FILE_IO_GUID: GUID = GUID::from_u128(0x90cbdc39_4a3e_11d1_84f4_0000f80464e3);

/// Max distinct `(pid, path)` rows kept; further new rows only bump `dropped_events`.
pub const MAX_ENTRIES: usize = 2000;
const MAX_NAME_CACHE: usize = 100_000;
const MAX_TID_CACHE: usize = 20_000;
/// Max distinct `(pid, path)` rows held between two recorder flushes.
pub const HISTORY_MAX_ENTRIES: usize = 50_000;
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
    /// Record every process (recorder mode) instead of only `targets`.
    all_pids: bool,
    /// PIDs never recorded (the service itself, so its own database writes don't feed back).
    exclude: HashSet<u32>,
    /// Row cap; `0` means [`MAX_ENTRIES`].
    max_entries: usize,
    names: HashMap<u64, String>,
    tid_to_pid: HashMap<u32, u32>,
    /// Keyed by `(bucket start, pid, path)`; the bucket is `0` unless `bucket_ms > 0` (recorder).
    entries: HashMap<EntryKey, Entry>,
    /// Event-time bucket length in ms; `0` aggregates over the whole session instead.
    bucket_ms: i64,
    dropped: u64,
    unresolved: u64,
    diag: Diagnostics,
}

/// Cheap counters + a few raw payload samples, used to debug layout/delivery problems.
#[derive(Debug, Default)]
struct Diagnostics {
    /// `Some(code)` once the `ProcessTrace` worker returned (0 = clean end).
    process_trace_exit: Option<u32>,
    open_trace_handle: u64,
    events_total: u64,
    events_other_provider: u64,
    /// opcode -> count for the FileIo provider
    opcode_counts: HashMap<u8, u64>,
    /// First few `(opcode, header_pid, header_tid, payload_len, first 64 payload bytes)` per opcode.
    samples: Vec<(u8, u32, u32, usize, Vec<u8>)>,
}

const SAMPLES_PER_OPCODE: usize = 3;

type EntryKey = (i64, u32, String);

impl Diagnostics {
    fn record(&mut self, opcode: u8, pid: u32, tid: u32, data: &[u8]) {
        *self.opcode_counts.entry(opcode).or_default() += 1;
        if self.samples.iter().filter(|s| s.0 == opcode).count() < SAMPLES_PER_OPCODE {
            self.samples
                .push((opcode, pid, tid, data.len(), data[..data.len().min(64)].to_vec()));
        }
    }
}

impl TraceState {
    fn handle(&mut self, raw_pid: u32, ev: ParsedFileEvent) {
        self.handle_at(now_ms(), raw_pid, ev);
    }

    /// Same as [`Self::handle`] with an explicit event time (so bucketing is testable).
    fn handle_at(&mut self, at_ms: i64, raw_pid: u32, ev: ParsedFileEvent) {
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
        if pid == 0 || self.exclude.contains(&pid) || (!self.all_pids && !self.targets.contains(&pid)) {
            return;
        }
        let Some(path) = self.names.get(&ev.file_object).cloned() else {
            self.unresolved += 1;
            return;
        };
        let bucket = if self.bucket_ms > 0 {
            at_ms.div_euclid(self.bucket_ms) * self.bucket_ms
        } else {
            0
        };
        let key = (bucket, pid, path);
        let cap = if self.max_entries == 0 { MAX_ENTRIES } else { self.max_entries };
        if !self.entries.contains_key(&key) && self.entries.len() >= cap {
            self.dropped += 1;
            return;
        }
        let e = self.entries.entry(key).or_default();
        e.ops |= ev.op;
        e.event_count += 1;
        e.last_seen_ms = at_ms;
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
    let state_ptr = record.UserContext as *const Mutex<TraceState>;
    if state_ptr.is_null() {
        return;
    }
    if record.EventHeader.ProviderId != FILE_IO_GUID {
        if let Ok(mut state) = unsafe { &*state_ptr }.lock() {
            state.diag.events_total += 1;
            state.diag.events_other_provider += 1;
        }
        return;
    }
    let data = if record.UserData.is_null() || record.UserDataLength == 0 {
        &[][..]
    } else {
        unsafe {
            std::slice::from_raw_parts(record.UserData as *const u8, record.UserDataLength as usize)
        }
    };
    let opcode = record.EventHeader.EventDescriptor.Opcode;
    let parsed = parse_file_event(opcode, data);
    if let Ok(mut state) = unsafe { &*state_ptr }.lock() {
        state.diag.events_total += 1;
        state
            .diag
            .record(opcode, record.EventHeader.ProcessId, record.EventHeader.ThreadId, data);
        if let Some(ev) = parsed {
            state.handle(record.EventHeader.ProcessId, ev);
        }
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
        Self::start_with(
            SESSION_NAME,
            TraceState {
                targets: targets.iter().copied().collect(),
                ..Default::default()
            },
        )
    }

    fn start_with(session_name: &str, initial: TraceState) -> Result<Self, FileTraceError> {
        Self::start_with_spawner(session_name, initial, |job| {
            thread::Builder::new()
                .name("opencontrol-file-etw".to_string())
                .spawn(job)
        })
    }

    /// `spawn` starts the `ProcessTrace` consumer thread (injectable so tests can make it fail).
    fn start_with_spawner(
        session_name: &str,
        initial: TraceState,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> std::io::Result<JoinHandle<()>>,
    ) -> Result<Self, FileTraceError> {
        if !is_process_elevated() {
            return Err(FileTraceError::NeedsElevation);
        }
        let session_name_w: Vec<u16> = session_name.encode_utf16().chain(std::iter::once(0)).collect();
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

        let state = Arc::new(Mutex::new(initial));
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
        if let Ok(mut s) = state.lock() {
            s.diag.open_trace_handle = trace_val;
        }
        let keepalive = state.clone();
        let worker = spawn(Box::new(move || {
            let handles = [PROCESSTRACE_HANDLE { Value: trace_val }];
            let status = unsafe { ProcessTrace(&handles, None, None) };
            if let Ok(mut s) = keepalive.lock() {
                s.diag.process_trace_exit = Some(status.0);
            }
        }));
        let worker = match worker {
            Ok(handle) => Some(handle),
            Err(_) => {
                // Nothing would consume events: release both ETW handles instead of reporting an
                // active trace that never delivers anything.
                unsafe {
                    let _ = CloseTrace(trace_handle);
                }
                stop_session_by_name(&session_name_w);
                return Err(FileTraceError::Win32(ERROR_NOT_ENOUGH_MEMORY.0));
            }
        };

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

    /// Takes every captured row (resetting the counters) so the caller can persist it.
    pub fn drain(&self) -> (Vec<FileActivityEntry>, u64) {
        let Ok(mut s) = self.state.lock() else {
            return (Vec::new(), 0);
        };
        let entries = std::mem::take(&mut s.entries)
            .into_iter()
            .map(|((bucket, pid, path), e)| FileActivityEntry {
                pid,
                path: translate_device_path(&path, &self.devices),
                ops: ops_to_strings(e.ops),
                read_bytes: e.read_bytes,
                write_bytes: e.write_bytes,
                event_count: e.event_count,
                last_seen_ms: e.last_seen_ms,
                bucket_start_ms: bucket,
            })
            .collect();
        let dropped = std::mem::take(&mut s.dropped);
        s.unresolved = 0;
        (entries, dropped)
    }

    /// `false` once the `ProcessTrace` worker has exited (the session no longer delivers events).
    pub fn is_running(&self) -> bool {
        self.state
            .lock()
            .map(|s| s.diag.process_trace_exit.is_none())
            .unwrap_or(false)
    }

    pub fn snapshot(&self) -> FileTraceSnapshot {
        let Ok(s) = self.state.lock() else {
            return FileTraceSnapshot::default();
        };
        let running = s.diag.process_trace_exit.is_none();
        let mut entries: Vec<FileActivityEntry> = s
            .entries
            .iter()
            .map(|((bucket, pid, path), e)| FileActivityEntry {
                pid: *pid,
                path: translate_device_path(path, &self.devices),
                ops: ops_to_strings(e.ops),
                read_bytes: e.read_bytes,
                write_bytes: e.write_bytes,
                event_count: e.event_count,
                last_seen_ms: e.last_seen_ms,
                bucket_start_ms: *bucket,
            })
            .collect();
        entries.sort_by(|a, b| b.last_seen_ms.cmp(&a.last_seen_ms).then_with(|| a.path.cmp(&b.path)));
        let mut target_pids: Vec<u32> = s.targets.iter().copied().collect();
        target_pids.sort_unstable();
        FileTraceSnapshot {
            active: running,
            requires_elevation: false,
            target_pids,
            started_at_ms: self.started_at_ms,
            dropped_events: s.dropped,
            unresolved_events: s.unresolved,
            entries,
        }
    }
}

impl FileTraceSession {
    /// Human-readable dump of what the callback has seen (for troubleshooting only).
    pub fn debug_report(&self) -> String {
        let Ok(s) = self.state.lock() else {
            return "state poisoned".to_string();
        };
        let mut out = format!(
            "process_trace_exit={:?} open_trace_handle={:#x}\n",
            s.diag.process_trace_exit, s.diag.open_trace_handle
        );
        out.push_str(&format!(
            "events_total={} other_provider={} entries={} unresolved={} dropped={} names_cached={} targets={:?}\n",
            s.diag.events_total,
            s.diag.events_other_provider,
            s.entries.len(),
            s.unresolved,
            s.dropped,
            s.names.len(),
            s.targets
        ));
        let mut counts: Vec<_> = s.diag.opcode_counts.iter().collect();
        counts.sort();
        out.push_str(&format!("fileio opcode counts: {counts:?}\n"));
        for (op, pid, tid, len, bytes) in &s.diag.samples {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
            out.push_str(&format!("op={op} hdr_pid={pid} hdr_tid={tid} len={len}: {hex}\n"));
        }
        for ((_, pid, path), e) in s.entries.iter().take(15) {
            out.push_str(&format!(
                "entry pid={pid} {path} ops={} r={} w={} n={}\n",
                e.ops, e.read_bytes, e.write_bytes, e.event_count
            ));
        }
        out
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
        if inner.session.as_ref().is_some_and(|s| !s.is_running()) {
            inner.session = None; // the old worker died; start a fresh trace below
        }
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
        self.inner
            .lock()
            .map(|i| i.session.as_ref().is_some_and(FileTraceSession::is_running))
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------------------------------------
// Background recorder (opt-in file access history)
// ---------------------------------------------------------------------------------------------

/// Owns the always-on, all-process ETW session used to persist file access history.
pub struct FileHistoryRecorder {
    session: Mutex<Option<FileTraceSession>>,
    session_name: String,
}

impl Default for FileHistoryRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl FileHistoryRecorder {
    pub fn new() -> Self {
        Self::with_session_name(HISTORY_SESSION_NAME)
    }

    /// Uses a custom ETW session name (tests use unique names so they never stop a live service).
    pub fn with_session_name(name: impl Into<String>) -> Self {
        Self {
            session: Mutex::new(None),
            session_name: name.into(),
        }
    }

    /// Starts recording if not already running. `exclude` PIDs (e.g. the service) are skipped.
    pub fn start(&self, exclude: &[u32]) -> Result<(), FileTraceError> {
        let Ok(mut guard) = self.session.lock() else {
            return Err(FileTraceError::Win32(0));
        };
        match guard.as_ref() {
            Some(s) if s.is_running() => return Ok(()),
            Some(_) => *guard = None, // worker exited: dispose of the dead session and retry
            None => {}
        }
        let session = FileTraceSession::start_with(
            &self.session_name,
            TraceState {
                all_pids: true,
                exclude: exclude.iter().copied().collect(),
                max_entries: HISTORY_MAX_ENTRIES,
                bucket_ms: FILE_HISTORY_BUCKET_MS,
                ..Default::default()
            },
        )?;
        *guard = Some(session);
        Ok(())
    }

    pub fn stop(&self) {
        if let Ok(mut guard) = self.session.lock() {
            *guard = None;
        }
    }

    pub fn is_active(&self) -> bool {
        self.session
            .lock()
            .map(|g| g.as_ref().is_some_and(FileTraceSession::is_running))
            .unwrap_or(false)
    }

    /// `true` while a session object is retained, even one whose trace thread has exited (its
    /// captured rows can still be drained). Use this, not [`Self::is_active`], for cleanup.
    pub fn has_session(&self) -> bool {
        self.session.lock().map(|g| g.is_some()).unwrap_or(false)
    }

    /// Throws away everything captured but not yet drained (used when the history is cleared).
    pub fn discard_pending(&self) {
        let _ = self.drain();
    }

    /// Takes the rows captured since the previous call, with the count of dropped events.
    pub fn drain(&self) -> Option<(Vec<FileActivityEntry>, u64)> {
        let guard = self.session.lock().ok()?;
        guard.as_ref().map(FileTraceSession::drain)
    }
}

// ---------------------------------------------------------------------------------------------
// Test support: sessions that never touch real ETW
// ---------------------------------------------------------------------------------------------

#[cfg(any(test, feature = "test-support"))]
impl FileTraceSession {
    /// A session holding `entries` that was never connected to ETW, so it needs no elevation.
    /// Dropping it asks Windows to stop a session named like no real one, which is a no-op.
    pub fn detached_with_entries(entries: &[FileActivityEntry]) -> Self {
        let mut state = TraceState::default();
        for e in entries {
            let ops = e.ops.iter().fold(0u8, |m, o| {
                m | match o.as_str() {
                    "create" => OP_CREATE,
                    "read" => OP_READ,
                    "write" => OP_WRITE,
                    "delete" => OP_DELETE,
                    "rename" => OP_RENAME,
                    _ => 0,
                }
            });
            state.entries.insert(
                (e.bucket_start_ms, e.pid, e.path.clone()),
                Entry {
                    ops,
                    read_bytes: e.read_bytes,
                    write_bytes: e.write_bytes,
                    event_count: e.event_count,
                    last_seen_ms: e.last_seen_ms,
                },
            );
        }
        let name = "OpenControlDetachedSessionNeverStarted";
        Self {
            session_name_w: name.encode_utf16().chain(std::iter::once(0)).collect(),
            session_handle: CONTROLTRACE_HANDLE::default(),
            trace_handle: PROCESSTRACE_HANDLE { Value: u64::MAX },
            state: Arc::new(Mutex::new(state)),
            devices: Vec::new(),
            started_at_ms: now_ms(),
            worker: None,
        }
    }

    /// Simulates the `ProcessTrace` worker exiting on its own (the trace stops delivering).
    pub fn mark_worker_exited(&self, status: u32) {
        if let Ok(mut s) = self.state.lock() {
            s.diag.process_trace_exit = Some(status);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FileHistoryRecorder {
    /// Installs a detached session holding `entries` (see [`FileTraceSession::detached_with_entries`]).
    pub fn install_detached_session(&self, entries: &[FileActivityEntry]) {
        if let Ok(mut g) = self.session.lock() {
            *g = Some(FileTraceSession::detached_with_entries(entries));
        }
    }

    /// Simulates the consumer thread dying while a session is installed.
    pub fn simulate_worker_exit(&self) {
        if let Ok(g) = self.session.lock()
            && let Some(s) = g.as_ref()
        {
            s.mark_worker_exited(1);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FileTraceManager {
    pub fn install_detached_session(&self, entries: &[FileActivityEntry]) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.session = Some(FileTraceSession::detached_with_entries(entries));
        }
    }

    pub fn simulate_worker_exit(&self) {
        if let Ok(inner) = self.inner.lock()
            && let Some(s) = inner.session.as_ref()
        {
            s.mark_worker_exited(1);
        }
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
        let e = &s.entries[&(0, 100, r"\Device\V\a".to_string())];
        assert_eq!((e.read_bytes, e.write_bytes, e.event_count), (15, 7, 3));
        assert_eq!(e.ops, OP_READ | OP_WRITE);
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.unresolved, 1);
    }

    #[test]
    fn recorder_mode_records_all_pids_except_excluded() {
        let mut s = TraceState {
            all_pids: true,
            ..Default::default()
        };
        s.exclude.insert(300);
        s.handle(100, ev(0, 1, 0, Some(r"\Device\V\a")));
        s.handle(100, ev(OP_READ, 1, 10, None));
        s.handle(200, ev(OP_WRITE, 1, 4, None)); // not a target, but recorder mode keeps it
        s.handle(300, ev(OP_WRITE, 1, 4, None)); // excluded (the service itself)
        assert_eq!(s.entries.len(), 2);
        assert!(s.entries.contains_key(&(0, 100, r"\Device\V\a".to_string())));
        assert!(s.entries.contains_key(&(0, 200, r"\Device\V\a".to_string())));
        assert!(!s.entries.keys().any(|(_, pid, _)| *pid == 300));
    }

    #[test]
    fn recorder_cap_is_configurable() {
        let mut s = TraceState {
            all_pids: true,
            max_entries: 1,
            ..Default::default()
        };
        s.handle(1, ev(0, 1, 0, Some("a")));
        s.handle(1, ev(0, 2, 0, Some("b")));
        s.handle(1, ev(OP_READ, 1, 1, None));
        s.handle(1, ev(OP_READ, 2, 1, None));
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.dropped, 1);
    }

    #[test]
    fn recorder_without_elevation_does_not_start() {
        if is_process_elevated() {
            return;
        }
        let r = FileHistoryRecorder::with_session_name("OpenControlFileHistoryTestNoElev");
        assert_eq!(r.start(&[]), Err(FileTraceError::NeedsElevation));
        assert!(!r.is_active());
        assert!(r.drain().is_none());
    }

    #[test]
    fn live_recorder_captures_and_drains_when_elevated() {
        if !is_process_elevated() {
            eprintln!("skipped: needs an elevated shell");
            return;
        }
        let me = std::process::id();
        // Unique name: never stops a recorder that a running service owns.
        let recorder = FileHistoryRecorder::with_session_name(format!("OpenControlFileHistoryTest{me}"));
        recorder.start(&[]).expect("elevated recorder starts");
        assert!(recorder.is_active());
        let needle = format!("oc_filehist_{me}.tmp");
        let path = std::env::temp_dir().join(&needle);
        let mut found = None;
        for _ in 0..100 {
            std::fs::write(&path, vec![b'x'; 4096]).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let (rows, _) = recorder.drain().expect("active recorder drains");
            if let Some(row) = rows
                .into_iter()
                .find(|r| r.path.to_lowercase().ends_with(&needle) && r.write_bytes > 0)
            {
                found = Some(row);
                break;
            }
        }
        let _ = std::fs::remove_file(&path);
        let row = found.expect("recorder saw this process writing a file (all-pid mode)");
        assert_eq!(row.pid, me);
        // Real events land in an event-time bucket: aligned, and containing the last event.
        assert!(row.bucket_start_ms > 0);
        assert_eq!(row.bucket_start_ms % FILE_HISTORY_BUCKET_MS, 0);
        assert!(
            row.last_seen_ms >= row.bucket_start_ms
                && row.last_seen_ms < row.bucket_start_ms + FILE_HISTORY_BUCKET_MS,
            "last event {} outside bucket {}",
            row.last_seen_ms,
            row.bucket_start_ms
        );
        // Drained rows are removed: the next drain starts from empty counters.
        let (again, _) = recorder.drain().unwrap();
        assert!(again.iter().all(|r| !(r.pid == me && r.path.to_lowercase().ends_with(&needle) && r.event_count > 50)));
        recorder.stop();
        assert!(!recorder.is_active());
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
        let test_session = format!("{SESSION_NAME}Test{me}");
        let session = FileTraceSession::start_with(
            &test_session,
            TraceState {
                targets: [me].into_iter().collect(),
                ..Default::default()
            },
        )
        .expect("elevated trace starts");
        let path = std::env::temp_dir().join(format!("oc_filetrace_{me}.tmp"));
        // Real-time buffers are flushed on a timer, so allow several seconds for delivery.
        for _ in 0..100 {
            std::fs::write(&path, vec![b'x'; 8192]).unwrap();
            std::thread::sleep(Duration::from_millis(100));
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
        let logman = std::process::Command::new("logman")
            .args(["query", &test_session, "-ets"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_else(|e| format!("logman failed: {e}"));
        panic!(
            "did not observe own file write via ETW\n--- diagnostics ---\n{}\n--- logman ---\n{}",
            session.debug_report(),
            logman
        );
    }

    fn row(pid: u32, path: &str, bucket: i64) -> FileActivityEntry {
        FileActivityEntry {
            pid,
            path: path.to_string(),
            ops: vec!["write".to_string()],
            read_bytes: 0,
            write_bytes: 9,
            event_count: 2,
            last_seen_ms: bucket + 5,
            bucket_start_ms: bucket,
        }
    }

    // ---- event-time buckets -------------------------------------------------------------

    #[test]
    fn recorder_splits_activity_into_event_time_buckets() {
        let mut s = TraceState {
            all_pids: true,
            bucket_ms: 10_000,
            ..Default::default()
        };
        s.handle_at(12_000, 100, ev(0, 1, 0, Some(r"\Device\V\a")));
        s.handle_at(12_000, 100, ev(OP_WRITE, 1, 4, None)); // bucket 10_000
        s.handle_at(19_999, 100, ev(OP_WRITE, 1, 6, None)); // still bucket 10_000
        s.handle_at(20_000, 100, ev(OP_READ, 1, 3, None)); // next bucket starts exactly here
        s.handle_at(47_500, 200, ev(OP_WRITE, 1, 1, None)); // another pid, bucket 40_000
        assert_eq!(s.entries.len(), 3);
        let a = &s.entries[&(10_000, 100, r"\Device\V\a".to_string())];
        assert_eq!((a.event_count, a.write_bytes, a.read_bytes, a.last_seen_ms), (2, 10, 0, 19_999));
        let b = &s.entries[&(20_000, 100, r"\Device\V\a".to_string())];
        assert_eq!((b.event_count, b.read_bytes, b.write_bytes), (1, 3, 0));
        assert!(s.entries.contains_key(&(40_000, 200, r"\Device\V\a".to_string())));
    }

    #[test]
    fn buckets_use_floor_division_for_any_timestamp() {
        let mut s = TraceState {
            all_pids: true,
            bucket_ms: 10_000,
            ..Default::default()
        };
        s.handle_at(0, 1, ev(0, 1, 0, Some(r"\Device\V\z")));
        s.handle_at(0, 1, ev(OP_WRITE, 1, 1, None));
        s.handle_at(9_999, 1, ev(OP_WRITE, 1, 1, None));
        s.handle_at(1_700_000_005_123, 1, ev(OP_WRITE, 1, 1, None));
        let mut buckets: Vec<i64> = s.entries.keys().map(|k| k.0).collect();
        buckets.sort_unstable();
        assert_eq!(buckets, vec![0, 1_700_000_000_000]);
    }

    #[test]
    fn without_a_bucket_length_everything_aggregates_into_one_row() {
        let mut s = TraceState::default();
        s.targets.insert(1);
        s.handle_at(5, 1, ev(0, 1, 0, Some(r"\Device\V\a")));
        s.handle_at(5, 1, ev(OP_WRITE, 1, 1, None));
        s.handle_at(900_000, 1, ev(OP_WRITE, 1, 1, None));
        assert_eq!(s.entries.len(), 1);
        assert!(s.entries.contains_key(&(0, 1, r"\Device\V\a".to_string())));
    }

    #[test]
    fn drain_reports_buckets_and_empties_the_session() {
        let session = FileTraceSession::detached_with_entries(&[
            row(1, r"\Device\V\a", 10_000),
            row(1, r"\Device\V\a", 20_000),
        ]);
        let (mut rows, dropped) = session.drain();
        rows.sort_by_key(|r| r.bucket_start_ms);
        assert_eq!(dropped, 0);
        assert_eq!(rows.iter().map(|r| r.bucket_start_ms).collect::<Vec<_>>(), vec![10_000, 20_000]);
        assert!(session.drain().0.is_empty(), "drained rows are gone");
    }

    // ---- sessions whose ProcessTrace worker has exited ------------------------------------

    #[test]
    fn a_session_whose_worker_exited_is_not_running_but_keeps_its_rows() {
        let session = FileTraceSession::detached_with_entries(&[row(7, r"\Device\V\a", 0)]);
        assert!(session.is_running());
        assert!(session.snapshot().active);
        session.mark_worker_exited(1);
        assert!(!session.is_running());
        assert!(!session.snapshot().active, "a dead trace must not report as active");
        assert_eq!(session.drain().0.len(), 1, "captured rows can still be saved");
    }

    #[test]
    fn recorder_with_a_dead_session_is_inactive_and_start_replaces_it() {
        let me = std::process::id();
        let rec = FileHistoryRecorder::with_session_name(format!("OpenControlFileHistoryTestDead{me}"));
        rec.install_detached_session(&[row(7, r"C:\dead\old.txt", 0)]);
        assert!(rec.is_active());
        rec.simulate_worker_exit();
        assert!(!rec.is_active());
        assert!(
            rec.drain().is_some_and(|(rows, _)| rows.len() == 1),
            "rows of a dead session are still drainable"
        );

        rec.install_detached_session(&[row(7, r"C:\dead\old.txt", 0)]);
        rec.simulate_worker_exit();
        let started = rec.start(&[]); // not elevated: NeedsElevation; elevated: a fresh live session
        match started {
            Err(FileTraceError::NeedsElevation) => assert!(rec.drain().is_none(), "dead session was dropped"),
            Ok(()) => {
                assert!(rec.is_active());
                let (rows, _) = rec.drain().unwrap();
                assert!(rows.iter().all(|r| r.path != r"C:\dead\old.txt"), "fresh session, not the dead one");
                rec.stop();
            }
            other => panic!("unexpected start result: {other:?}"),
        }
    }

    #[test]
    fn manager_reports_a_dead_trace_as_stopped() {
        let m = FileTraceManager::new();
        m.install_detached_session(&[row(7, r"\Device\V\a", 0)]);
        assert!(m.is_active());
        assert!(m.snapshot().active);
        m.simulate_worker_exit();
        assert!(!m.is_active());
        assert!(!m.snapshot().active);
        if !is_process_elevated() {
            // Starting again discards the dead session instead of retargeting it.
            let snap = m.start(&[std::process::id()]);
            assert!(snap.requires_elevation && !snap.active);
            assert!(snap.entries.is_empty());
        }
        let _ = m.stop();
    }

    // ---- consumer thread cannot be spawned (needs a real ETW session, so elevated only) ----

    #[test]
    fn spawn_failure_is_an_error_and_leaves_no_session_behind() {
        if !is_process_elevated() {
            eprintln!("skipped: needs an elevated shell");
            return;
        }
        let name = format!("OpenControlFileTraceTestSpawn{}", std::process::id());
        let result = FileTraceSession::start_with_spawner(&name, TraceState::default(), |_job| {
            Err(std::io::Error::other("cannot create thread"))
        });
        assert!(
            matches!(result, Err(FileTraceError::Win32(code)) if code == ERROR_NOT_ENOUGH_MEMORY.0),
            "got {:?}",
            result.as_ref().err()
        );
        // The half-started ETW session must have been stopped again.
        let query = std::process::Command::new("logman")
            .args(["query", &name, "-ets"])
            .output()
            .expect("logman runs");
        assert!(!query.status.success(), "session {name} should not exist after a failed start");
    }
}
