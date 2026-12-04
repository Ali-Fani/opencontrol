use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use opencontrol_common::GpuDeviceSample;
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_ERROR_NOT_FOUND,
    IDXGIFactory1,
};
use windows::Win32::System::Performance::{
    PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::gpu_backends::{GpuSensorBackend, VendorGpuTelemetry, default_vendor_backends};

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const ADAPTER_REFRESH_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub struct GpuSample {
    pub system_gpu_pct: Option<f32>,
    pub temp_gpu_c: Option<f32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub power_w: Option<f32>,
    pub gpus: Vec<GpuDeviceSample>,
    pub per_pid_gpu_pct: HashMap<u32, f32>,
    pub per_pid_vram_bytes: HashMap<u32, u64>,
    pub per_pid_shared_bytes: HashMap<u32, u64>,
}

#[derive(Debug, Clone)]
pub(crate) struct DxgiAdapterInfo {
    pub luid: String,
    pub name: String,
    pub vendor: String,
    pub vram_total_bytes: u64,
    pub shared_mem_total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum EngineBucket {
    ThreeD,
    Copy,
    VideoDecode,
    VideoEncode,
    Compute,
    Other,
}

#[derive(Debug, Default)]
pub(crate) struct PdhGpuMetrics {
    pub engine_by_luid: HashMap<(String, EngineBucket), f64>,
    pub adapter_vram_used: HashMap<String, u64>,
    pub adapter_shared_used: HashMap<String, u64>,
    pub per_pid_gpu_pct: HashMap<u32, f32>,
    pub per_pid_vram_bytes: HashMap<u32, u64>,
    pub per_pid_shared_bytes: HashMap<u32, u64>,
    pub seen_luids: HashSet<String>,
}

/// Zero-driver user-mode multi-GPU collector combining DXGI 1.4 enumeration,
/// Windows PDH GPU Engine/Memory counters, and vendor sensor backends (NVML/ADL/IGCL).
pub struct GpuCollector {
    query: PDH_HQUERY,
    engine_util_counter: Option<PDH_HCOUNTER>,
    adapter_ded_counter: Option<PDH_HCOUNTER>,
    adapter_shared_counter: Option<PDH_HCOUNTER>,
    proc_ded_counter: Option<PDH_HCOUNTER>,
    proc_shared_counter: Option<PDH_HCOUNTER>,
    primed: bool,
    adapters: Vec<DxgiAdapterInfo>,
    last_adapter_refresh: Instant,
    backends: Vec<Box<dyn GpuSensorBackend>>,
}

unsafe impl Send for GpuCollector {}

impl GpuCollector {
    pub fn new() -> Self {
        Self::with_backends(default_vendor_backends())
    }

    pub fn with_backends(backends: Vec<Box<dyn GpuSensorBackend>>) -> Self {
        let mut query = PDH_HQUERY::default();
        let open_status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };

        let (
            engine_util_counter,
            adapter_ded_counter,
            adapter_shared_counter,
            proc_ded_counter,
            proc_shared_counter,
            primed,
        ) = if open_status == 0 && !query.is_invalid() {
            let c1 = add_optional_counter(query, "\\GPU Engine(*)\\Utilization Percentage");
            let c2 = add_optional_counter(query, "\\GPU Adapter Memory(*)\\Dedicated Usage");
            let c3 = add_optional_counter(query, "\\GPU Adapter Memory(*)\\Shared Usage");
            let c4 = add_optional_counter(query, "\\GPU Process Memory(*)\\Dedicated Usage");
            let c5 = add_optional_counter(query, "\\GPU Process Memory(*)\\Shared Usage");

            let has_any = c1.is_some() || c2.is_some() || c3.is_some() || c4.is_some() || c5.is_some();
            if has_any {
                let prime_status = unsafe { PdhCollectQueryData(query) };
                (c1, c2, c3, c4, c5, prime_status == 0)
            } else {
                unsafe {
                    let _ = PdhCloseQuery(query);
                }
                query = PDH_HQUERY::default();
                (None, None, None, None, None, false)
            }
        } else {
            (None, None, None, None, None, false)
        };

        Self {
            query,
            engine_util_counter,
            adapter_ded_counter,
            adapter_shared_counter,
            proc_ded_counter,
            proc_shared_counter,
            primed,
            adapters: discover_dxgi_adapters(),
            last_adapter_refresh: Instant::now(),
            backends,
        }
    }

    pub fn sample(&mut self, ts_ms: i64) -> GpuSample {
        if self.last_adapter_refresh.elapsed() >= ADAPTER_REFRESH_INTERVAL {
            self.adapters = discover_dxgi_adapters();
            self.last_adapter_refresh = Instant::now();
        }

        let pdh = self.collect_pdh_metrics();

        // Refresh adapters immediately if PDH reports an unfamiliar LUID.
        if !pdh.seen_luids.is_empty() {
            let known: HashSet<&str> = self.adapters.iter().map(|a| a.luid.as_str()).collect();
            if pdh
                .seen_luids
                .iter()
                .any(|luid| !known.contains(luid.as_str()))
            {
                self.adapters = discover_dxgi_adapters();
                self.last_adapter_refresh = Instant::now();
            }
        }

        let mut vendor_items = Vec::new();
        for backend in &mut self.backends {
            vendor_items.extend(backend.poll());
        }

        merge_gpu_telemetry(ts_ms, &self.adapters, &pdh, &vendor_items)
    }

    fn collect_pdh_metrics(&mut self) -> PdhGpuMetrics {
        let mut metrics = PdhGpuMetrics::default();
        if self.query.is_invalid() {
            return metrics;
        }
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return metrics;
        }

        if self.primed {
            if let Some(counter) = self.engine_util_counter {
                let mut per_pid: HashMap<u32, f64> = HashMap::new();
                read_pdh_counter_doubles(counter, |name, val| {
                    if let Some((pid, luid, engtype)) = parse_gpu_engine_instance(name) {
                        let bucket = classify_engine(&engtype);
                        metrics.seen_luids.insert(luid.clone());
                        *metrics.engine_by_luid.entry((luid, bucket)).or_insert(0.0) += val;
                        *per_pid.entry(pid).or_insert(0.0) += val;
                    }
                });
                metrics.per_pid_gpu_pct = per_pid
                    .into_iter()
                    .filter_map(|(pid, v)| {
                        let clamped = v.clamp(0.0, 100.0) as f32;
                        (clamped > 0.0).then_some((pid, clamped))
                    })
                    .collect();
            }
        } else {
            self.primed = true;
        }

        if let Some(counter) = self.adapter_ded_counter {
            read_pdh_counter_bytes(counter, |name, bytes| {
                if let Some(luid) = parse_gpu_adapter_memory_instance(name) {
                    metrics.seen_luids.insert(luid.clone());
                    *metrics.adapter_vram_used.entry(luid).or_insert(0) += bytes;
                }
            });
        }

        if let Some(counter) = self.adapter_shared_counter {
            read_pdh_counter_bytes(counter, |name, bytes| {
                if let Some(luid) = parse_gpu_adapter_memory_instance(name) {
                    metrics.seen_luids.insert(luid.clone());
                    *metrics.adapter_shared_used.entry(luid).or_insert(0) += bytes;
                }
            });
        }

        if let Some(counter) = self.proc_ded_counter {
            read_pdh_counter_bytes(counter, |name, bytes| {
                if let Some((pid, luid)) = parse_gpu_process_memory_instance(name) {
                    metrics.seen_luids.insert(luid);
                    if bytes > 0 {
                        *metrics.per_pid_vram_bytes.entry(pid).or_insert(0) += bytes;
                    }
                }
            });
        }

        if let Some(counter) = self.proc_shared_counter {
            read_pdh_counter_bytes(counter, |name, bytes| {
                if let Some((pid, luid)) = parse_gpu_process_memory_instance(name) {
                    metrics.seen_luids.insert(luid);
                    if bytes > 0 {
                        *metrics.per_pid_shared_bytes.entry(pid).or_insert(0) += bytes;
                    }
                }
            });
        }

        metrics
    }
}

