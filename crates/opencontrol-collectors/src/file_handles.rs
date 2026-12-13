//! Zero-driver enumeration of the files a process has open.
//!
//! Uses the user-mode `NtQuerySystemInformation(SystemExtendedHandleInformation)` handle table,
//! duplicates each `File` handle into this process and resolves its final path. Only disk files
//! are touched (`GetFileType == FILE_TYPE_DISK`) so named pipes and consoles can never hang us.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use opencontrol_common::{OpenFileEntry, OpenFilesResponse};
use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, GENERIC_READ,
    GENERIC_WRITE, GetLastError, HANDLE, LUID,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    FILE_NAME_NORMALIZED, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK,
    GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandle, GetFileType, GetFinalPathNameByHandleW, OPEN_EXISTING,
    VOLUME_NAME_DOS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_DUP_HANDLE,
};
use windows::core::{PCWSTR, s, w};

const SYSTEM_EXTENDED_HANDLE_INFORMATION: u32 = 64;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;
const DELETE_ACCESS: u32 = 0x0001_0000;
const FILE_READ_DATA: u32 = 0x0001;
const FILE_WRITE_DATA: u32 = 0x0002;
const FILE_APPEND_DATA: u32 = 0x0004;
const MAX_HANDLE_TABLE_BYTES: usize = 512 * 1024 * 1024;
/// Hard cap on how long one snapshot may spend duplicating handles.
const TIME_BUDGET: Duration = Duration::from_secs(8);
pub const DEFAULT_FILE_LIMIT: usize = 5000;

#[repr(C)]
#[derive(Clone, Copy)]
struct HandleEntryEx {
    object: *mut c_void,
    unique_process_id: usize,
    handle_value: usize,
    granted_access: u32,
    creator_back_trace_index: u16,
    object_type_index: u16,
    handle_attributes: u32,
    reserved: u32,
}

#[repr(C)]
struct HandleTableHeader {
    number_of_handles: usize,
    reserved: usize,
}

type NtQuerySystemInformationFn =
    unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;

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

fn nt_query() -> Option<NtQuerySystemInformationFn> {
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let addr = GetProcAddress(ntdll, s!("NtQuerySystemInformation"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            NtQuerySystemInformationFn,
        >(addr))
    }
}

/// Reads the whole system handle table into an 8-byte aligned buffer.
fn read_handle_table() -> Option<(Vec<u64>, usize)> {
    let query = nt_query()?;
    let mut size: usize = 4 * 1024 * 1024;
    loop {
        let mut buf = vec![0u64; size.div_ceil(8)];
        let mut ret: u32 = 0;
        let status = unsafe {
            query(
                SYSTEM_EXTENDED_HANDLE_INFORMATION,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 8) as u32,
                &mut ret,
            )
        };
        if status == 0 {
            let header = unsafe { &*(buf.as_ptr() as *const HandleTableHeader) };
            let count = header.number_of_handles;
            return Some((buf, count));
        }
        if status != STATUS_INFO_LENGTH_MISMATCH {
            return None;
        }
        size = (ret as usize).max(size).saturating_mul(2);
        if size > MAX_HANDLE_TABLE_BYTES {
            return None;
        }
    }
}

fn entries(buf: &[u64], count: usize) -> &[HandleEntryEx] {
    let base = unsafe { (buf.as_ptr() as *const u8).add(std::mem::size_of::<HandleTableHeader>()) };
    let max = (buf.len() * 8 - std::mem::size_of::<HandleTableHeader>())
        / std::mem::size_of::<HandleEntryEx>();
    unsafe { std::slice::from_raw_parts(base as *const HandleEntryEx, count.min(max)) }
}

/// The `ObjectTypeIndex` used for `File` objects differs between Windows builds, so discover it
/// by opening `NUL` ourselves and finding that handle in the system table.
fn file_type_index(buf: &[u64], count: usize, nul_handle: usize) -> Option<u16> {
    let me = unsafe { GetCurrentProcessId() } as usize;
    entries(buf, count)
        .iter()
        .find(|e| e.unique_process_id == me && e.handle_value == nul_handle)
        .map(|e| e.object_type_index)
}

