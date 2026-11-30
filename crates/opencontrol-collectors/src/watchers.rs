use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use opencontrol_common::{EventType, SecurityEvent, Severity};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, REG_QWORD, REG_VALUE_TYPE, RegCloseKey,
    RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::signature::compute_sha256;

const CAPABILITY_WEBCAM: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam";
const CAPABILITY_MIC: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
const CAPABILITY_LOC: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location";
const RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
const HOSTS_PATH: &str = r"C:\Windows\System32\drivers\etc\hosts";

/// Zero-driver User-Mode privacy & system integrity watcher:
/// - Camera, Microphone, and Location access (`CapabilityAccessManager\ConsentStore`)
/// - Hosts file modifications
/// - New Windows Startup (`Run`) entries
/// - New Browser Extensions (Chrome / Edge / Brave)
pub struct PrivacyWatcher {
    cap_starts: HashMap<(String, String), u64>,
    hosts_sha256: Option<String>,
    startup_entries: HashSet<(String, String)>,
    browser_extensions: HashSet<String>,
}

impl PrivacyWatcher {
    pub fn new() -> Self {
        let mut cap_starts = HashMap::new();
        for (cap_name, subkey) in [
            ("webcam", CAPABILITY_WEBCAM),
            ("microphone", CAPABILITY_MIC),
            ("location", CAPABILITY_LOC),
        ] {
            for (app_key, start, _) in read_capability_entries(subkey) {
                cap_starts.insert((cap_name.to_string(), app_key), start);
            }
        }

        let hosts_sha256 = compute_sha256(Path::new(HOSTS_PATH));

        let mut startup_entries = HashSet::new();
        for (hive_name, hive) in [("HKCU", HKEY_CURRENT_USER), ("HKLM", HKEY_LOCAL_MACHINE)] {
            for name in read_reg_value_names(hive, RUN_KEY) {
                startup_entries.insert((hive_name.to_string(), name));
            }
        }

        let browser_extensions = scan_browser_extensions();

        Self {
            cap_starts,
            hosts_sha256,
            startup_entries,
            browser_extensions,
        }
    }

    pub fn poll(&mut self, ts_ms: i64) -> Vec<SecurityEvent> {
        let mut events = Vec::new();

        // 1. Camera / Mic / Location access
        for (cap_name, subkey, ev_type, label) in [
            ("webcam", CAPABILITY_WEBCAM, EventType::CameraAccess, "webcam"),
            ("microphone", CAPABILITY_MIC, EventType::MicAccess, "microphone"),
            ("location", CAPABILITY_LOC, EventType::LocationAccess, "location"),
        ] {
            for (app_key, start, stop) in read_capability_entries(subkey) {
                let key = (cap_name.to_string(), app_key.clone());
                let prev_start = self.cap_starts.get(&key).copied().unwrap_or(0);
                if start > prev_start || (start > 0 && stop == 0 && !self.cap_starts.contains_key(&key)) {
                    let friendly = friendly_cap_name(&app_key);
                    events.push(SecurityEvent {
                        id: 0,
                        ts_ms,
                        event_type: ev_type,
                        binary_id: None,
                        pid: None,
                        parent_pid: None,
                        severity: Severity::Notice,
                        summary: format!("{friendly} began accessing your {label}"),
                        details_json: serde_json::json!({
                            "capability": cap_name,
                            "app": app_key,
                            "path": app_key.replace('#', "\\"),
                        })
                        .to_string(),
                    });
                }
                self.cap_starts.insert(key, start);
            }
        }

        // 2. Hosts file changes
        let new_hosts_hash = compute_sha256(Path::new(HOSTS_PATH));
        if new_hosts_hash.is_some() && new_hosts_hash != self.hosts_sha256 {
            self.hosts_sha256 = new_hosts_hash.clone();
            events.push(SecurityEvent {
                id: 0,
                ts_ms,
                event_type: EventType::HostsFileChanged,
                binary_id: None,
                pid: None,
                parent_pid: None,
                severity: Severity::Warning,
                summary: "Windows hosts file modification detected".to_string(),
                details_json: serde_json::json!({
                    "path": HOSTS_PATH,
                    "sha256": new_hosts_hash,
                })
                .to_string(),
            });
        }

        // 3. Startup apps
        for (hive_name, hive) in [("HKCU", HKEY_CURRENT_USER), ("HKLM", HKEY_LOCAL_MACHINE)] {
            for name in read_reg_value_names(hive, RUN_KEY) {
                let key = (hive_name.to_string(), name.clone());
                if self.startup_entries.insert(key) {
                    events.push(SecurityEvent {
                        id: 0,
                        ts_ms,
                        event_type: EventType::NewStartupApp,
                        binary_id: None,
                        pid: None,
                        parent_pid: None,
                        severity: Severity::Notice,
                        summary: format!("New Windows startup app added: {name}"),
                        details_json: serde_json::json!({
                            "hive": hive_name,
                            "name": name,
                        })
                        .to_string(),
                    });
                }
            }
        }

        // 4. Browser extensions
        let current_exts = scan_browser_extensions();
        for ext in current_exts {
            if self.browser_extensions.insert(ext.clone()) {
                events.push(SecurityEvent {
                    id: 0,
                    ts_ms,
                    event_type: EventType::NewBrowserExtension,
                    binary_id: None,
                    pid: None,
                    parent_pid: None,
                    severity: Severity::Notice,
                    summary: format!("New browser extension detected: {ext}"),
                    details_json: serde_json::json!({ "extension": ext }).to_string(),
                });
            }
        }

        events
    }
}

