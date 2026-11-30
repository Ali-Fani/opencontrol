use std::ffi::{CStr, c_void};

use sysinfo::Components;
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::{PCSTR, PCWSTR};

const PDH_MORE_DATA: u32 = 0x8000_07D2;
const NVML_TEMPERATURE_GPU: u32 = 0;

#[derive(Debug, Default, Clone, Copy)]
pub struct ThermalSample {
    pub temp_cpu_c: Option<f32>,
    pub temp_gpu_c: Option<f32>,
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlGetHandleByIndexFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlGetTemperatureFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

struct NvmlReader {
    module: HMODULE,
    shutdown: Option<NvmlShutdownFn>,
    get_handle: Option<NvmlGetHandleByIndexFn>,
    get_temp: Option<NvmlGetTemperatureFn>,
    initialized: bool,
}

unsafe impl Send for NvmlReader {}

impl NvmlReader {
    fn open() -> Self {
        let candidates = [
            "nvml.dll\0",
            "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll\0",
        ];
        let mut module = HMODULE::default();
        for path in candidates {
            let wide: Vec<u16> = path.encode_utf16().collect();
            if let Ok(h) = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
                && !h.is_invalid()
            {
                module = h;
                break;
            }
        }
        if module.is_invalid() {
            return Self {
                module,
                shutdown: None,
                get_handle: None,
                get_temp: None,
                initialized: false,
            };
        }

        let init_fn: Option<NvmlInitFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(CStr::from_bytes_with_nul(b"nvmlInit_v2\0").unwrap().as_ptr() as *const u8),
            )
            .map(|p| std::mem::transmute(p))
        };
        let shutdown: Option<NvmlShutdownFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(CStr::from_bytes_with_nul(b"nvmlShutdown\0").unwrap().as_ptr() as *const u8),
            )
            .map(|p| std::mem::transmute(p))
        };
        let get_handle: Option<NvmlGetHandleByIndexFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"nvmlDeviceGetHandleByIndex_v2\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };
        let get_temp: Option<NvmlGetTemperatureFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"nvmlDeviceGetTemperature\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };

        let initialized = if let Some(init) = init_fn {
            unsafe { init() == 0 }
        } else {
            false
        };

        Self {
            module,
            shutdown,
            get_handle,
            get_temp,
            initialized,
        }
    }

    fn read_gpu_temp(&self) -> Option<f32> {
        if !self.initialized {
            return None;
        }
        let (get_handle, get_temp) = (self.get_handle?, self.get_temp?);
        let mut device: *mut c_void = std::ptr::null_mut();
        if unsafe { get_handle(0, &mut device) } != 0 || device.is_null() {
            return None;
        }
        let mut temp_c: u32 = 0;
        if unsafe { get_temp(device, NVML_TEMPERATURE_GPU, &mut temp_c) } != 0 {
            return None;
        }
        let t = temp_c as f32;
        if (1.0..=130.0).contains(&t) {
            Some(t)
        } else {
            None
        }
    }
}

impl Drop for NvmlReader {
    fn drop(&mut self) {
        if self.initialized
            && let Some(shutdown) = self.shutdown
        {
            unsafe {
                let _ = shutdown();
            }
        }
        if !self.module.is_invalid() {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

/// Zero-driver user-mode CPU & GPU temperature collector.
pub struct ThermalCollector {
    pdh_query: PDH_HQUERY,
    pdh_counter: PDH_HCOUNTER,
    components: Components,
    nvml: NvmlReader,
    adl: AdlReader,
}

type AdlMallocFn = unsafe extern "C" fn(i32) -> *mut c_void;
type Adl2MainControlCreateFn = unsafe extern "C" fn(AdlMallocFn, i32, *mut *mut c_void) -> i32;
type Adl2MainControlDestroyFn = unsafe extern "C" fn(*mut c_void) -> i32;
type Adl2AdapterNumberOfAdaptersGetFn = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type Adl2OverdriveNTemperatureGetFn = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;
type Adl2NewQueryPmLogDataGetFn =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlPmLogDataOutput) -> i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdlPmLogSingleSensor {
    supported: i32,
    value: i32,
}

#[repr(C)]
struct AdlPmLogDataOutput {
    size: i32,
    sensors: [AdlPmLogSingleSensor; 256],
}

unsafe extern "C" fn adl_malloc(size: i32) -> *mut c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let layout = match std::alloc::Layout::from_size_align(size as usize, 16) {
        Ok(l) => l,
        Err(_) => return std::ptr::null_mut(),
    };
    unsafe { std::alloc::alloc_zeroed(layout) as *mut c_void }
}

struct AdlReader {
    module: HMODULE,
    context: *mut c_void,
    destroy: Option<Adl2MainControlDestroyFn>,
    num_adapters: Option<Adl2AdapterNumberOfAdaptersGetFn>,
    odn_temp: Option<Adl2OverdriveNTemperatureGetFn>,
    pmlog_get: Option<Adl2NewQueryPmLogDataGetFn>,
}

unsafe impl Send for AdlReader {}

impl AdlReader {
    fn open() -> Self {
        let wide: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
        let module = match unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) } {
            Ok(h) if !h.is_invalid() => h,
            _ => {
                return Self {
                    module: HMODULE::default(),
                    context: std::ptr::null_mut(),
                    destroy: None,
                    num_adapters: None,
                    odn_temp: None,
                    pmlog_get: None,
                };
            }
        };