impl Default for GpuCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GpuCollector {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
            self.query = PDH_HQUERY::default();
        }
    }
}

fn add_optional_counter(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut counter = PDH_HCOUNTER::default();
    let status = unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) };
    (status == 0 && !counter.is_invalid()).then_some(counter)
}

fn read_pdh_counter_array<F>(counter: PDH_HCOUNTER, format: PDH_FMT, mut on_item: F)
where
    F: FnMut(&str, &PDH_FMT_COUNTERVALUE_ITEM_W),
{
    let mut buf_size: u32 = 0;
    let mut item_count: u32 = 0;
    let first = unsafe {
        PdhGetFormattedCounterArrayW(counter, format, &mut buf_size, &mut item_count, None)
    };
    if first != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
        return;
    }

    let mut buf = vec![0u8; buf_size as usize];
    let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    let second = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            format,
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
        if item.FmtValue.CStatus != 0 || item.szName.is_null() {
            continue;
        }
        let name = unsafe { pwstr_to_string(item.szName) };
        if !name.is_empty() {
            on_item(&name, item);
        }
    }
}

fn read_pdh_counter_doubles<F>(counter: PDH_HCOUNTER, mut on_val: F)
where
    F: FnMut(&str, f64),
{
    read_pdh_counter_array(counter, PDH_FMT_DOUBLE, |name, item| {
        let val = unsafe { item.FmtValue.Anonymous.doubleValue };
        if val.is_finite() && val >= 0.0 {
            on_val(name, val);
        }
    });
}

