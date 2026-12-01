use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::NO_ERROR;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, GetUnicastIpAddressTable, MIB_IF_TABLE2,
    MIB_UNICASTIPADDRESS_TABLE,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};

const TOPOLOGY_REFRESH_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NicMeta {
    pub if_kind: String, // "physical" | "virtual" | "filter"
    pub parent_if_id: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RawNicRow {
    pub alias: String,
    pub description: String,
    pub is_hardware: bool,
    pub is_filter: bool,
    pub is_up: bool,
    pub mac: Vec<u8>,
}

fn utf16_z_to_string(slice: &[u16]) -> String {
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..end]).trim().to_string()
}

fn mac_matches(a: &[u8], b: &[u8]) -> bool {
    if a.len() < 6 || b.len() < 6 {
        return false;
    }
    a == b || a[a.len() - 5..] == b[b.len() - 5..]
}

/// Classifies raw NIC rows into `physical`, `virtual`, and `filter` and links
/// virtual / NDIS filter adapters to their backing physical NIC.
/// OS flags (`is_hardware`, `is_filter`) take precedence over alias-name heuristics.
pub fn classify_nic_rows(rows: &[RawNicRow]) -> HashMap<String, NicMeta> {
    let mut physicals: Vec<&RawNicRow> = rows
        .iter()
        .filter(|r| r.is_hardware && !r.is_filter && !r.alias.is_empty())
        .collect();
    physicals.sort_by(|a, b| a.alias.cmp(&b.alias));

    let primary_uplink: Option<String> = physicals
        .iter()
        .find(|r| r.is_up && !r.alias.to_ascii_lowercase().contains("loopback"))
        .or_else(|| physicals.iter().find(|r| r.is_up))
        .or_else(|| physicals.first())
        .map(|r| r.alias.clone());

    let mut out = HashMap::new();
    for row in rows {
        if row.alias.is_empty() {
            continue;
        }
        let description = if row.description.trim().is_empty() {
            None
        } else {
            Some(row.description.trim().to_string())
        };

        if row.is_hardware && !row.is_filter {
            out.insert(
                row.alias.clone(),
                NicMeta {
                    if_kind: "physical".to_string(),
                    parent_if_id: None,
                    description,
                },
            );
            continue;
        }

        let kind = if row.is_filter { "filter" } else { "virtual" };

        // Resolve parent physical NIC:
        // 1) `<PhysicalAlias>-...` prefix (standard for NDIS LightWeight/Packet Filter Drivers)
        // 2) MAC address match (e.g., Wi-Fi Direct virtual adapters)
        // 3) Active physical uplink (e.g., Hyper-V vEthernet, WSL, Tailscale, VPN tunnels)
        let by_prefix = physicals
            .iter()
            .filter(|p| row.alias.starts_with(&format!("{}-", p.alias)))
            .max_by_key(|p| p.alias.len())
            .map(|p| p.alias.clone());

        let by_mac = by_prefix.or_else(|| {
            physicals
                .iter()
                .find(|p| mac_matches(&row.mac, &p.mac))
                .map(|p| p.alias.clone())
        });

        let parent_if_id = by_mac.or_else(|| primary_uplink.clone());

        out.insert(
            row.alias.clone(),
            NicMeta {
                if_kind: kind.to_string(),
                parent_if_id,
                description,
            },
        );
    }

    out
}

struct MibTableGuard(*mut MIB_IF_TABLE2);

impl Drop for MibTableGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeMibTable(self.0 as *const _);
            }
        }
    }
}

fn query_windows_nic_rows() -> (Vec<RawNicRow>, HashMap<u64, String>) {
    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    let status = unsafe { GetIfTable2(&mut table_ptr) };
    if status != NO_ERROR || table_ptr.is_null() {
        return (Vec::new(), HashMap::new());
    }
    let _guard = MibTableGuard(table_ptr);

    let table = unsafe { &*table_ptr };
    let count = table.NumEntries as usize;
    if count == 0 {
        return (Vec::new(), HashMap::new());
    }

    let rows = unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), count) };
    let mut out = Vec::with_capacity(count);
    let mut luid_to_alias = HashMap::with_capacity(count);
    for row in rows {
        let alias = utf16_z_to_string(&row.Alias);
        if alias.is_empty() {
            continue;
        }
        let luid_val = unsafe { row.InterfaceLuid.Value };
        luid_to_alias.insert(luid_val, alias.clone());
        let description = utf16_z_to_string(&row.Description);
        let flags = row.InterfaceAndOperStatusFlags._bitfield;
        let is_hardware = (flags & 0x01) != 0;
        let is_filter = (flags & 0x02) != 0;
        let is_up = row.OperStatus == IfOperStatusUp;
        let mac_len = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
        let mac = row.PhysicalAddress[..mac_len].to_vec();

        out.push(RawNicRow {
            alias,
            description,
            is_hardware,
            is_filter,
            is_up,
            mac,
        });
    }
    (out, luid_to_alias)
}

struct UnicastTableGuard(*mut MIB_UNICASTIPADDRESS_TABLE);

impl Drop for UnicastTableGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeMibTable(self.0 as *const _);
            }
        }
    }
}

