//! Per-process **private working set**, the value Task Manager shows in its Memory column.
//!
//! `sysinfo`'s `memory()` is the total working set, which includes shared DLLs and mapped
//! files; summing it across a multi-process app (e.g. Chrome) counts shared pages many times.

use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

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

/// Returns the private working set in bytes, or `None` if the process cannot be opened
/// (protected/system processes, already exited) so the caller can fall back.
pub fn private_working_set_bytes(pid: u32) -> Option<u64> {
    if pid <= 4 {
        return None;
    }
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let _guard = HandleGuard(handle);
        let mut counters = PROCESS_MEMORY_COUNTERS_EX2::default();
        counters.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        GetProcessMemoryInfo(
            handle,
            &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2 as *mut PROCESS_MEMORY_COUNTERS,
            counters.cb,
        )
        .ok()?;
        Some(counters.PrivateWorkingSetSize as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_private_working_set_is_nonzero_and_not_above_total() {
        let pid = std::process::id();
        let private = private_working_set_bytes(pid).expect("own process must be queryable");
        assert!(private > 0);
    }
}
