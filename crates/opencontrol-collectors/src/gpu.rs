use std::collections::HashMap;

use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::PCWSTR;

const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[derive(Debug, Default)]
pub struct GpuSample {
    pub system_gpu_pct: Option<f32>,
    pub per_pid_gpu_pct: HashMap<u32, f32>,
}

/// Samples Windows GPU Engine utilization via PDH (`\GPU Engine(*)\Utilization Percentage`).
pub struct GpuCollector {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    primed: bool,
}

unsafe impl Send for GpuCollector {}

impl GpuCollector {
    pub fn new() -> Self {
        let mut query = PDH_HQUERY::default();
        let mut counter = PDH_HCOUNTER::default();

        let open_status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) };
        if open_status != 0 {
            return Self {
                query: PDH_HQUERY::default(),
                counter: PDH_HCOUNTER::default(),
                primed: false,
            };
        }

        let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
            .encode_utf16()
            .collect();
        let add_status =
            unsafe { PdhAddEnglishCounterW(query, PCWSTR(path.as_ptr()), 0, &mut counter) };
        if add_status != 0 {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return Self {
                query: PDH_HQUERY::default(),
                counter: PDH_HCOUNTER::default(),
                primed: false,
            };
        }

        // Prime the PDH rate counter once; the next sample >= ~100ms later yields deltas.
        let prime_status = unsafe { PdhCollectQueryData(query) };
        Self {
            query,
            counter,
            primed: prime_status == 0,
        }
    }

    pub fn sample(&mut self) -> GpuSample {
        if self.query.is_invalid() || self.counter.is_invalid() {
            return GpuSample::default();
        }

        let status = unsafe { PdhCollectQueryData(self.query) };
        if status != 0 {
            return GpuSample::default();
        }
        if !self.primed {
            self.primed = true;
            return GpuSample::default();
        }

        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let first = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                None,
            )
        };
        if first != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return GpuSample::default();
        }

        let mut buf = vec![0u8; buf_size as usize];
        let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        let second = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                Some(items_ptr),
            )
        };
        if second != 0 {
            return GpuSample::default();
        }

        let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        let mut engine_totals: HashMap<(String, String), f64> = HashMap::new();
        let mut per_pid: HashMap<u32, f64> = HashMap::new();

        for item in items {
            if item.FmtValue.CStatus != 0 {
                continue;
            }
            let val = unsafe { item.FmtValue.Anonymous.doubleValue };
            if !val.is_finite() || val < 0.0 {
                continue;
            }

            if item.szName.is_null() {
                continue;
            }
            let name = unsafe { pwstr_to_string(item.szName) };
            if let Some((pid, luid, engtype)) = parse_gpu_instance(&name) {
                *engine_totals.entry((luid, engtype)).or_insert(0.0) += val;
                *per_pid.entry(pid).or_insert(0.0) += val;
            }
        }

        if engine_totals.is_empty() {
            return GpuSample::default();
        }

        let max_engine = engine_totals
            .values()
            .copied()
            .fold(0.0_f64, f64::max)
            .clamp(0.0, 100.0) as f32;

        let per_pid_gpu_pct = per_pid
            .into_iter()
            .filter_map(|(pid, v)| {
                let clamped = v.clamp(0.0, 100.0) as f32;
                if clamped > 0.0 {
                    Some((pid, clamped))
                } else {
                    None
                }
            })
            .collect();

        GpuSample {
            system_gpu_pct: Some(max_engine),
            per_pid_gpu_pct,
        }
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
            self.counter = PDH_HCOUNTER::default();
        }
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

/// Parses `"pid_1234_luid_0x00000000_0x00012345_phys_0_eng_0_engtype_3D"` -> `(pid, luid, engtype)`.
fn parse_gpu_instance(name: &str) -> Option<(u32, String, String)> {
    let pid_start = name.strip_prefix("pid_")?;
    let (pid_str, rest) = pid_start.split_once('_')?;
    let pid: u32 = pid_str.parse().ok()?;

    let luid = if let Some((_, after_luid)) = rest.split_once("luid_") {
        after_luid
            .split("_phys_")
            .next()
            .unwrap_or("0")
            .to_string()
    } else {
        "0".to_string()
    };

    let engtype = rest
        .rsplit_once("engtype_")
        .map(|(_, e)| e.to_string())
        .unwrap_or_else(|| "other".to_string());

    Some((pid, luid, engtype))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_instance_parser_extracts_pid_luid_engtype() {
        let parsed =
            parse_gpu_instance("pid_4820_luid_0x00000000_0x00010A42_phys_0_eng_0_engtype_3D")
                .expect("should parse standard Windows GPU Engine instance");
        assert_eq!(parsed.0, 4820);
        assert_eq!(parsed.1, "0x00000000_0x00010A42");
        assert_eq!(parsed.2, "3D");
    }

    #[test]
    fn gpu_collector_samples_without_panic() {
        let mut gpu = GpuCollector::new();
        std::thread::sleep(std::time::Duration::from_millis(120));
        let sample = gpu.sample();
        if let Some(pct) = sample.system_gpu_pct {
            assert!((0.0..=100.0).contains(&pct));
        }
    }
}