fn query_ip_to_alias(luid_to_alias: &HashMap<u64, String>) -> HashMap<IpAddr, String> {
    let mut map = HashMap::new();
    if luid_to_alias.is_empty() {
        return map;
    }
    let mut table_ptr: *mut MIB_UNICASTIPADDRESS_TABLE = std::ptr::null_mut();
    let status = unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut table_ptr) };
    if status != NO_ERROR || table_ptr.is_null() {
        return map;
    }
    let _guard = UnicastTableGuard(table_ptr);

    let table = unsafe { &*table_ptr };
    let count = table.NumEntries as usize;
    if count == 0 {
        return map;
    }
    let rows = unsafe { std::slice::from_raw_parts(table.Table.as_ptr(), count) };
    for row in rows {
        let luid_val = unsafe { row.InterfaceLuid.Value };
        let Some(alias) = luid_to_alias.get(&luid_val) else {
            continue;
        };
        let family = unsafe { row.Address.si_family };
        if family == AF_INET {
            let s_addr = unsafe { row.Address.Ipv4.sin_addr.S_un.S_addr };
            let ip = IpAddr::V4(Ipv4Addr::from(s_addr.to_ne_bytes()));
            map.insert(ip, alias.clone());
        } else if family == AF_INET6 {
            let bytes = unsafe { row.Address.Ipv6.sin6_addr.u.Byte };
            let ip = IpAddr::V6(Ipv6Addr::from(bytes));
            map.insert(ip, alias.clone());
        }
    }
    map
}

pub struct NetworkTopology {
    meta_by_alias: HashMap<String, NicMeta>,
    ip_to_alias: HashMap<IpAddr, String>,
    last_refreshed: Option<Instant>,
}

impl NetworkTopology {
    pub fn new() -> Self {
        let mut topo = Self {
            meta_by_alias: HashMap::new(),
            ip_to_alias: HashMap::new(),
            last_refreshed: None,
        };
        topo.refresh_if_stale();
        topo
    }

    pub fn refresh_if_stale(&mut self) {
        let stale = match self.last_refreshed {
            None => true,
            Some(t) => t.elapsed() >= TOPOLOGY_REFRESH_INTERVAL,
        };
        if !stale {
            return;
        }
        let (rows, luid_to_alias) = query_windows_nic_rows();
        self.meta_by_alias = classify_nic_rows(&rows);
        self.ip_to_alias = query_ip_to_alias(&luid_to_alias);
        self.last_refreshed = Some(Instant::now());
    }

    pub fn meta_for(&self, alias: &str) -> Option<&NicMeta> {
        self.meta_by_alias.get(alias)
    }

    pub fn ip_to_alias(&self) -> &HashMap<IpAddr, String> {
        &self.ip_to_alias
    }
}

impl Default for NetworkTopology {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_nic_rows_links_filters_and_virtuals_to_physical() {
        let rows = vec![
            RawNicRow {
                alias: "Ethernet".into(),
                description: "Realtek PCIe GbE Family Controller".into(),
                is_hardware: true,
                is_filter: false,
                is_up: true,
                mac: vec![0x00, 0xD8, 0x61, 0xA9, 0xCA, 0x4E],
            },
            RawNicRow {
                alias: "Wi-Fi".into(),
                description: "TP-Link Wireless USB Adapter".into(),
                is_hardware: true,
                is_filter: false,
                is_up: false,
                mac: vec![0xD8, 0x44, 0x89, 0xB5, 0xF3, 0xE0],
            },
            RawNicRow {
                alias: "Ethernet-Npcap Packet Driver (NPCAP)-0000".into(),
                description: "Npcap Packet Driver".into(),
                is_hardware: false,
                is_filter: true,
                is_up: true,
                mac: vec![0x00, 0xD8, 0x61, 0xA9, 0xCA, 0x4E],
            },
            RawNicRow {
                alias: "Local Area Connection* 1".into(),
                description: "Microsoft Wi-Fi Direct Virtual Adapter".into(),
                is_hardware: false,
                is_filter: false,
                is_up: false,
                mac: vec![0xDA, 0x44, 0x89, 0xB5, 0xF3, 0xE0],
            },
            RawNicRow {
                alias: "vEthernet (WSL (Hyper-V firewall))".into(),
                description: "Hyper-V Virtual Ethernet Adapter #2".into(),
                is_hardware: false,
                is_filter: false,
                is_up: true,
                mac: vec![0x00, 0x15, 0x5D, 0xFE, 0x21, 0x9A],
            },
        ];

        let map = classify_nic_rows(&rows);
        assert_eq!(map["Ethernet"].if_kind, "physical");
        assert_eq!(map["Ethernet"].parent_if_id, None);
        assert_eq!(
            map["Ethernet"].description.as_deref(),
            Some("Realtek PCIe GbE Family Controller")
        );

        assert_eq!(
            map["Ethernet-Npcap Packet Driver (NPCAP)-0000"].if_kind,
            "filter"
        );
        assert_eq!(
            map["Ethernet-Npcap Packet Driver (NPCAP)-0000"]
                .parent_if_id
                .as_deref(),
            Some("Ethernet")
        );

        assert_eq!(map["Local Area Connection* 1"].if_kind, "virtual");
        assert_eq!(
            map["Local Area Connection* 1"].parent_if_id.as_deref(),
            Some("Wi-Fi")
        );

        assert_eq!(map["vEthernet (WSL (Hyper-V firewall))"].if_kind, "virtual");
        assert_eq!(
            map["vEthernet (WSL (Hyper-V firewall))"]
                .parent_if_id
                .as_deref(),
            Some("Ethernet")
        );

        let hw_with_filter_name = vec![RawNicRow {
            alias: "Ethernet Filter Driver".into(),
            description: "Realtek Hardware NIC".into(),
            is_hardware: true,
            is_filter: false,
            is_up: true,
            mac: vec![0x00, 0xD8, 0x61, 0xA9, 0xCA, 0x4E],
        }];
        let hw_map = classify_nic_rows(&hw_with_filter_name);
        assert_eq!(hw_map["Ethernet Filter Driver"].if_kind, "physical");
    }

    #[test]
    fn network_topology_loads_without_panic() {
        let topo = NetworkTopology::new();
        let _ = topo.meta_for("Ethernet");
    }
}