static FILE_TYPE_INDEX: OnceLock<u16> = OnceLock::new();

fn enable_debug_privilege() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return;
        }
        let _guard = HandleGuard(token);
        let mut luid = LUID::default();
        if LookupPrivilegeValueW(PCWSTR::null(), w!("SeDebugPrivilege"), &mut luid).is_err() {
            return;
        }
        let privileges = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let _ = AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None);
    });
}

pub fn decode_access(granted: u32) -> (bool, bool, bool) {
    let can_read = granted & (FILE_READ_DATA | GENERIC_READ.0) != 0;
    let can_write = granted & (FILE_WRITE_DATA | FILE_APPEND_DATA | GENERIC_WRITE.0) != 0;
    let can_delete = granted & DELETE_ACCESS != 0;
    (can_read, can_write, can_delete)
}

pub fn strip_nt_prefix(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

/// Merges duplicate `(pid, path)` handles, OR-ing access flags and counting handles.
pub fn merge_entry(map: &mut HashMap<(u32, String), OpenFileEntry>, entry: OpenFileEntry) {
    match map.get_mut(&(entry.pid, entry.path.clone())) {
        Some(existing) => {
            existing.handle_count += 1;
            existing.can_read |= entry.can_read;
            existing.can_write |= entry.can_write;
            existing.can_delete |= entry.can_delete;
        }
        None => {
            map.insert((entry.pid, entry.path.clone()), entry);
        }
    }
}

fn resolve_path(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    loop {
        let n = unsafe {
            GetFinalPathNameByHandleW(
                handle,
                &mut buf,
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            )
        } as usize;
        if n == 0 {
            return None;
        }
        if n < buf.len() {
            return Some(strip_nt_prefix(&String::from_utf16_lossy(&buf[..n])));
        }
        if n > 32_768 {
            return None;
        }
        buf.resize(n + 1, 0);
    }
}

/// Snapshots open disk-file handles for `pids`. Never panics; unreadable PIDs are reported in
/// `access_denied_pids`.
pub fn snapshot_open_files(pids: &[u32], limit: usize) -> OpenFilesResponse {
    let is_elevated = crate::etw::is_process_elevated();
    let mut resp = OpenFilesResponse {
        is_elevated,
        ..Default::default()
    };
    if is_elevated {
        enable_debug_privilege();
    }

    let targets: Vec<u32> = {
        let mut t: Vec<u32> = pids.iter().copied().filter(|p| *p > 4).collect();
        t.sort_unstable();
        t.dedup();
        t
    };
    if targets.is_empty() {
        return resp;
    }

    // Keep a NUL handle open while the table is read so we can find the File type index.
    let nul = unsafe {
        CreateFileW(
            w!("NUL"),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    let nul_guard = nul.ok().map(HandleGuard);
    let Some((buf, count)) = read_handle_table() else {
        return resp;
    };
    let type_index = match FILE_TYPE_INDEX.get() {
        Some(i) => *i,
        None => {
            let Some(guard) = nul_guard.as_ref() else {
                return resp;
            };
            let Some(i) = file_type_index(&buf, count, guard.0.0 as usize) else {
                return resp;
            };
            *FILE_TYPE_INDEX.get_or_init(|| i)
        }
    };
    drop(nul_guard);

    let table = entries(&buf, count);
    let started = Instant::now();
    let me = unsafe { GetCurrentProcess() };
    let mut merged: HashMap<(u32, String), OpenFileEntry> = HashMap::new();

    'pids: for pid in targets {
        let proc = match unsafe { OpenProcess(PROCESS_DUP_HANDLE, false, pid) } {
            Ok(h) => HandleGuard(h),
            Err(e) => {
                if e.code() == ERROR_ACCESS_DENIED.to_hresult() || unsafe { GetLastError() } == ERROR_ACCESS_DENIED {
                    resp.access_denied_pids.push(pid);
                }
                continue;
            }
        };
        resp.pids_inspected += 1;

        for e in table
            .iter()
            .filter(|e| e.unique_process_id == pid as usize && e.object_type_index == type_index)
        {
            if started.elapsed() > TIME_BUDGET || merged.len() >= limit {
                resp.truncated = true;
                break 'pids;
            }
            let mut dup = HANDLE::default();
            let ok = unsafe {
                DuplicateHandle(
                    proc.0,
                    HANDLE(e.handle_value as *mut c_void),
                    me,
                    &mut dup,
                    0,
                    false,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok.is_err() {
                continue;
            }
            let dup = HandleGuard(dup);
            if unsafe { GetFileType(dup.0) } != FILE_TYPE_DISK {
                continue;
            }
            let Some(path) = resolve_path(dup.0) else {
                continue;
            };
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            let have_info = unsafe { GetFileInformationByHandle(dup.0, &mut info) }.is_ok();
            let is_directory = have_info && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
            let file_size = (have_info && !is_directory)
                .then(|| ((info.nFileSizeHigh as u64) << 32) | info.nFileSizeLow as u64);
            let (can_read, can_write, can_delete) = decode_access(e.granted_access);
            merge_entry(
                &mut merged,
                OpenFileEntry {
                    pid,
                    path,
                    is_directory,
                    can_read,
                    can_write,
                    can_delete,
                    handle_count: 1,
                    file_size,
                },
            );
        }
    }

    let mut files: Vec<OpenFileEntry> = merged.into_values().collect();
    files.sort_by(|a, b| a.pid.cmp(&b.pid).then_with(|| a.path.to_lowercase().cmp(&b.path.to_lowercase())));
    resp.files = files;
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn strips_nt_prefixes() {
        assert_eq!(strip_nt_prefix(r"\\?\C:\a\b.txt"), r"C:\a\b.txt");
        assert_eq!(strip_nt_prefix(r"\\?\UNC\srv\share\f"), r"\\srv\share\f");
        assert_eq!(strip_nt_prefix(r"C:\plain"), r"C:\plain");
    }

    #[test]
    fn decodes_granted_access() {
        assert_eq!(decode_access(FILE_READ_DATA), (true, false, false));
        assert_eq!(decode_access(FILE_WRITE_DATA | DELETE_ACCESS), (false, true, true));
        assert_eq!(decode_access(FILE_APPEND_DATA), (false, true, false));
        assert_eq!(decode_access(0), (false, false, false));
    }

    #[test]
    fn merge_dedupes_by_pid_and_path() {
        let mk = |w: bool| OpenFileEntry {
            pid: 7,
            path: "C:\\x".into(),
            is_directory: false,
            can_read: true,
            can_write: w,
            can_delete: false,
            handle_count: 1,
            file_size: None,
        };
        let mut m = HashMap::new();
        merge_entry(&mut m, mk(false));
        merge_entry(&mut m, mk(true));
        assert_eq!(m.len(), 1);
        let e = m.values().next().unwrap();
        assert_eq!(e.handle_count, 2);
        assert!(e.can_write && e.can_read);
    }

    #[test]
    fn snapshot_sees_own_open_file() {
        let path = std::env::temp_dir().join(format!("oc_open_files_{}.tmp", std::process::id()));
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(b"hello").unwrap();
        let resp = snapshot_open_files(&[std::process::id()], DEFAULT_FILE_LIMIT);
        // CI runners hand out an 8.3 short temp path (`RUNNER~1`) while the handle table reports
        // the long form, so compare canonical (long, `\\?\`-stripped) paths.
        let canon = std::fs::canonicalize(&path).unwrap();
        let want = canon.to_string_lossy().trim_start_matches(r"\\?\").to_lowercase();
        let hit = resp
            .files
            .iter()
            .find(|e| e.path.to_lowercase() == want)
            .expect("own temp file must be listed");
        assert!(hit.can_write);
        assert_eq!(hit.file_size, Some(5));
        drop(f);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn protected_pids_are_skipped_not_panicking() {
        let resp = snapshot_open_files(&[0, 4], DEFAULT_FILE_LIMIT);
        assert_eq!(resp.pids_inspected, 0);
    }
}
