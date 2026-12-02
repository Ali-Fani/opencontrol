use std::path::Path;
use std::process::Command;

use opencontrol_common::{ControlActionResult, CpuPriority};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS,
    IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess, PROCESS_CREATION_FLAGS,
    PROCESS_SET_INFORMATION, PROCESS_TERMINATE, REALTIME_PRIORITY_CLASS, SetPriorityClass,
    TerminateProcess,
};

fn is_protected_pid(pid: u32) -> bool {
    pid <= 4 || pid == std::process::id()
}

/// Terminate one or more running processes by PID, protecting critical OS PIDs and self.
pub fn kill_pids(pids: &[u32]) -> ControlActionResult {
    let mut killed = Vec::new();
    let mut errors = Vec::new();

    for &pid in pids {
        if is_protected_pid(pid) {
            errors.push(format!("PID {pid} is protected"));
            continue;
        }
        unsafe {
            match OpenProcess(PROCESS_TERMINATE, false, pid) {
                Ok(handle) => {
                    let ok = TerminateProcess(handle, 1).is_ok();
                    let _ = CloseHandle(handle);
                    if ok {
                        killed.push(pid);
                    } else {
                        errors.push(format!("TerminateProcess failed for PID {pid}"));
                    }
                }
                Err(e) => errors.push(format!("OpenProcess failed for PID {pid}: {e}")),
            }
        }
    }

    let ok = !killed.is_empty() || pids.is_empty();
    let message = if !killed.is_empty() {
        format!("Terminated {} process(es)", killed.len())
    } else if !errors.is_empty() {
        errors.join("; ")
    } else {
        "No matching running processes".to_string()
    };

    ControlActionResult {
        ok,
        message,
        affected_pids: killed,
        elevation_required: false,
    }
}

pub fn priority_class_flag(priority: CpuPriority) -> PROCESS_CREATION_FLAGS {
    match priority {
        CpuPriority::Idle => IDLE_PRIORITY_CLASS,
        CpuPriority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        CpuPriority::Normal => NORMAL_PRIORITY_CLASS,
        CpuPriority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        CpuPriority::High => HIGH_PRIORITY_CLASS,
        CpuPriority::Realtime => REALTIME_PRIORITY_CLASS,
    }
}

/// Apply Windows CPU priority class to one or more running processes.
pub fn set_pids_priority(pids: &[u32], priority: CpuPriority) -> ControlActionResult {
    let mut updated = Vec::new();
    let mut errors = Vec::new();
    let flag = priority_class_flag(priority);

    for &pid in pids {
        if pid <= 4 {
            continue;
        }
        unsafe {
            match OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
                Ok(handle) => {
                    let ok = SetPriorityClass(handle, flag).is_ok();
                    let _ = CloseHandle(handle);
                    if ok {
                        updated.push(pid);
                    } else {
                        errors.push(format!("SetPriorityClass failed for PID {pid}"));
                    }
                }
                Err(e) => errors.push(format!("OpenProcess failed for PID {pid}: {e}")),
            }
        }
    }

    let ok = !updated.is_empty() || pids.is_empty();
    let message = if !updated.is_empty() {
        format!(
            "Set CPU priority to {} on {} process(es)",
            priority.as_str(),
            updated.len()
        )
    } else if !errors.is_empty() {
        errors.join("; ")
    } else {
        format!("Pinned CPU priority to {}", priority.as_str())
    };

    ControlActionResult {
        ok,
        message,
        affected_pids: updated,
        elevation_required: false,
    }
}