fn read_pdh_counter_bytes<F>(counter: PDH_HCOUNTER, mut on_bytes: F)
where
    F: FnMut(&str, u64),
{
    read_pdh_counter_array(counter, PDH_FMT_LARGE, |name, item| {
        let val = unsafe { item.FmtValue.Anonymous.largeValue };
        if val >= 0 {
            on_bytes(name, val as u64);
        }
    });
}

unsafe fn pwstr_to_string(pw: PWSTR) -> String {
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

pub(crate) fn format_luid(luid: LUID) -> String {
    format!("0x{:08X}_0x{:08X}", luid.HighPart as u32, luid.LowPart)
}

pub(crate) fn vendor_from_pci_id(vendor_id: u32) -> &'static str {
    match vendor_id {
        0x10DE => "nvidia",
        0x1002 => "amd",
        0x8086 => "intel",
        _ => "other",
    }
}

pub(crate) fn decode_utf16_nul(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn discover_dxgi_adapters() -> Vec<DxgiAdapterInfo> {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return Vec::new();
    };

    let mut adapters = Vec::new();
    let mut idx = 0u32;
    loop {
        let adapter = match unsafe { factory.EnumAdapters1(idx) } {
            Ok(a) => a,
            Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => break,
        };
        idx += 1;

        let Ok(desc): Result<DXGI_ADAPTER_DESC1, _> = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }

        let name = decode_utf16_nul(&desc.Description);
        adapters.push(DxgiAdapterInfo {
            luid: format_luid(desc.AdapterLuid),
            name: if name.is_empty() {
                "GPU".to_string()
            } else {
                name
            },
            vendor: vendor_from_pci_id(desc.VendorId).to_string(),
            vram_total_bytes: desc.DedicatedVideoMemory as u64,
            shared_mem_total_bytes: desc.SharedSystemMemory as u64,
        });
    }

    adapters
}

/// Canonicalizes a `"0xHHHHHHHH_0xLLLLLLLL"` LUID string case-insensitively.
pub(crate) fn canonicalize_luid(raw: &str) -> Option<String> {
    let (hi_str, lo_str) = raw.split_once('_')?;
    let hi = parse_hex_u32(hi_str)?;
    let lo = parse_hex_u32(lo_str)?;
    Some(format!("0x{hi:08X}_0x{lo:08X}"))
}

fn parse_hex_u32(s: &str) -> Option<u32> {
    let trimmed = s.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    u32::from_str_radix(hex, 16).ok()
}

