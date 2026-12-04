use sysinfo::Components;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::PCWSTR;

const PDH_MORE_DATA: u32 = 0x8000_07D2;

#[derive(Debug, Default, Clone, Copy)]
pub struct ThermalSample {
    pub temp_cpu_c: Option<f32>,
}

/// Zero-driver user-mode CPU temperature collector (ACPI Thermal Zone PDH + `sysinfo`).
pub struct ThermalCollector {
    pdh_query: PDH_HQUERY,
    pdh_counter: PDH_HCOUNTER,
    components: Components,
}

unsafe impl Send for ThermalCollector {}

impl ThermalCollector {
    pub fn new() -> Self {
        let mut pdh_query = PDH_HQUERY::default();
        let mut pdh_counter = PDH_HCOUNTER::default();

        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut pdh_query) } == 0 {
            let path: Vec<u16> = "\\Thermal Zone Information(*)\\Temperature\0"
                .encode_utf16()
                .collect();
            if unsafe {
                PdhAddEnglishCounterW(pdh_query, PCWSTR(path.as_ptr()), 0, &mut pdh_counter)
            } == 0
            {
                unsafe {
                    let _ = PdhCollectQueryData(pdh_query);
                }
            } else {
                unsafe {
                    let _ = PdhCloseQuery(pdh_query);
                }
                pdh_query = PDH_HQUERY::default();
                pdh_counter = PDH_HCOUNTER::default();
            }
        }

        Self {
            pdh_query,
            pdh_counter,
            components: Components::new_with_refreshed_list(),
        }
    }

    pub fn sample(&mut self) -> ThermalSample {
        let temp_cpu_c = self
            .read_pdh_cpu_temp()
            .or_else(|| self.read_sysinfo_cpu_temp());
        ThermalSample { temp_cpu_c }
    }

    fn read_pdh_cpu_temp(&self) -> Option<f32> {
        if self.pdh_query.is_invalid() || self.pdh_counter.is_invalid() {
            return None;
        }
        if unsafe { PdhCollectQueryData(self.pdh_query) } != 0 {
            return None;
        }
        let mut buf_size: u32 = 0;
        let mut item_count: u32 = 0;
        let first = unsafe {
            PdhGetFormattedCounterArrayW(
                self.pdh_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                None,
            )
        };
        if first != PDH_MORE_DATA || buf_size == 0 || item_count == 0 {
            return None;
        }
        let mut buf = vec![0u8; buf_size as usize];
        let items_ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if unsafe {
            PdhGetFormattedCounterArrayW(
                self.pdh_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut item_count,
                Some(items_ptr),
            )
        } != 0
        {
            return None;
        }

        let items = unsafe { std::slice::from_raw_parts(items_ptr, item_count as usize) };
        let mut best: Option<f32> = None;
        for item in items {
            if item.FmtValue.CStatus != 0 {
                continue;
            }
            let kelvin = unsafe { item.FmtValue.Anonymous.doubleValue };
            if !kelvin.is_finite() {
                continue;
            }
            let celsius = (kelvin - 273.15) as f32;
            if (5.0..=125.0).contains(&celsius) {
                best = Some(best.map_or(celsius, |b| b.max(celsius)));
            }
        }
        best
    }

    fn read_sysinfo_cpu_temp(&mut self) -> Option<f32> {
        self.components.refresh(true);
        let mut cpu_best: Option<f32> = None;
        let mut any_best: Option<f32> = None;
        for comp in &self.components {
            let Some(t) = comp.temperature() else {
                continue;
            };
            if !(5.0..=125.0).contains(&t) {
                continue;
            }
            any_best = Some(any_best.map_or(t, |b| b.max(t)));
            let label = comp.label().to_ascii_lowercase();
            if label.contains("cpu")
                || label.contains("package")
                || label.contains("core")
                || label.contains("tctl")
            {
                cpu_best = Some(cpu_best.map_or(t, |b| b.max(t)));
            }
        }
        cpu_best.or(any_best)
    }
}

impl Default for ThermalCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ThermalCollector {
    fn drop(&mut self) {
        if !self.pdh_query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.pdh_query);
            }
            self.pdh_query = PDH_HQUERY::default();
            self.pdh_counter = PDH_HCOUNTER::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ThermalCollector;

    #[test]
    fn thermal_collector_samples_without_panic() {
        let mut collector = ThermalCollector::new();
        let sample = collector.sample();
        println!("thermal_sample={sample:?}");
        if let Some(c) = sample.temp_cpu_c {
            assert!((5.0..=125.0).contains(&c));
        }
    }
}
