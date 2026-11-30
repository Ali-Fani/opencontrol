use std::collections::{BTreeMap, HashMap};

use opencontrol_common::DiskSample;
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, GetLastError, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetLogicalDrives,
    OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{DISK_EXTENT, VOLUME_DISK_EXTENTS};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
    RegQueryValueExW,
};
use windows::core::PCWSTR;

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_CSTATUS_VALID_DATA: u32 = 0x0000_0000;
const PDH_CSTATUS_NEW_DATA: u32 = 0x0000_0001;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaidGroup {
    pub id: String,
    pub label: String,
    pub member_indices: Vec<u32>,
}

/// Builds a `RaidGroup` from disk indices if there are at least 2 unique disks.
pub fn build_raid_group(member_indices: &[u32]) -> Option<RaidGroup> {
    let mut indices = member_indices.to_vec();
    indices.sort_unstable();
    indices.dedup();
    if indices.len() < 2 {
        return None;
    }
    let id_parts: Vec<String> = indices.iter().map(|i| i.to_string()).collect();
    let label_parts: Vec<String> = indices.iter().map(|i| format!("Disk {i}")).collect();
    Some(RaidGroup {
        id: format!("raid:{}", id_parts.join("+")),
        label: format!("RAID ({})", label_parts.join(" + ")),
        member_indices: indices,
    })
}

/// Queries mounted volumes via `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS` (user-mode, no admin)
/// to detect volumes spanning 2+ physical disks (Windows Software RAID / Dynamic Disks / Storage Spaces).
pub fn detect_raid_groups() -> Vec<RaidGroup> {
    let mask = unsafe { GetLogicalDrives() };
    let mut groups: Vec<RaidGroup> = Vec::new();

    for bit in 0u32..26 {
        if (mask & (1 << bit)) == 0 {
            continue;
        }
        let letter = (b'A' + bit as u8) as char;
        let path_w: Vec<u16> = format!("\\\\.\\{letter}:\0").encode_utf16().collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path_w.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        let Ok(handle) = handle else {
            continue;
        };
        let _guard = HandleGuard(handle);

        let mut buf = vec![0u8; 4096];
        let mut bytes_returned: u32 = 0;
        let mut ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                None,
                0,
                Some(buf.as_mut_ptr() as *mut _),
                buf.len() as u32,
                Some(&mut bytes_returned),
                None,
            )
        };
        if ok.is_err() && unsafe { GetLastError() } == ERROR_MORE_DATA {
            buf.resize(16384, 0);
            ok = unsafe {
                DeviceIoControl(
                    handle,
                    IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                    None,
                    0,
                    Some(buf.as_mut_ptr() as *mut _),
                    buf.len() as u32,
                    Some(&mut bytes_returned),
                    None,
                )
            };
        }
        if ok.is_err() || (bytes_returned as usize) < std::mem::size_of::<VOLUME_DISK_EXTENTS>() {
            continue;
        }

        let header = unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const VOLUME_DISK_EXTENTS) };
        let count = header.NumberOfDiskExtents as usize;
        if count < 2 {
            continue;
        }
        let extents_offset = std::mem::offset_of!(VOLUME_DISK_EXTENTS, Extents);
        let needed = extents_offset + count * std::mem::size_of::<DISK_EXTENT>();
        if (bytes_returned as usize) < needed {
            continue;
        }

        let mut disk_nums = Vec::with_capacity(count);
        for i in 0..count {
            let ptr = unsafe {
                buf.as_ptr()
                    .add(extents_offset + i * std::mem::size_of::<DISK_EXTENT>())
                    as *const DISK_EXTENT
            };
            let extent = unsafe { std::ptr::read_unaligned(ptr) };
            disk_nums.push(extent.DiskNumber);
        }

        if let Some(group) = build_raid_group(&disk_nums)
            && !groups.iter().any(|g| g.member_indices == group.member_indices)
        {
            groups.push(group);
        }
    }

    groups.sort_by(|a, b| a.member_indices.cmp(&b.member_indices));
    groups
}