fn extract_luid_after_prefix(s: &str) -> Option<String> {
    let lower = s.to_ascii_lowercase();
    let pos = lower.find("luid_")?;
    let after = &s[pos + 5..];
    let mut parts = after.split('_');
    let hi = parts.next()?;
    let lo = parts.next()?;
    canonicalize_luid(&format!("{hi}_{lo}"))
}

/// Parses `"pid_1234_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D"` -> `(pid, luid, engtype)`.
pub(crate) fn parse_gpu_engine_instance(name: &str) -> Option<(u32, String, String)> {
    let lower = name.to_ascii_lowercase();
    let pid_rest = lower.strip_prefix("pid_")?;
    let (pid_str, _) = pid_rest.split_once('_')?;
    let pid: u32 = pid_str.parse().ok()?;

    let luid = extract_luid_after_prefix(name)?;

    let engtype = lower
        .rsplit_once("engtype_")
        .map(|(prefix, _)| {
            let offset = prefix.len() + "engtype_".len();
            name[offset..].to_string()
        })
        .unwrap_or_else(|| "other".to_string());

    Some((pid, luid, engtype))
}

/// Parses `"luid_0x00000000_0x00012345_phys_0"` -> `canonical_luid`.
pub(crate) fn parse_gpu_adapter_memory_instance(name: &str) -> Option<String> {
    extract_luid_after_prefix(name)
}

/// Parses `"pid_1234_luid_0x00000000_0x00012345_phys_0"` -> `(pid, canonical_luid)`.
pub(crate) fn parse_gpu_process_memory_instance(name: &str) -> Option<(u32, String)> {
    let lower = name.to_ascii_lowercase();
    let pid_rest = lower.strip_prefix("pid_")?;
    let (pid_str, _) = pid_rest.split_once('_')?;
    let pid: u32 = pid_str.parse().ok()?;
    let luid = extract_luid_after_prefix(name)?;
    Some((pid, luid))
}

pub(crate) fn classify_engine(engtype: &str) -> EngineBucket {
    match engtype.trim().to_ascii_lowercase().as_str() {
        "3d" | "highpriority3d" => EngineBucket::ThreeD,
        "copy" => EngineBucket::Copy,
        "videodecode" | "video_decode" => EngineBucket::VideoDecode,
        "videoencode" | "video_encode" => EngineBucket::VideoEncode,
        "compute" | "cuda" | "directml" => EngineBucket::Compute,
        _ => EngineBucket::Other,
    }
}

fn normalize_gpu_name(name: &str) -> String {
    let mut s = name.to_ascii_lowercase();
    for token in ["(r)", "(tm)", "(c)", "nvidia", "amd", "intel", "corporation"] {
        s = s.replace(token, " ");
    }
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect()
}

fn match_vendor_telemetry(
    adapters: &[DxgiAdapterInfo],
    vendor_items: &[VendorGpuTelemetry],
) -> (Vec<Option<usize>>, Vec<bool>) {
    let mut adapter_to_vendor: Vec<Option<usize>> = vec![None; adapters.len()];
    let mut used_vendor = vec![false; vendor_items.len()];

    // Pass 1: exact canonical LUID match.
    for (ai, adapter) in adapters.iter().enumerate() {
        for (vi, vt) in vendor_items.iter().enumerate() {
            if used_vendor[vi] {
                continue;
            }
            if let Some(vt_luid) = vt.luid.as_deref().and_then(canonicalize_luid)
                && vt_luid == adapter.luid
            {
                adapter_to_vendor[ai] = Some(vi);
                used_vendor[vi] = true;
                break;
            }
        }
    }

    // Pass 2: vendor + normalized name match.
    let norm_adapters: Vec<String> = adapters.iter().map(|a| normalize_gpu_name(&a.name)).collect();
    let norm_vendors: Vec<String> = vendor_items
        .iter()
        .map(|v| normalize_gpu_name(&v.name))
        .collect();

    for (ai, adapter) in adapters.iter().enumerate() {
        if adapter_to_vendor[ai].is_some() {
            continue;
        }
        let na = &norm_adapters[ai];
        if na.is_empty() {
            continue;
        }
        for (vi, vt) in vendor_items.iter().enumerate() {
            if used_vendor[vi] || vt.vendor != adapter.vendor {
                continue;
            }
            let nv = &norm_vendors[vi];
            if !nv.is_empty() && (na == nv || na.contains(nv) || nv.contains(na)) {
                adapter_to_vendor[ai] = Some(vi);
                used_vendor[vi] = true;
                break;
            }
        }
    }

    // Pass 3: nth unmatched adapter of that vendor.
    for (ai, adapter) in adapters.iter().enumerate() {
        if adapter_to_vendor[ai].is_some() {
            continue;
        }
        for (vi, vt) in vendor_items.iter().enumerate() {
            if !used_vendor[vi] && vt.vendor == adapter.vendor {
                adapter_to_vendor[ai] = Some(vi);
                used_vendor[vi] = true;
                break;
            }
        }
    }

    (adapter_to_vendor, used_vendor)
}

