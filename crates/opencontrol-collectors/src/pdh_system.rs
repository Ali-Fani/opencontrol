//! System-wide PDH counters that match what Windows Task Manager reports.
//!
//! * `\PhysicalDisk(_Total)\Disk Read/Write Bytes/sec` — real physical disk traffic
//!   (the per-process `GetProcessIoCounters` sum also counts cached reads, pipes and sockets).
//! * `\Processor Information(_Total)\% Processor Utility` — frequency-scaled CPU load.
//!
//! Every value is `Option`: when PDH or a counter is unavailable the caller falls back to
//! `sysinfo` so telemetry keeps working.

use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW,
    PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

const PDH_CSTATUS_VALID_DATA: u32 = 0x0000_0000;
const PDH_CSTATUS_NEW_DATA: u32 = 0x0000_0001;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PdhSystemSample {
    /// Task-Manager style CPU utilisation, clamped to `0..=100`.
    pub cpu_utility_pct: Option<f32>,
    pub disk_read_bps: Option<u64>,
    pub disk_write_bps: Option<u64>,
}

pub struct SystemPdh {
    query: PDH_HQUERY,
    cpu_utility: Option<PDH_HCOUNTER>,
    disk_read: Option<PDH_HCOUNTER>,
    disk_write: Option<PDH_HCOUNTER>,
    primed: bool,
}

unsafe impl Send for SystemPdh {}

fn add_counter(query: PDH_HQUERY, path: &str) -> Option<PDH_HCOUNTER> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut counter = PDH_HCOUNTER::default();
    let status =
        unsafe { PdhAddEnglishCounterW(query, PCWSTR(wide.as_ptr()), 0, &mut counter) };
    (status == 0 && !counter.is_invalid()).then_some(counter)
}

fn read_double(counter: PDH_HCOUNTER) -> Option<f64> {
    let mut value = PDH_FMT_COUNTERVALUE::default();
    let status =
        unsafe { PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, None, &mut value) };
    if status != 0 {
        return None;
    }
    let cstatus = value.CStatus;
    if cstatus != PDH_CSTATUS_VALID_DATA && cstatus != PDH_CSTATUS_NEW_DATA {
        return None;
    }
    let v = unsafe { value.Anonymous.doubleValue };
    v.is_finite().then_some(v)
}

impl SystemPdh {
    pub fn new() -> Self {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return Self::invalid();
        }
        let cpu_utility = add_counter(query, "\\Processor Information(_Total)\\% Processor Utility");
        let disk_read = add_counter(query, "\\PhysicalDisk(_Total)\\Disk Read Bytes/sec");
        let disk_write = add_counter(query, "\\PhysicalDisk(_Total)\\Disk Write Bytes/sec");
        if cpu_utility.is_none() && disk_read.is_none() && disk_write.is_none() {
            unsafe {
                let _ = PdhCloseQuery(query);
            }
            return Self::invalid();
        }
        // Rate counters need two collections; prime once now.
        let primed = unsafe { PdhCollectQueryData(query) } == 0;
        Self {
            query,
            cpu_utility,
            disk_read,
            disk_write,
            primed,
        }
    }

    fn invalid() -> Self {
        Self {
            query: PDH_HQUERY::default(),
            cpu_utility: None,
            disk_read: None,
            disk_write: None,
            primed: false,
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.query.is_invalid()
    }

    pub fn sample(&mut self) -> PdhSystemSample {
        if !self.is_valid() {
            return PdhSystemSample::default();
        }
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return PdhSystemSample::default();
        }
        if !self.primed {
            self.primed = true;
            return PdhSystemSample::default();
        }
        let to_bps = |v: f64| if v > 0.0 { v.round() as u64 } else { 0 };
        PdhSystemSample {
            cpu_utility_pct: self
                .cpu_utility
                .and_then(read_double)
                .map(|v| (v as f32).clamp(0.0, 100.0)),
            disk_read_bps: self.disk_read.and_then(read_double).map(to_bps),
            disk_write_bps: self.disk_write.and_then(read_double).map(to_bps),
        }
    }
}

impl Default for SystemPdh {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SystemPdh {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
            self.query = PDH_HQUERY::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdh_system_sample_is_bounded() {
        let mut pdh = SystemPdh::new();
        let _ = pdh.sample();
        std::thread::sleep(std::time::Duration::from_millis(250));
        let s = pdh.sample();
        if let Some(cpu) = s.cpu_utility_pct {
            assert!((0.0..=100.0).contains(&cpu));
        }
    }
}