fn read_reg_sz(hkey: HKEY, value_name: &str) -> Option<String> {
    let name_w: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut reg_type = REG_VALUE_TYPE::default();
    let mut size: u32 = 0;

    let first = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
    };
    if first != ERROR_SUCCESS || reg_type != REG_SZ || size < 2 {
        return None;
    }

    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let mut actual_size = (buf.len() * 2) as u32;
    let second = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut actual_size),
        )
    };
    if second != ERROR_SUCCESS {
        return None;
    }

    let u16_len = (actual_size as usize / 2).min(buf.len());
    let end = buf[..u16_len]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(u16_len);
    let text = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

/// Reads physical disk `FriendlyName` values from Windows' user-mode registry
/// (`HKLM\SYSTEM\CurrentControlSet\Services\disk\Enum` -> `Enum\<pnp>\FriendlyName`).
pub fn load_physical_disk_friendly_names() -> HashMap<u32, String> {
    let mut out = HashMap::new();
    let enum_subkey: Vec<u16> = "SYSTEM\\CurrentControlSet\\Services\\disk\\Enum\0"
        .encode_utf16()
        .collect();
    let mut enum_key = HKEY::default();
    let open_enum = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(enum_subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut enum_key,
        )
    };
    if open_enum != ERROR_SUCCESS || enum_key.is_invalid() {
        return out;
    }
    let _enum_guard = RegKeyGuard(enum_key);

    for idx in 0u32..64 {
        let Some(pnp_path) = read_reg_sz(enum_key, &idx.to_string()) else {
            break;
        };
        let dev_subkey: Vec<u16> = format!("SYSTEM\\CurrentControlSet\\Enum\\{pnp_path}\0")
            .encode_utf16()
            .collect();
        let mut dev_key = HKEY::default();
        let open_dev = unsafe {
            RegOpenKeyExW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(dev_subkey.as_ptr()),
                Some(0),
                KEY_READ,
                &mut dev_key,
            )
        };
        if open_dev != ERROR_SUCCESS || dev_key.is_invalid() {
            continue;
        }
        let _dev_guard = RegKeyGuard(dev_key);
        if let Some(friendly) = read_reg_sz(dev_key, "FriendlyName") {
            out.insert(idx, friendly);
        }
    }

    out
}

/// Samples per-physical-disk read/write bytes/sec via Windows PDH (`\PhysicalDisk(*)`).
pub struct DiskCollector {
    query: PDH_HQUERY,
    read_counter: PDH_HCOUNTER,
    write_counter: PDH_HCOUNTER,
    primed: bool,
    friendly_names: HashMap<u32, String>,
    raid_groups: Vec<RaidGroup>,
}

unsafe impl Send for DiskCollector {}