pub(crate) fn merge_gpu_telemetry(
    ts_ms: i64,
    adapters: &[DxgiAdapterInfo],
    pdh: &PdhGpuMetrics,
    vendor_items: &[VendorGpuTelemetry],
) -> GpuSample {
    let (adapter_to_vendor, used_vendor) = match_vendor_telemetry(adapters, vendor_items);

    let mut gpus = Vec::with_capacity(adapters.len());
    let mut any_pdh_util = false;
    let mut any_vendor_util = false;

    for (ai, adapter) in adapters.iter().enumerate() {
        let vt = adapter_to_vendor[ai].map(|vi| &vendor_items[vi]);

        let engine_pct = |bucket: EngineBucket| -> Option<f32> {
            pdh.engine_by_luid
                .get(&(adapter.luid.clone(), bucket))
                .map(|&v| v.clamp(0.0, 100.0) as f32)
        };

        let engine_3d_pct = engine_pct(EngineBucket::ThreeD);
        let engine_copy_pct = engine_pct(EngineBucket::Copy);
        let engine_video_decode_pct = engine_pct(EngineBucket::VideoDecode);
        let engine_video_encode_pct = engine_pct(EngineBucket::VideoEncode);
        let engine_compute_pct = engine_pct(EngineBucket::Compute);
        let engine_other_pct = engine_pct(EngineBucket::Other);

        let pdh_max_engine = [
            engine_3d_pct,
            engine_copy_pct,
            engine_video_decode_pct,
            engine_video_encode_pct,
            engine_compute_pct,
            engine_other_pct,
        ]
        .into_iter()
        .flatten()
        .reduce(f32::max);

        if pdh_max_engine.is_some() {
            any_pdh_util = true;
        }
        if vt.and_then(|v| v.utilization_pct).is_some() {
            any_vendor_util = true;
        }

        let utilization_pct = pdh_max_engine
            .or_else(|| vt.and_then(|v| v.utilization_pct))
            .unwrap_or(0.0)
            .clamp(0.0, 100.0);

        let vram_used_bytes = pdh
            .adapter_vram_used
            .get(&adapter.luid)
            .copied()
            .or_else(|| vt.and_then(|v| v.vram_used_bytes))
            .unwrap_or(0);

        let vram_total_bytes = if adapter.vram_total_bytes > 0 {
            adapter.vram_total_bytes
        } else {
            vt.and_then(|v| v.vram_total_bytes).unwrap_or(0)
        };

        let shared_mem_used_bytes = pdh
            .adapter_shared_used
            .get(&adapter.luid)
            .copied()
            .unwrap_or(0);

        gpus.push(GpuDeviceSample {
            ts_ms,
            gpu_id: adapter.luid.clone(),
            name: adapter.name.clone(),
            vendor: adapter.vendor.clone(),
            utilization_pct,
            engine_3d_pct,
            engine_copy_pct,
            engine_video_decode_pct,
            engine_video_encode_pct,
            engine_compute_pct,
            vram_used_bytes,
            vram_total_bytes,
            shared_mem_used_bytes,
            shared_mem_total_bytes: adapter.shared_mem_total_bytes,
            temp_c: vt.and_then(|v| v.temp_c),
            temp_hotspot_c: vt.and_then(|v| v.temp_hotspot_c),
            power_w: vt.and_then(|v| v.power_w),
            power_limit_w: vt.and_then(|v| v.power_limit_w),
            clock_core_mhz: vt.and_then(|v| v.clock_core_mhz),
            clock_mem_mhz: vt.and_then(|v| v.clock_mem_mhz),
            fan_speed_pct: vt.and_then(|v| v.fan_speed_pct),
            fan_rpm: vt.and_then(|v| v.fan_rpm),
        });
    }

    // If DXGI found no hardware adapters (e.g., headless VM) but a vendor backend reported
    // telemetry, surface those devices directly so sensor telemetry is not lost.
    if gpus.is_empty() {
        for (vi, vt) in vendor_items.iter().enumerate() {
            if used_vendor[vi] {
                continue;
            }
            if vt.utilization_pct.is_some() {
                any_vendor_util = true;
            }
            gpus.push(GpuDeviceSample {
                ts_ms,
                gpu_id: vt
                    .luid
                    .as_deref()
                    .and_then(canonicalize_luid)
                    .unwrap_or_else(|| format!("{}:{vi}", vt.vendor)),
                name: vt.name.clone(),
                vendor: vt.vendor.clone(),
                utilization_pct: vt.utilization_pct.unwrap_or(0.0).clamp(0.0, 100.0),
                engine_3d_pct: None,
                engine_copy_pct: None,
                engine_video_decode_pct: None,
                engine_video_encode_pct: None,
                engine_compute_pct: None,
                vram_used_bytes: vt.vram_used_bytes.unwrap_or(0),
                vram_total_bytes: vt.vram_total_bytes.unwrap_or(0),
                shared_mem_used_bytes: 0,
                shared_mem_total_bytes: 0,
                temp_c: vt.temp_c,
                temp_hotspot_c: vt.temp_hotspot_c,
                power_w: vt.power_w,
                power_limit_w: vt.power_limit_w,
                clock_core_mhz: vt.clock_core_mhz,
                clock_mem_mhz: vt.clock_mem_mhz,
                fan_speed_pct: vt.fan_speed_pct,
                fan_rpm: vt.fan_rpm,
            });
        }
    }

    let system_gpu_pct = if any_pdh_util || any_vendor_util {
        gpus.iter()
            .map(|g| g.utilization_pct)
            .reduce(f32::max)
            .map(|v| v.clamp(0.0, 100.0))
    } else if !pdh.engine_by_luid.is_empty() {
        Some(
            pdh.engine_by_luid
                .values()
                .copied()
                .fold(0.0_f64, f64::max)
                .clamp(0.0, 100.0) as f32,
        )
    } else {
        None
    };

    let temp_gpu_c = gpus.iter().filter_map(|g| g.temp_c).reduce(f32::max);

    let total_vram_sum: u64 = gpus.iter().map(|g| g.vram_total_bytes).sum();
    let used_vram_sum: u64 = gpus.iter().map(|g| g.vram_used_bytes).sum();
    let vram_total_bytes = (total_vram_sum > 0).then_some(total_vram_sum);
    let vram_used_bytes =
        (total_vram_sum > 0 || used_vram_sum > 0).then_some(used_vram_sum);

    let mut power_sum = 0.0f32;
    let mut any_power = false;
    for g in &gpus {
        if let Some(w) = g.power_w {
            power_sum += w;
            any_power = true;
        }
    }
    let power_w = any_power.then_some(power_sum);

    GpuSample {
        system_gpu_pct,
        temp_gpu_c,
        vram_used_bytes,
        vram_total_bytes,
        power_w,
        gpus,
        per_pid_gpu_pct: pdh.per_pid_gpu_pct.clone(),
        per_pid_vram_bytes: pdh.per_pid_vram_bytes.clone(),
        per_pid_shared_bytes: pdh.per_pid_shared_bytes.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockBackend {
        items: Vec<VendorGpuTelemetry>,
    }

    impl GpuSensorBackend for MockBackend {
        fn name(&self) -> &'static str {
            "mock"
        }

        fn poll(&mut self) -> Vec<VendorGpuTelemetry> {
            self.items.clone()
        }
    }

    #[test]
    fn pdh_instance_parsers_extract_canonical_fields() {
        let eng = parse_gpu_engine_instance(
            "pid_4820_luid_0x00000000_0x00010a42_phys_0_eng_0_engtype_HighPriority3D",
        )
        .expect("should parse GPU Engine instance");
        assert_eq!(eng.0, 4820);
        assert_eq!(eng.1, "0x00000000_0x00010A42");
        assert_eq!(eng.2, "HighPriority3D");

        let adapter_mem =
            parse_gpu_adapter_memory_instance("luid_0x00000000_0x00010a42_phys_0")
                .expect("should parse GPU Adapter Memory instance");
        assert_eq!(adapter_mem, "0x00000000_0x00010A42");

        let proc_mem =
            parse_gpu_process_memory_instance("pid_912_luid_0x00000001_0x0000abcd_phys_0")
                .expect("should parse GPU Process Memory instance");
        assert_eq!(proc_mem.0, 912);
        assert_eq!(proc_mem.1, "0x00000001_0x0000ABCD");
    }

    #[test]
    fn engine_classification_maps_all_buckets() {
        assert_eq!(classify_engine("3D"), EngineBucket::ThreeD);
        assert_eq!(classify_engine("HighPriority3D"), EngineBucket::ThreeD);
        assert_eq!(classify_engine("Copy"), EngineBucket::Copy);
        assert_eq!(classify_engine("VideoDecode"), EngineBucket::VideoDecode);
        assert_eq!(classify_engine("VideoEncode"), EngineBucket::VideoEncode);
        assert_eq!(classify_engine("Compute"), EngineBucket::Compute);
        assert_eq!(classify_engine("Cuda"), EngineBucket::Compute);
        assert_eq!(classify_engine("DirectML"), EngineBucket::Compute);
        assert_eq!(classify_engine("GDI Render"), EngineBucket::Other);
    }

    #[test]
    fn mock_multi_gpu_merge_matches_luid_name_and_fallback() {
        let adapters = vec![
            DxgiAdapterInfo {
                luid: "0x00000000_0x00010001".to_string(),
                name: "Intel(R) Arc(TM) A770 Graphics".to_string(),
                vendor: "intel".to_string(),
                vram_total_bytes: 16 * 1024 * 1024 * 1024,
                shared_mem_total_bytes: 32 * 1024 * 1024 * 1024,
            },
            DxgiAdapterInfo {
                luid: "0x00000000_0x00020002".to_string(),
                name: "NVIDIA GeForce RTX 4090".to_string(),
                vendor: "nvidia".to_string(),
                vram_total_bytes: 24 * 1024 * 1024 * 1024,
                shared_mem_total_bytes: 32 * 1024 * 1024 * 1024,
            },
            DxgiAdapterInfo {
                luid: "0x00000000_0x00030003".to_string(),
                name: "AMD Radeon RX 7900 XTX".to_string(),
                vendor: "amd".to_string(),
                vram_total_bytes: 24 * 1024 * 1024 * 1024,
                shared_mem_total_bytes: 32 * 1024 * 1024 * 1024,
            },
        ];

        let mut pdh = PdhGpuMetrics::default();
        pdh.engine_by_luid.insert(
            ("0x00000000_0x00020002".to_string(), EngineBucket::ThreeD),
            42.5,
        );
        pdh.engine_by_luid.insert(
            ("0x00000000_0x00020002".to_string(), EngineBucket::VideoEncode),
            12.0,
        );
        pdh.engine_by_luid.insert(
            ("0x00000000_0x00010001".to_string(), EngineBucket::Compute),
            15.0,
        );
        pdh.adapter_vram_used
            .insert("0x00000000_0x00020002".to_string(), 4_000_000_000);
        pdh.adapter_shared_used
            .insert("0x00000000_0x00020002".to_string(), 250_000_000);
        pdh.per_pid_gpu_pct.insert(101, 42.5);
        pdh.per_pid_vram_bytes.insert(101, 2_000_000_000);
        pdh.per_pid_shared_bytes.insert(101, 100_000_000);

        let vendor_items = vec![
            // Matched by exact LUID (lowercase to test canonicalization).
            VendorGpuTelemetry {
                vendor: "intel".to_string(),
                name: "Different Name".to_string(),
                luid: Some("0x00000000_0x00010001".to_string()),
                temp_c: Some(54.0),
                power_w: Some(45.0),
                clock_core_mhz: Some(2100),
                ..Default::default()
            },
            // Matched by vendor + normalized name.
            VendorGpuTelemetry {
                vendor: "nvidia".to_string(),
                name: "GeForce RTX 4090".to_string(),
                luid: None,
                temp_c: Some(67.0),
                power_w: Some(285.0),
                power_limit_w: Some(450.0),
                clock_core_mhz: Some(2520),
                clock_mem_mhz: Some(10501),
                fan_speed_pct: Some(55.0),
                ..Default::default()
            },
            // Matched by nth unmatched adapter of vendor ("amd").
            VendorGpuTelemetry {
                vendor: "amd".to_string(),
                name: "Generic RDNA3 Device".to_string(),
                luid: None,
                temp_c: Some(61.0),
                temp_hotspot_c: Some(78.0),
                power_w: Some(120.0),
                fan_rpm: Some(1400),
                vram_used_bytes: Some(1_500_000_000),
                ..Default::default()
            },
        ];

        let merged = merge_gpu_telemetry(1_700_000_000_000, &adapters, &pdh, &vendor_items);
        assert_eq!(merged.gpus.len(), 3);
        assert_eq!(merged.system_gpu_pct, Some(42.5));
        assert_eq!(merged.temp_gpu_c, Some(67.0));
        assert_eq!(merged.power_w, Some(450.0));
        assert_eq!(
            merged.vram_used_bytes,
            Some(4_000_000_000 + 1_500_000_000)
        );
        assert_eq!(
            merged.vram_total_bytes,
            Some((16 + 24 + 24) * 1024 * 1024 * 1024)
        );

        let intel = &merged.gpus[0];
        assert_eq!(intel.temp_c, Some(54.0));
        assert_eq!(intel.engine_compute_pct, Some(15.0));

        let nvidia = &merged.gpus[1];
        assert_eq!(nvidia.utilization_pct, 42.5);
        assert_eq!(nvidia.engine_3d_pct, Some(42.5));
        assert_eq!(nvidia.engine_video_encode_pct, Some(12.0));
        assert_eq!(nvidia.vram_used_bytes, 4_000_000_000);
        assert_eq!(nvidia.shared_mem_used_bytes, 250_000_000);
        assert_eq!(nvidia.fan_speed_pct, Some(55.0));

        let amd = &merged.gpus[2];
        assert_eq!(amd.temp_hotspot_c, Some(78.0));
        assert_eq!(amd.fan_rpm, Some(1400));
        assert_eq!(amd.vram_used_bytes, 1_500_000_000);

        assert_eq!(merged.per_pid_gpu_pct.get(&101), Some(&42.5));
        assert_eq!(merged.per_pid_vram_bytes.get(&101), Some(&2_000_000_000));
        assert_eq!(merged.per_pid_shared_bytes.get(&101), Some(&100_000_000));
    }

    #[test]
    fn with_backends_custom_mock_and_live_smoke() {
        let mock = MockBackend {
            items: vec![VendorGpuTelemetry {
                vendor: "nvidia".to_string(),
                name: "Mock GPU".to_string(),
                temp_c: Some(50.0),
                ..Default::default()
            }],
        };
        let mut custom = GpuCollector::with_backends(vec![Box::new(mock)]);
        let _ = custom.sample(1_700_000_000_000);

        let mut live = GpuCollector::new();
        std::thread::sleep(Duration::from_millis(120));
        let sample = live.sample(1_700_000_000_120);
        if let Some(pct) = sample.system_gpu_pct {
            assert!((0.0..=100.0).contains(&pct));
        }
        for g in &sample.gpus {
            assert!((0.0..=100.0).contains(&g.utilization_pct));
        }
    }
}