        let create: Option<Adl2MainControlCreateFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"ADL2_Main_Control_Create\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };
        let destroy: Option<Adl2MainControlDestroyFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"ADL2_Main_Control_Destroy\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };
        let num_adapters: Option<Adl2AdapterNumberOfAdaptersGetFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"ADL2_Adapter_NumberOfAdapters_Get\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };
        let odn_temp: Option<Adl2OverdriveNTemperatureGetFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"ADL2_OverdriveN_Temperature_Get\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };
        let pmlog_get: Option<Adl2NewQueryPmLogDataGetFn> = unsafe {
            GetProcAddress(
                module,
                PCSTR(
                    CStr::from_bytes_with_nul(b"ADL2_New_QueryPMLogData_Get\0")
                        .unwrap()
                        .as_ptr() as *const u8,
                ),
            )
            .map(|p| std::mem::transmute(p))
        };

        let mut context: *mut c_void = std::ptr::null_mut();
        if let Some(create_fn) = create {
            let status = unsafe { create_fn(adl_malloc, 1, &mut context) };
            if status != 0 {
                context = std::ptr::null_mut();
            }
        }

        Self {
            module,
            context,
            destroy,
            num_adapters,
            odn_temp,
            pmlog_get,
        }
    }

    fn read_gpu_temp(&self) -> Option<f32> {
        if self.context.is_null() {
            return None;
        }
        let num_fn = self.num_adapters?;
        let mut count: i32 = 0;
        if unsafe { num_fn(self.context, &mut count) } != 0 || count <= 0 {
            return None;
        }

        for idx in 0..count.min(16) {
            if let Some(pm_fn) = self.pmlog_get {
                let mut out = AdlPmLogDataOutput {
                    size: std::mem::size_of::<AdlPmLogDataOutput>() as i32,
                    sensors: [AdlPmLogSingleSensor::default(); 256],
                };
                if unsafe { pm_fn(self.context, idx, &mut out) } == 0 {
                    // Sensor 1 = PMLOG_TEMPERATURE_EDGE, Sensor 2 = PMLOG_TEMPERATURE_HOTSPOT
                    for sensor_idx in [1usize, 2usize] {
                        let s = out.sensors[sensor_idx];
                        if s.supported != 0 && (1..=130).contains(&s.value) {
                            return Some(s.value as f32);
                        }
                    }
                }
            }
            if let Some(odn_fn) = self.odn_temp {
                let mut millideg: i32 = 0;
                if unsafe { odn_fn(self.context, idx, 1, &mut millideg) } == 0 {
                    let c = (millideg as f32) / 1000.0;
                    if (1.0..=130.0).contains(&c) {
                        return Some(c);
                    }
                }
            }
        }
        None
    }
}

impl Drop for AdlReader {
    fn drop(&mut self) {
        if !self.context.is_null()
            && let Some(destroy_fn) = self.destroy
        {
            unsafe {
                let _ = destroy_fn(self.context);
            }
        }
        if !self.module.is_invalid() {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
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
            nvml: NvmlReader::open(),
            adl: AdlReader::open(),
        }
    }

    pub fn sample(&mut self) -> ThermalSample {
        let temp_cpu_c = self.read_pdh_cpu_temp().or_else(|| self.read_sysinfo_cpu_temp());
        let temp_gpu_c = self.nvml.read_gpu_temp().or_else(|| self.adl.read_gpu_temp());
        ThermalSample {
            temp_cpu_c,
            temp_gpu_c,
        }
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
        if let Some(g) = sample.temp_gpu_c {
            assert!((1.0..=130.0).contains(&g));
        }
    }
}