impl DiskCollector {
    pub fn new() -> Self {
        let friendly_names = load_physical_disk_friendly_names();
        let raid_groups = detect_raid_groups();
        let mut query = PDH_HQUERY::default();
        let mut read_counter = PDH_HCOUNTER::default();
        let mut write_counter = PDH_HCOUNTER::default();

        let open_status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if open_status != 0 {
            return Self::invalid(friendly_names, raid_groups);
        }

        let read_path: Vec<u16> = "\\PhysicalDisk(*)\\Disk Read Bytes/sec\0"
            .encode_utf16()
            .collect();
        let read_status = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR(read_path.as_ptr()), 0, &mut read_counter)
        };
        if read_status != 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return Self::invalid(friendly_names, raid_groups);
        }

        let write_path: Vec<u16> = "\\PhysicalDisk(*)\\Disk Write Bytes/sec\0"
            .encode_utf16()
            .collect();
        let write_status = unsafe {
            PdhAddEnglishCounterW(query, PCWSTR(write_path.as_ptr()), 0, &mut write_counter)
        };
        if write_status != 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return Self::invalid(friendly_names, raid_groups);
        }

        // Prime the PDH rate counters once; the next sample >= ~100ms later yields deltas.
        let prime_status = unsafe { PdhCollectQueryData(query) };
        Self {
            query,
            read_counter,
            write_counter,
            primed: prime_status == 0,
            friendly_names,
            raid_groups,
        }
    }

    fn invalid(friendly_names: HashMap<u32, String>, raid_groups: Vec<RaidGroup>) -> Self {
        Self {
            query: PDH_HQUERY::default(),
            read_counter: PDH_HCOUNTER::default(),
            write_counter: PDH_HCOUNTER::default(),
            primed: false,
            friendly_names,
            raid_groups,
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.query.is_invalid()
            && !self.read_counter.is_invalid()
            && !self.write_counter.is_invalid()
    }

    pub fn sample(&mut self, ts_ms: i64) -> Vec<DiskSample> {
        if !self.is_valid() {
            return Vec::new();
        }

        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != 0 {
            return Vec::new();
        }
        if !self.primed {
            self.primed = true;
            return Vec::new();
        }

        let mut disks: BTreeMap<(u32, String), (String, u64, u64)> = BTreeMap::new();
        let friendly_names = &self.friendly_names;
        read_counter_array(self.read_counter, |idx, disk_id, mounts, val| {
            let label = format_physical_disk_label(
                idx,
                &mounts,
                friendly_names.get(&idx).map(String::as_str),
            );
            let entry = disks.entry((idx, disk_id)).or_insert((label, 0, 0));
            entry.1 = val;
        });
        read_counter_array(self.write_counter, |idx, disk_id, mounts, val| {
            let label = format_physical_disk_label(
                idx,
                &mounts,
                friendly_names.get(&idx).map(String::as_str),
            );
            let entry = disks.entry((idx, disk_id)).or_insert((label, 0, 0));
            entry.2 = val;
        });

        let mut by_idx: HashMap<u32, (u64, u64)> = HashMap::new();
        let mut out: Vec<DiskSample> = disks
            .into_iter()
            .map(|((idx, disk_id), (label, read_bps, write_bps))| {
                if idx != u32::MAX {
                    by_idx.insert(idx, (read_bps, write_bps));
                }
                let raid_group = self
                    .raid_groups
                    .iter()
                    .find(|g| g.member_indices.contains(&idx))
                    .map(|g| g.label.clone());
                DiskSample {
                    ts_ms,
                    disk_id,
                    label,
                    read_bps,
                    write_bps,
                    raid_group,
                    is_raid_virtual: false,
                }
            })
            .collect();

        for group in &self.raid_groups {
            let mut present_members = 0usize;
            let mut sum_read = 0u64;
            let mut sum_write = 0u64;
            for &idx in &group.member_indices {
                if let Some(&(r, w)) = by_idx.get(&idx) {
                    present_members += 1;
                    sum_read = sum_read.saturating_add(r);
                    sum_write = sum_write.saturating_add(w);
                }
            }
            if present_members >= 2 {
                out.push(DiskSample {
                    ts_ms,
                    disk_id: group.id.clone(),
                    label: group.label.clone(),
                    read_bps: sum_read,
                    write_bps: sum_write,
                    raid_group: Some(group.label.clone()),
                    is_raid_virtual: true,
                });
            }
        }

        out
    }
}

impl Default for DiskCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DiskCollector {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
            self.query = PDH_HQUERY::default();
            self.read_counter = PDH_HCOUNTER::default();
            self.write_counter = PDH_HCOUNTER::default();
        }
    }
}

fn read_counter_array<F>(counter: PDH_HCOUNTER, mut on_item: F)
where
    F: FnMut(u32, String, String, u64),
{
    let mut buf_size: u32 = 0;
    let mut item_count: u32 = 0;
    let first = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            None,
        )
    };
    if first != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
        return;
    }

    let mut buf = vec![0u8; buf_size as usize];
    let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let second = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buf_size,
            &mut item_count,
            Some(items_ptr),
        )
    };
    if second != 0 {
        return;
    }

    let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
    for item in items {
        let status = item.FmtValue.CStatus;
        if (status != PDH_CSTATUS_VALID_DATA && status != PDH_CSTATUS_NEW_DATA)
            || item.szName.is_null()
        {
            continue;
        }
        let val = unsafe { item.FmtValue.Anonymous.doubleValue };
        let bps = if val.is_finite() && val > 0.0 {
            val.round() as u64
        } else {
            0
        };
        let name = unsafe { pwstr_to_string(item.szName) };
        if let Some((idx, disk_id, mounts)) = parse_physical_disk_instance(&name) {
            on_item(idx, disk_id, mounts, bps);
        }
    }
}