/// Block or allow inbound/outbound network access for `exe_path` via Windows Firewall (`netsh`).
pub fn set_network_block(exe_path: &str, blocked: bool) -> ControlActionResult {
    let exe_name = Path::new(exe_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("app");
    let rule_out = format!("OpenControl Block Out: {exe_name}");
    let rule_in = format!("OpenControl Block In: {exe_name}");

    let commands: Vec<Vec<String>> = if blocked {
        vec![
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "delete".into(),
                "rule".into(),
                format!("name={rule_out}"),
            ],
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "delete".into(),
                "rule".into(),
                format!("name={rule_in}"),
            ],
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "add".into(),
                "rule".into(),
                format!("name={rule_out}"),
                "dir=out".into(),
                "action=block".into(),
                format!("program={exe_path}"),
                "enable=yes".into(),
            ],
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "add".into(),
                "rule".into(),
                format!("name={rule_in}"),
                "dir=in".into(),
                "action=block".into(),
                format!("program={exe_path}"),
                "enable=yes".into(),
            ],
        ]
    } else {
        vec![
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "delete".into(),
                "rule".into(),
                format!("name={rule_out}"),
            ],
            vec![
                "advfirewall".into(),
                "firewall".into(),
                "delete".into(),
                "rule".into(),
                format!("name={rule_in}"),
            ],
        ]
    };

    for (idx, args) in commands.iter().enumerate() {
        let is_delete_before_add = blocked && idx < 2;
        match Command::new("netsh").args(args).output() {
            Ok(out) => {
                if !out.status.success() && !is_delete_before_add {
                    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
                    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
                    let combined = format!("{stdout} {stderr}").to_lowercase();
                    let needs_admin = combined.contains("elevation")
                        || combined.contains("administrator")
                        || combined.contains("access is denied");
                    return ControlActionResult {
                        ok: false,
                        message: if needs_admin {
                            "Run opencontrol-service as Administrator to enforce Windows Firewall rules".to_string()
                        } else {
                            format!("netsh failed: {}", combined.trim())
                        },
                        affected_pids: Vec::new(),
                        elevation_required: needs_admin,
                    };
                }
            }
            Err(e) => {
                return ControlActionResult {
                    ok: false,
                    message: format!("Failed to invoke netsh: {e}"),
                    affected_pids: Vec::new(),
                    elevation_required: false,
                };
            }
        }
    }

    ControlActionResult {
        ok: true,
        message: if blocked {
            format!("Blocked network access for {exe_name}")
        } else {
            format!("Allowed network access for {exe_name}")
        },
        affected_pids: Vec::new(),
        elevation_required: false,
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Terminate all other running processes matching `exe_name` (case-insensitive),
/// excluding system PIDs (`<= 4`) and the current process.
pub fn terminate_other_instances_of(exe_name: &str) -> ControlActionResult {
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(h) => OwnedHandle(h),
        Err(e) => {
            return ControlActionResult {
                ok: false,
                message: format!("CreateToolhelp32Snapshot failed: {e}"),
                affected_pids: Vec::new(),
                elevation_required: false,
            };
        }
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut target_pids = Vec::new();
    let self_pid = std::process::id();

    if unsafe { Process32FirstW(snapshot.0, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            if pid > 4 && pid != self_pid {
                let nul_pos = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
                if name.eq_ignore_ascii_case(exe_name) {
                    target_pids.push(pid);
                }
            }
            if unsafe { Process32NextW(snapshot.0, &mut entry) }.is_err() {
                break;
            }
        }
    }

    if target_pids.is_empty() {
        return ControlActionResult {
            ok: true,
            message: "No other instances running".to_string(),
            affected_pids: Vec::new(),
            elevation_required: false,
        };
    }

    kill_pids(&target_pids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_pids_protects_self_and_system_pids() {
        let res = kill_pids(&[0, 4, std::process::id()]);
        assert!(!res.ok);
        assert!(res.affected_pids.is_empty());
    }

    #[test]
    fn terminate_other_instances_noop_for_nonexistent_exe() {
        let res = terminate_other_instances_of("nonexistent-opencontrol-test.exe");
        assert!(res.ok);
        assert!(res.affected_pids.is_empty());
    }

    #[test]
    fn priority_class_mapping_is_valid() {
        assert_eq!(priority_class_flag(CpuPriority::Idle), IDLE_PRIORITY_CLASS);
        assert_eq!(
            priority_class_flag(CpuPriority::BelowNormal),
            BELOW_NORMAL_PRIORITY_CLASS
        );
        assert_eq!(
            priority_class_flag(CpuPriority::Normal),
            NORMAL_PRIORITY_CLASS
        );
        assert_eq!(
            priority_class_flag(CpuPriority::AboveNormal),
            ABOVE_NORMAL_PRIORITY_CLASS
        );
        assert_eq!(priority_class_flag(CpuPriority::High), HIGH_PRIORITY_CLASS);
        assert_eq!(
            priority_class_flag(CpuPriority::Realtime),
            REALTIME_PRIORITY_CLASS
        );
    }
}