impl Default for PrivacyWatcher {
    fn default() -> Self {
        Self::new()
    }
}

fn friendly_cap_name(raw: &str) -> String {
    let normalized = raw.replace('#', "\\");
    Path::new(&normalized)
        .file_name()
        .and_then(|n| n.to_str())
        .map(ToString::to_string)
        .unwrap_or_else(|| raw.to_string())
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_capability_entries(base_subkey: &str) -> Vec<(String, u64, u64)> {
    let mut results = Vec::new();
    for suffix in ["", "\\NonPackaged"] {
        let full = format!("{base_subkey}{suffix}");
        for sub in enum_reg_subkeys(HKEY_CURRENT_USER, &full) {
            if sub.eq_ignore_ascii_case("NonPackaged") {
                continue;
            }
            let item_key = format!("{full}\\{sub}");
            let start = read_reg_qword(HKEY_CURRENT_USER, &item_key, "LastUsedTimeStart").unwrap_or(0);
            let stop = read_reg_qword(HKEY_CURRENT_USER, &item_key, "LastUsedTimeStop").unwrap_or(0);
            if start > 0 {
                results.push((sub, start, stop));
            }
        }
    }
    results
}

fn enum_reg_subkeys(hive: HKEY, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    let wide = to_wide(subkey);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(hive, PCWSTR(wide.as_ptr()), Some(0), KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return out;
    }

    let mut index: u32 = 0;
    let mut buf = [0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        index += 1;
    }

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn read_reg_qword(hive: HKEY, subkey: &str, value_name: &str) -> Option<u64> {
    let wide_sub = to_wide(subkey);
    let wide_val = to_wide(value_name);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(hive, PCWSTR(wide_sub.as_ptr()), Some(0), KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return None;
    }

    let mut data: u64 = 0;
    let mut size: u32 = std::mem::size_of::<u64>() as u32;
    let mut kind = REG_VALUE_TYPE::default();
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(wide_val.as_ptr()),
            None,
            Some(&mut kind),
            Some(&mut data as *mut u64 as *mut u8),
            Some(&mut size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if status == ERROR_SUCCESS && kind == REG_QWORD {
        Some(data)
    } else {
        None
    }
}

fn read_reg_value_names(hive: HKEY, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    let wide = to_wide(subkey);
    let mut hkey = HKEY::default();
    if unsafe { RegOpenKeyExW(hive, PCWSTR(wide.as_ptr()), Some(0), KEY_READ, &mut hkey) }
        != ERROR_SUCCESS
    {
        return out;
    }

    let mut index: u32 = 0;
    let mut buf = [0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumValueW(
                hkey,
                index,
                Some(PWSTR(buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
        index += 1;
    }

    unsafe {
        let _ = RegCloseKey(hkey);
    }
    out
}

fn scan_browser_extensions() -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return out;
    };
    for (browser, rel) in [
        ("Chrome", r"Google\Chrome\User Data\Default\Extensions"),
        ("Edge", r"Microsoft\Edge\User Data\Default\Extensions"),
        ("Brave", r"BraveSoftware\Brave-Browser\User Data\Default\Extensions"),
    ] {
        let dir = local_app_data.join(rel);
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir()
                    && let Some(name) = entry.file_name().to_str()
                {
                    out.insert(format!("{browser}: {name}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_watcher_polls_without_panic() {
        let mut watcher = PrivacyWatcher::new();
        let events = watcher.poll(1_700_000_000_000);
        assert!(events.is_empty());
    }
}