pub fn format_physical_disk_label(
    idx: u32,
    mounts: &str,
    friendly_name: Option<&str>,
) -> String {
    let base = if idx == u32::MAX {
        mounts.trim().to_string()
    } else {
        format!("Disk {idx}")
    };
    match friendly_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(model) => format!("{base} · {model}"),
        None => base,
    }
}

/// Parses a Windows `\PhysicalDisk(*)` instance name (e.g. `"0"`, `"3 C:"`, `"1 C: D:"`)
/// into `(sort_index, disk_id, mounts)`, excluding `_Total` and empty names.
pub fn parse_physical_disk_instance(name: &str) -> Option<(u32, String, String)> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("_Total") {
        return None;
    }

    let (first, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((f, r)) => (f, r.trim()),
        None => (trimmed, ""),
    };

    if let Ok(idx) = first.parse::<u32>() {
        Some((idx, format!("Disk {idx}"), rest.to_string()))
    } else {
        Some((u32::MAX, trimmed.to_string(), trimmed.to_string()))
    }
}

unsafe fn pwstr_to_string(pw: windows::core::PWSTR) -> String {
    if pw.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *pw.0.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(pw.0, len))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_disk_parser_and_label_formatter() {
        assert_eq!(parse_physical_disk_instance("_Total"), None);
        assert_eq!(parse_physical_disk_instance("_total"), None);
        assert_eq!(parse_physical_disk_instance(""), None);
        assert_eq!(parse_physical_disk_instance("   "), None);

        let (idx0, id0, m0) = parse_physical_disk_instance("0").unwrap();
        assert_eq!((idx0, id0.as_str(), m0.as_str()), (0, "Disk 0", ""));
        assert_eq!(
            format_physical_disk_label(idx0, &m0, Some("WDC WD10EZEX")),
            "Disk 0 · WDC WD10EZEX"
        );

        let (idx3, id3, m3) = parse_physical_disk_instance("3 C:").unwrap();
        assert_eq!((idx3, id3.as_str(), m3.as_str()), (3, "Disk 3", "C:"));
        assert_eq!(
            format_physical_disk_label(idx3, &m3, Some("Lexar SSD NM620 1TB")),
            "Disk 3 · Lexar SSD NM620 1TB"
        );
        assert_eq!(format_physical_disk_label(idx3, &m3, None), "Disk 3");
    }

    #[test]
    fn build_raid_group_requires_multiple_unique_disks() {
        assert_eq!(build_raid_group(&[]), None);
        assert_eq!(build_raid_group(&[0]), None);
        assert_eq!(build_raid_group(&[2, 2]), None);

        let group = build_raid_group(&[2, 0, 2]).expect("should build RAID group");
        assert_eq!(group.id, "raid:0+2");
        assert_eq!(group.label, "RAID (Disk 0 + Disk 2)");
        assert_eq!(group.member_indices, vec![0, 2]);
    }

    #[test]
    fn detect_raid_groups_runs_without_panic() {
        let _groups = detect_raid_groups();
    }

    #[test]
    fn load_physical_disk_friendly_names_runs_without_panic() {
        let _names = load_physical_disk_friendly_names();
    }

    #[test]
    fn disk_collector_samples_without_panic() {
        let mut collector = DiskCollector::new();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let samples = collector.sample(1_700_000_000_000);
        assert!(
            samples
                .iter()
                .all(|s| !s.disk_id.eq_ignore_ascii_case("_Total")),
            "should never return _Total aggregate instance"
        );
    }
}
