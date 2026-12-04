use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_void};
use std::mem::size_of;

use windows::Win32::Foundation::{FreeLibrary, HMODULE, LUID};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, PCWSTR};

/// Normalized telemetry returned by a vendor GPU sensor backend (NVML, ADL, IGCL).
#[derive(Debug, Clone, Default)]
pub struct VendorGpuTelemetry {
    pub vendor: String,
    pub name: String,
    pub luid: Option<String>,
    pub temp_c: Option<f32>,
    pub temp_hotspot_c: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub clock_core_mhz: Option<u32>,
    pub clock_mem_mhz: Option<u32>,
    pub fan_speed_pct: Option<f32>,
    pub fan_rpm: Option<u32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    pub utilization_pct: Option<f32>,
}

/// Pluggable vendor GPU hardware sensor reader.
pub trait GpuSensorBackend: Send {
    fn name(&self) -> &'static str;
    fn poll(&mut self) -> Vec<VendorGpuTelemetry>;
}

/// Returns all vendor GPU sensor backends available on the current system.
pub fn default_vendor_backends() -> Vec<Box<dyn GpuSensorBackend>> {
    let mut backends: Vec<Box<dyn GpuSensorBackend>> = Vec::new();
    if let Some(nvml) = NvmlBackend::open() {
        backends.push(Box::new(nvml));
    }
    if let Some(adl) = AdlBackend::open() {
        backends.push(Box::new(adl));
    }
    if let Some(igcl) = IgclBackend::open() {
        backends.push(Box::new(igcl));
    }
    backends
}

/// RAII wrapper around a dynamically loaded Win32 DLL module (`HMODULE`).
struct LoadedLibrary {
    module: HMODULE,
}

unsafe impl Send for LoadedLibrary {}

impl LoadedLibrary {
    fn load_first(candidates: &[&str]) -> Option<Self> {
        for path in candidates {
            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            if let Ok(h) = unsafe { LoadLibraryW(PCWSTR(wide.as_ptr())) }
                && !h.is_invalid()
            {
                return Some(Self { module: h });
            }
        }
        None
    }

    /// Resolves an exported symbol to a typed C function pointer.
    ///
    /// # Safety
    /// Caller must ensure `T` matches the exact C ABI signature of `symbol`.
    unsafe fn get_proc<T: Copy>(&self, symbol: &CStr) -> Option<T> {
        debug_assert_eq!(size_of::<T>(), size_of::<usize>());
        let proc_addr =
            unsafe { GetProcAddress(self.module, PCSTR(symbol.as_ptr() as *const u8)) }?;
        Some(unsafe { std::mem::transmute_copy(&proc_addr) })
    }
}

impl Drop for LoadedLibrary {
    fn drop(&mut self) {
        if !self.module.is_invalid() {
            unsafe {
                let _ = FreeLibrary(self.module);
            }
            self.module = HMODULE::default();
        }
    }
}

fn c_bytes_to_string(buf: &[u8]) -> String {
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).trim().to_string()
}

fn format_luid(luid: LUID) -> String {
    format!("0x{:08X}_0x{:08X}", luid.HighPart as u32, luid.LowPart)
}

// ============================================================================
// NVIDIA NVML Backend
// ============================================================================

const NVML_TEMPERATURE_GPU: u32 = 0;
const NVML_CLOCK_GRAPHICS: u32 = 0;
const NVML_CLOCK_MEM: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlMemory {
    total: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

type NvmlInitFn = unsafe extern "C" fn() -> i32;
type NvmlShutdownFn = unsafe extern "C" fn() -> i32;
type NvmlDeviceGetCountFn = unsafe extern "C" fn(*mut u32) -> i32;
type NvmlDeviceGetHandleByIndexFn = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlDeviceGetNameFn = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
type NvmlDeviceGetTemperatureFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlDeviceGetPowerUsageFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlDeviceGetEnforcedPowerLimitFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlDeviceGetClockInfoFn = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlDeviceGetFanSpeedFn = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlDeviceGetMemoryInfoFn = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
type NvmlDeviceGetUtilizationRatesFn =
    unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;

/// NVIDIA Management Library (`nvml.dll`) dynamic user-mode GPU sensor reader.
pub struct NvmlBackend {
    _library: LoadedLibrary,
    shutdown: Option<NvmlShutdownFn>,
    get_count: NvmlDeviceGetCountFn,
    get_handle: NvmlDeviceGetHandleByIndexFn,
    get_name: Option<NvmlDeviceGetNameFn>,
    get_temp: Option<NvmlDeviceGetTemperatureFn>,
    get_power: Option<NvmlDeviceGetPowerUsageFn>,
    get_power_limit: Option<NvmlDeviceGetEnforcedPowerLimitFn>,
    get_clock: Option<NvmlDeviceGetClockInfoFn>,
    get_fan: Option<NvmlDeviceGetFanSpeedFn>,
    get_memory: Option<NvmlDeviceGetMemoryInfoFn>,
    get_utilization: Option<NvmlDeviceGetUtilizationRatesFn>,
    initialized: bool,
}

unsafe impl Send for NvmlBackend {}

impl NvmlBackend {
    pub fn open() -> Option<Self> {
        let library = LoadedLibrary::load_first(&[
            "nvml.dll",
            r"C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll",
        ])?;

        unsafe {
            let init: NvmlInitFn = library.get_proc(c"nvmlInit_v2")?;
            let get_count: NvmlDeviceGetCountFn = library.get_proc(c"nvmlDeviceGetCount_v2")?;
            let get_handle: NvmlDeviceGetHandleByIndexFn =
                library.get_proc(c"nvmlDeviceGetHandleByIndex_v2")?;
            let shutdown: Option<NvmlShutdownFn> = library.get_proc(c"nvmlShutdown");

            if init() != 0 {
                return None;
            }

            Some(Self {
                get_name: library.get_proc(c"nvmlDeviceGetName"),
                get_temp: library.get_proc(c"nvmlDeviceGetTemperature"),
                get_power: library.get_proc(c"nvmlDeviceGetPowerUsage"),
                get_power_limit: library.get_proc(c"nvmlDeviceGetEnforcedPowerLimit"),
                get_clock: library.get_proc(c"nvmlDeviceGetClockInfo"),
                get_fan: library.get_proc(c"nvmlDeviceGetFanSpeed"),
                get_memory: library.get_proc(c"nvmlDeviceGetMemoryInfo"),
                get_utilization: library.get_proc(c"nvmlDeviceGetUtilizationRates"),
                _library: library,
                shutdown,
                get_count,
                get_handle,
                initialized: true,
            })
        }
    }

    fn poll_device(&self, dev: *mut c_void) -> VendorGpuTelemetry {
        let mut name_buf = [0u8; 96];
        let name = self
            .get_name
            .and_then(|f| {
                (unsafe { f(dev, name_buf.as_mut_ptr(), name_buf.len() as u32) } == 0)
                    .then(|| c_bytes_to_string(&name_buf))
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "NVIDIA GPU".to_string());

        let temp_c = self.get_temp.and_then(|f| {
            let mut v = 0u32;
            (unsafe { f(dev, NVML_TEMPERATURE_GPU, &mut v) } == 0
                && (1..=130).contains(&v))
            .then_some(v as f32)
        });

        let power_w = self.get_power.and_then(|f| {
            let mut mw = 0u32;
            if unsafe { f(dev, &mut mw) } == 0 {
                let w = mw as f32 / 1000.0;
                (0.0..=2000.0).contains(&w).then_some(w)
            } else {
                None
            }
        });

        let power_limit_w = self.get_power_limit.and_then(|f| {
            let mut mw = 0u32;
            if unsafe { f(dev, &mut mw) } == 0 {
                let w = mw as f32 / 1000.0;
                (1.0..=2000.0).contains(&w).then_some(w)
            } else {
                None
            }
        });

        let read_clock = |clock_type: u32| -> Option<u32> {
            self.get_clock.and_then(|f| {
                let mut mhz = 0u32;
                (unsafe { f(dev, clock_type, &mut mhz) } == 0 && mhz > 0).then_some(mhz)
            })
        };

        let fan_speed_pct = self.get_fan.and_then(|f| {
            let mut pct = 0u32;
            (unsafe { f(dev, &mut pct) } == 0 && pct <= 100).then_some(pct as f32)
        });

        let (vram_used_bytes, vram_total_bytes) = self
            .get_memory
            .and_then(|f| {
                let mut mem = NvmlMemory::default();
                (unsafe { f(dev, &mut mem) } == 0 && mem.total > 0)
                    .then_some((Some(mem.used), Some(mem.total)))
            })
            .unwrap_or((None, None));

        let utilization_pct = self.get_utilization.and_then(|f| {
            let mut util = NvmlUtilization::default();
            (unsafe { f(dev, &mut util) } == 0 && util.gpu <= 100).then_some(util.gpu as f32)
        });

        VendorGpuTelemetry {
            vendor: "nvidia".to_string(),
            name,
            luid: None,
            temp_c,
            temp_hotspot_c: None,
            power_w,
            power_limit_w,
            clock_core_mhz: read_clock(NVML_CLOCK_GRAPHICS),
            clock_mem_mhz: read_clock(NVML_CLOCK_MEM),
            fan_speed_pct,
            fan_rpm: None,
            vram_used_bytes,
            vram_total_bytes,
            utilization_pct,
        }
    }
}

impl GpuSensorBackend for NvmlBackend {
    fn name(&self) -> &'static str {
        "nvml"
    }

    fn poll(&mut self) -> Vec<VendorGpuTelemetry> {
        if !self.initialized {
            return Vec::new();
        }
        let mut count = 0u32;
        if unsafe { (self.get_count)(&mut count) } != 0 || count == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(count.min(16) as usize);
        for idx in 0..count.min(16) {
            let mut dev: *mut c_void = std::ptr::null_mut();
            if unsafe { (self.get_handle)(idx, &mut dev) } == 0 && !dev.is_null() {
                out.push(self.poll_device(dev));
            }
        }
        out
    }
}

impl Drop for NvmlBackend {
    fn drop(&mut self) {
        if self.initialized
            && let Some(shutdown) = self.shutdown
        {
            unsafe {
                let _ = shutdown();
            }
            self.initialized = false;
        }
    }
}

// ============================================================================
// AMD ADL Backend
// ============================================================================

const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_TEMPERATURE_EDGE: usize = 1;
const ADL_PMLOG_TEMPERATURE_HOTSPOT: usize = 2;
const ADL_PMLOG_GFXCLK: usize = 3;
const ADL_PMLOG_MEMCLK: usize = 4;
const ADL_PMLOG_FAN_RPM: usize = 9;
const ADL_PMLOG_FAN_PERCENTAGE: usize = 10;
const ADL_PMLOG_ASIC_POWER: usize = 22;
const ADL_PMLOG_BOARD_POWER: usize = 27;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlAdapterInfo {
    size: i32,
    adapter_index: i32,
    str_udid: [u8; ADL_MAX_PATH],
    bus_number: i32,
    device_number: i32,
    function_number: i32,
    vendor_id: i32,
    str_adapter_name: [u8; ADL_MAX_PATH],
    str_display_name: [u8; ADL_MAX_PATH],
    present: i32,
    exist: i32,
    str_driver_path: [u8; ADL_MAX_PATH],
    str_driver_path_ext: [u8; ADL_MAX_PATH],
    str_pnp_string: [u8; ADL_MAX_PATH],
    os_display_index: i32,
}

impl Default for AdlAdapterInfo {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as i32,
            adapter_index: 0,
            str_udid: [0; ADL_MAX_PATH],
            bus_number: 0,
            device_number: 0,
            function_number: 0,
            vendor_id: 0,
            str_adapter_name: [0; ADL_MAX_PATH],
            str_display_name: [0; ADL_MAX_PATH],
            present: 0,
            exist: 0,
            str_driver_path: [0; ADL_MAX_PATH],
            str_driver_path_ext: [0; ADL_MAX_PATH],
            str_pnp_string: [0; ADL_MAX_PATH],
            os_display_index: 0,
        }
    }
}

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

type AdlMallocFn = unsafe extern "C" fn(i32) -> *mut c_void;
type Adl2MainControlCreateFn = unsafe extern "C" fn(AdlMallocFn, i32, *mut *mut c_void) -> i32;
type Adl2MainControlDestroyFn = unsafe extern "C" fn(*mut c_void) -> i32;
type Adl2AdapterNumberOfAdaptersGetFn = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type Adl2AdapterAdapterInfoGetFn =
    unsafe extern "C" fn(*mut c_void, *mut AdlAdapterInfo, i32) -> i32;
type Adl2NewQueryPmLogDataGetFn =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlPmLogDataOutput) -> i32;
type Adl2OverdriveNTemperatureGetFn = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;

unsafe extern "C" fn adl_malloc(size: i32) -> *mut c_void {
    if size <= 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = std::alloc::Layout::from_size_align(size as usize, 16) else {
        return std::ptr::null_mut();
    };
    unsafe { std::alloc::alloc_zeroed(layout) as *mut c_void }
}

/// AMD Display Library (`atiadlxx.dll`) dynamic user-mode GPU sensor reader.
pub struct AdlBackend {
    _library: LoadedLibrary,
    context: *mut c_void,
    destroy: Option<Adl2MainControlDestroyFn>,
    num_adapters: Adl2AdapterNumberOfAdaptersGetFn,
    adapter_info: Option<Adl2AdapterAdapterInfoGetFn>,
    pmlog_get: Option<Adl2NewQueryPmLogDataGetFn>,
    odn_temp: Option<Adl2OverdriveNTemperatureGetFn>,
}

unsafe impl Send for AdlBackend {}

impl AdlBackend {
    pub fn open() -> Option<Self> {
        let library = LoadedLibrary::load_first(&["atiadlxx.dll"])?;
        unsafe {
            let create: Adl2MainControlCreateFn = library.get_proc(c"ADL2_Main_Control_Create")?;
            let destroy: Option<Adl2MainControlDestroyFn> =
                library.get_proc(c"ADL2_Main_Control_Destroy");
            let num_adapters: Adl2AdapterNumberOfAdaptersGetFn =
                library.get_proc(c"ADL2_Adapter_NumberOfAdapters_Get")?;
            let adapter_info: Option<Adl2AdapterAdapterInfoGetFn> =
                library.get_proc(c"ADL2_Adapter_AdapterInfo_Get");
            let pmlog_get: Option<Adl2NewQueryPmLogDataGetFn> =
                library.get_proc(c"ADL2_New_QueryPMLogData_Get");
            let odn_temp: Option<Adl2OverdriveNTemperatureGetFn> =
                library.get_proc(c"ADL2_OverdriveN_Temperature_Get");

            let mut context: *mut c_void = std::ptr::null_mut();
            if create(adl_malloc, 1, &mut context) != 0 || context.is_null() {
                return None;
            }

            Some(Self {
                _library: library,
                context,
                destroy,
                num_adapters,
                adapter_info,
                pmlog_get,
                odn_temp,
            })
        }
    }

    fn physical_adapters(&self) -> Vec<(i32, String)> {
        let mut count: i32 = 0;
        if unsafe { (self.num_adapters)(self.context, &mut count) } != 0 || count <= 0 {
            return Vec::new();
        }
        let capped = count.min(64) as usize;

        if let Some(info_fn) = self.adapter_info {
            let mut infos = vec![AdlAdapterInfo::default(); capped];
            let bytes = (capped * size_of::<AdlAdapterInfo>()) as i32;
            if unsafe { info_fn(self.context, infos.as_mut_ptr(), bytes) } == 0 {
                let mut seen: HashSet<(i32, i32, String)> = HashSet::new();
                let mut unique = Vec::new();
                for info in &infos {
                    if info.vendor_id != 0 && info.vendor_id != 0x1002 && info.vendor_id != 1002 {
                        continue;
                    }
                    let name = c_bytes_to_string(&info.str_adapter_name);
                    let display_name = if name.is_empty() {
                        "AMD Radeon GPU".to_string()
                    } else {
                        name
                    };
                    let key = (info.bus_number, info.device_number, display_name.clone());
                    if seen.insert(key) {
                        unique.push((info.adapter_index, display_name));
                    }
                }
                if !unique.is_empty() {
                    return unique;
                }
            }
        }

        vec![(0, "AMD Radeon GPU".to_string())]
    }

    fn poll_adapter(&self, adapter_index: i32, name: String) -> Option<VendorGpuTelemetry> {
        let mut telemetry = VendorGpuTelemetry {
            vendor: "amd".to_string(),
            name,
            ..Default::default()
        };

        if let Some(pm_fn) = self.pmlog_get {
            let mut out = AdlPmLogDataOutput {
                size: size_of::<AdlPmLogDataOutput>() as i32,
                sensors: [AdlPmLogSingleSensor::default(); 256],
            };
            if unsafe { pm_fn(self.context, adapter_index, &mut out) } == 0 {
                let read_sensor = |idx: usize| -> Option<i32> {
                    let s = out.sensors.get(idx)?;
                    (s.supported != 0).then_some(s.value)
                };

                telemetry.temp_c = read_sensor(ADL_PMLOG_TEMPERATURE_EDGE)
                    .filter(|v| (1..=130).contains(v))
                    .map(|v| v as f32);
                telemetry.temp_hotspot_c = read_sensor(ADL_PMLOG_TEMPERATURE_HOTSPOT)
                    .filter(|v| (1..=140).contains(v))
                    .map(|v| v as f32);
                telemetry.clock_core_mhz = read_sensor(ADL_PMLOG_GFXCLK)
                    .filter(|&v| v > 0)
                    .map(|v| v as u32);
                telemetry.clock_mem_mhz = read_sensor(ADL_PMLOG_MEMCLK)
                    .filter(|&v| v > 0)
                    .map(|v| v as u32);
                telemetry.fan_rpm = read_sensor(ADL_PMLOG_FAN_RPM)
                    .filter(|v| (0..=20_000).contains(v))
                    .map(|v| v as u32);
                telemetry.fan_speed_pct = read_sensor(ADL_PMLOG_FAN_PERCENTAGE)
                    .filter(|v| (0..=100).contains(v))
                    .map(|v| v as f32);
                telemetry.power_w = read_sensor(ADL_PMLOG_BOARD_POWER)
                    .or_else(|| read_sensor(ADL_PMLOG_ASIC_POWER))
                    .filter(|v| (0..=2000).contains(v))
                    .map(|v| v as f32);
            }
        }

        if telemetry.temp_c.is_none()
            && let Some(odn_fn) = self.odn_temp
        {
            let mut millideg: i32 = 0;
            if unsafe { odn_fn(self.context, adapter_index, 1, &mut millideg) } == 0 {
                let c = (millideg as f32) / 1000.0;
                if (1.0..=130.0).contains(&c) {
                    telemetry.temp_c = Some(c);
                }
            }
        }

        let has_any = telemetry.temp_c.is_some()
            || telemetry.temp_hotspot_c.is_some()
            || telemetry.power_w.is_some()
            || telemetry.clock_core_mhz.is_some()
            || telemetry.clock_mem_mhz.is_some()
            || telemetry.fan_speed_pct.is_some()
            || telemetry.fan_rpm.is_some();

        has_any.then_some(telemetry)
    }
}

impl GpuSensorBackend for AdlBackend {
    fn name(&self) -> &'static str {
        "adl"
    }

    fn poll(&mut self) -> Vec<VendorGpuTelemetry> {
        if self.context.is_null() {
            return Vec::new();
        }
        self.physical_adapters()
            .into_iter()
            .filter_map(|(idx, name)| self.poll_adapter(idx, name))
            .collect()
    }
}

impl Drop for AdlBackend {
    fn drop(&mut self) {
        if !self.context.is_null()
            && let Some(destroy_fn) = self.destroy
        {
            unsafe {
                let _ = destroy_fn(self.context);
            }
            self.context = std::ptr::null_mut();
        }
    }
}

// ============================================================================
// Intel IGCL Backend
// ============================================================================

const CTL_MAX_DEVICE_NAME_LEN: usize = 100;
const CTL_DEVICE_TYPE_GRAPHICS: u32 = 1;
const CTL_FAN_SPEED_UNITS_RPM: i32 = 0;
const CTL_FAN_SPEED_UNITS_PERCENT: i32 = 1;
const CTL_FREQ_DOMAIN_GPU: i32 = 0;
const CTL_FREQ_DOMAIN_MEMORY: i32 = 1;

#[repr(C)]
#[derive(Default)]
struct CtlInitArgs {
    size: u32,
    version: u8,
    app_version: u32,
    flags: u32,
    supported_version: u32,
    application_uid: [u8; 16],
}

#[repr(C)]
struct CtlDeviceAdapterPropertiesV0 {
    size: u32,
    version: u8,
    p_device_id: *mut c_void,
    device_id_size: u32,
    device_type: u32,
    supported_subfunction_flags: u32,
    driver_version: u64,
    firmware_version: [u64; 3],
    pci_vendor_id: u32,
    pci_device_id: u32,
    rev_id: u32,
    num_eus_per_sub_slice: u32,
    num_sub_slices_per_slice: u32,
    num_slices: u32,
    name: [u8; CTL_MAX_DEVICE_NAME_LEN],
    graphics_adapter_properties: u32,
}

impl Default for CtlDeviceAdapterPropertiesV0 {
    fn default() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            version: 0,
            p_device_id: std::ptr::null_mut(),
            device_id_size: 0,
            device_type: 0,
            supported_subfunction_flags: 0,
            driver_version: 0,
            firmware_version: [0; 3],
            pci_vendor_id: 0,
            pci_device_id: 0,
            rev_id: 0,
            num_eus_per_sub_slice: 0,
            num_sub_slices_per_slice: 0,
            num_slices: 0,
            name: [0; CTL_MAX_DEVICE_NAME_LEN],
            graphics_adapter_properties: 0,
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct CtlFreqProperties {
    size: u32,
    version: u8,
    domain_type: i32,
    can_control: u8,
    min: f64,
    max: f64,
}

#[repr(C)]
#[derive(Default)]
struct CtlFreqState {
    size: u32,
    version: u8,
    current_voltage: f64,
    request: f64,
    tdp: f64,
    efficient: f64,
    actual: f64,
    throttle_reasons: u64,
}

#[repr(C)]
#[derive(Default)]
struct CtlPowerEnergyCounter {
    size: u32,
    version: u8,
    energy: u64,
    timestamp: u64,
}

type CtlInitFn = unsafe extern "C" fn(*mut CtlInitArgs, *mut *mut c_void) -> i32;
type CtlCloseFn = unsafe extern "C" fn(*mut c_void) -> i32;
type CtlEnumerateDevicesFn =
    unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type CtlGetDevicePropertiesFn =
    unsafe extern "C" fn(*mut c_void, *mut CtlDeviceAdapterPropertiesV0) -> i32;
type CtlEnumSubHandlesFn = unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
type CtlTemperatureGetStateFn = unsafe extern "C" fn(*mut c_void, *mut f64) -> i32;
type CtlFrequencyGetPropertiesFn =
    unsafe extern "C" fn(*mut c_void, *mut CtlFreqProperties) -> i32;
type CtlFrequencyGetStateFn = unsafe extern "C" fn(*mut c_void, *mut CtlFreqState) -> i32;
type CtlFanGetStateFn = unsafe extern "C" fn(*mut c_void, i32, *mut i32) -> i32;
type CtlPowerGetEnergyCounterFn =
    unsafe extern "C" fn(*mut c_void, *mut CtlPowerEnergyCounter) -> i32;

/// Intel Graphics Control Library (`ControlLib.dll`) dynamic user-mode GPU sensor reader.
pub struct IgclBackend {
    _library: LoadedLibrary,
    api_handle: *mut c_void,
    close: CtlCloseFn,
    enumerate_devices: CtlEnumerateDevicesFn,
    get_device_properties: CtlGetDevicePropertiesFn,
    enum_temp_sensors: Option<CtlEnumSubHandlesFn>,
    temp_get_state: Option<CtlTemperatureGetStateFn>,
    enum_freq_domains: Option<CtlEnumSubHandlesFn>,
    freq_get_properties: Option<CtlFrequencyGetPropertiesFn>,
    freq_get_state: Option<CtlFrequencyGetStateFn>,
    enum_fans: Option<CtlEnumSubHandlesFn>,
    fan_get_state: Option<CtlFanGetStateFn>,
    enum_power_domains: Option<CtlEnumSubHandlesFn>,
    power_get_energy: Option<CtlPowerGetEnergyCounterFn>,
    prev_energy: HashMap<(usize, usize), (u64, u64)>,
}

unsafe impl Send for IgclBackend {}

impl IgclBackend {
    pub fn open() -> Option<Self> {
        let library = LoadedLibrary::load_first(&["ControlLib.dll"])?;
        unsafe {
            let init: CtlInitFn = library.get_proc(c"ctlInit")?;
            let close: CtlCloseFn = library.get_proc(c"ctlClose")?;
            let enumerate_devices: CtlEnumerateDevicesFn =
                library.get_proc(c"ctlEnumerateDevices")?;
            let get_device_properties: CtlGetDevicePropertiesFn =
                library.get_proc(c"ctlGetDeviceProperties")?;

            let mut init_args = CtlInitArgs {
                size: size_of::<CtlInitArgs>() as u32,
                version: 0,
                app_version: 1 << 16,
                flags: 0,
                supported_version: 0,
                application_uid: [0; 16],
            };
            let mut api_handle: *mut c_void = std::ptr::null_mut();
            if init(&mut init_args, &mut api_handle) != 0 || api_handle.is_null() {
                return None;
            }

            Some(Self {
                enum_temp_sensors: library.get_proc(c"ctlEnumTemperatureSensors"),
                temp_get_state: library.get_proc(c"ctlTemperatureGetState"),
                enum_freq_domains: library.get_proc(c"ctlEnumFrequencyDomains"),
                freq_get_properties: library.get_proc(c"ctlFrequencyGetProperties"),
                freq_get_state: library.get_proc(c"ctlFrequencyGetState"),
                enum_fans: library.get_proc(c"ctlEnumFans"),
                fan_get_state: library.get_proc(c"ctlFanGetState"),
                enum_power_domains: library.get_proc(c"ctlEnumPowerDomains"),
                power_get_energy: library.get_proc(c"ctlPowerGetEnergyCounter"),
                _library: library,
                api_handle,
                close,
                enumerate_devices,
                get_device_properties,
                prev_energy: HashMap::new(),
            })
        }
    }

    fn enum_handles(
        enum_fn: CtlEnumSubHandlesFn,
        parent: *mut c_void,
    ) -> Vec<*mut c_void> {
        let mut count = 0u32;
        if unsafe { enum_fn(parent, &mut count, std::ptr::null_mut()) } != 0 || count == 0 {
            return Vec::new();
        }
        let mut handles = vec![std::ptr::null_mut(); count.min(64) as usize];
        let mut actual = handles.len() as u32;
        if unsafe { enum_fn(parent, &mut actual, handles.as_mut_ptr()) } != 0 {
            return Vec::new();
        }
        handles.truncate(actual as usize);
        handles.into_iter().filter(|h| !h.is_null()).collect()
    }

    fn poll_device(
        &mut self,
        dev_idx: usize,
        device: *mut c_void,
    ) -> Option<VendorGpuTelemetry> {
        let mut luid = LUID::default();
        let mut props = CtlDeviceAdapterPropertiesV0 {
            p_device_id: (&mut luid as *mut LUID) as *mut c_void,
            device_id_size: size_of::<LUID>() as u32,
            ..Default::default()
        };
        if unsafe { (self.get_device_properties)(device, &mut props) } != 0 {
            return None;
        }
        if props.device_type != 0 && props.device_type != CTL_DEVICE_TYPE_GRAPHICS {
            return None;
        }
        if props.pci_vendor_id != 0 && props.pci_vendor_id != 0x8086 {
            return None;
        }

        let name = {
            let s = c_bytes_to_string(&props.name);
            if s.is_empty() {
                "Intel GPU".to_string()
            } else {
                s
            }
        };
        let luid_str = (luid.LowPart != 0 || luid.HighPart != 0).then(|| format_luid(luid));

        let temp_c = self.read_max_temp(device);
        let (clock_core_mhz, clock_mem_mhz) = self.read_clocks(device);
        let (fan_rpm, fan_speed_pct) = self.read_fans(device);
        let power_w = self.read_power_w(dev_idx, device);

        Some(VendorGpuTelemetry {
            vendor: "intel".to_string(),
            name,
            luid: luid_str,
            temp_c,
            temp_hotspot_c: None,
            power_w,
            power_limit_w: None,
            clock_core_mhz,
            clock_mem_mhz,
            fan_speed_pct,
            fan_rpm,
            vram_used_bytes: None,
            vram_total_bytes: None,
            utilization_pct: None,
        })
    }

    fn read_max_temp(&self, device: *mut c_void) -> Option<f32> {
        let (enum_fn, get_fn) = (self.enum_temp_sensors?, self.temp_get_state?);
        let mut best: Option<f32> = None;
        for sensor in Self::enum_handles(enum_fn, device) {
            let mut val: f64 = 0.0;
            if unsafe { get_fn(sensor, &mut val) } == 0 && val.is_finite() {
                let c = val as f32;
                if (1.0..=130.0).contains(&c) {
                    best = Some(best.map_or(c, |b| b.max(c)));
                }
            }
        }
        best
    }

    fn read_clocks(&self, device: *mut c_void) -> (Option<u32>, Option<u32>) {
        let (Some(enum_fn), Some(get_state)) = (self.enum_freq_domains, self.freq_get_state) else {
            return (None, None);
        };
        let mut core_mhz: Option<u32> = None;
        let mut mem_mhz: Option<u32> = None;

        for (idx, domain) in Self::enum_handles(enum_fn, device).into_iter().enumerate() {
            let mut state = CtlFreqState {
                size: size_of::<CtlFreqState>() as u32,
                version: 0,
                ..Default::default()
            };
            if unsafe { get_state(domain, &mut state) } != 0 || !state.actual.is_finite() {
                continue;
            }
            let mhz = state.actual.round();
            if mhz <= 0.0 || mhz > 20_000.0 {
                continue;
            }
            let mhz_u32 = mhz as u32;

            let domain_type = self
                .freq_get_properties
                .and_then(|get_props| {
                    let mut fp = CtlFreqProperties {
                        size: size_of::<CtlFreqProperties>() as u32,
                        version: 0,
                        ..Default::default()
                    };
                    (unsafe { get_props(domain, &mut fp) } == 0).then_some(fp.domain_type)
                })
                .unwrap_or(if idx == 0 {
                    CTL_FREQ_DOMAIN_GPU
                } else {
                    -1
                });

            match domain_type {
                CTL_FREQ_DOMAIN_GPU => {
                    core_mhz = Some(core_mhz.map_or(mhz_u32, |c| c.max(mhz_u32)));
                }
                CTL_FREQ_DOMAIN_MEMORY => {
                    mem_mhz = Some(mem_mhz.map_or(mhz_u32, |m| m.max(mhz_u32)));
                }
                _ => {}
            }
        }
        (core_mhz, mem_mhz)
    }

    fn read_fans(&self, device: *mut c_void) -> (Option<u32>, Option<f32>) {
        let (Some(enum_fn), Some(get_state)) = (self.enum_fans, self.fan_get_state) else {
            return (None, None);
        };
        let mut max_rpm: Option<u32> = None;
        let mut max_pct: Option<f32> = None;
        for fan in Self::enum_handles(enum_fn, device) {
            let mut rpm: i32 = -1;
            if unsafe { get_state(fan, CTL_FAN_SPEED_UNITS_RPM, &mut rpm) } == 0
                && (0..=20_000).contains(&rpm)
            {
                let rpm_u = rpm as u32;
                max_rpm = Some(max_rpm.map_or(rpm_u, |r| r.max(rpm_u)));
            }
            let mut pct: i32 = -1;
            if unsafe { get_state(fan, CTL_FAN_SPEED_UNITS_PERCENT, &mut pct) } == 0
                && (0..=100).contains(&pct)
            {
                let pct_f = pct as f32;
                max_pct = Some(max_pct.map_or(pct_f, |p| p.max(pct_f)));
            }
        }
        (max_rpm, max_pct)
    }

    fn read_power_w(&mut self, dev_idx: usize, device: *mut c_void) -> Option<f32> {
        let (enum_fn, get_energy) = (self.enum_power_domains?, self.power_get_energy?);
        let mut total_w: f32 = 0.0;
        let mut any_w = false;

        for (dom_idx, domain) in Self::enum_handles(enum_fn, device).into_iter().enumerate() {
            let mut counter = CtlPowerEnergyCounter {
                size: size_of::<CtlPowerEnergyCounter>() as u32,
                version: 0,
                energy: 0,
                timestamp: 0,
            };
            if unsafe { get_energy(domain, &mut counter) } != 0 {
                continue;
            }
            let key = (dev_idx, dom_idx);
            if let Some((prev_energy, prev_ts)) = self.prev_energy.get(&key).copied()
                && let Some(watts) =
                    igcl_energy_delta_watts(prev_energy, prev_ts, counter.energy, counter.timestamp)
            {
                // Domain 0 is typically the package/total GPU power domain in IGCL.
                if dom_idx == 0 {
                    self.prev_energy
                        .insert(key, (counter.energy, counter.timestamp));
                    return Some(watts);
                }
                total_w += watts;
                any_w = true;
            }
            self.prev_energy
                .insert(key, (counter.energy, counter.timestamp));
        }

        any_w.then_some(total_w)
    }
}

impl GpuSensorBackend for IgclBackend {
    fn name(&self) -> &'static str {
        "igcl"
    }

    fn poll(&mut self) -> Vec<VendorGpuTelemetry> {
        if self.api_handle.is_null() {
            return Vec::new();
        }
        let devices = Self::enum_handles(self.enumerate_devices, self.api_handle);
        devices
            .into_iter()
            .enumerate()
            .filter_map(|(idx, dev)| self.poll_device(idx, dev))
            .collect()
    }
}

impl Drop for IgclBackend {
    fn drop(&mut self) {
        if !self.api_handle.is_null() {
            unsafe {
                let _ = (self.close)(self.api_handle);
            }
            self.api_handle = std::ptr::null_mut();
        }
    }
}

/// Computes average power in Watts from two IGCL monotonic energy snapshots
/// (`energy` in microjoules, `timestamp` in microseconds).
pub(crate) fn igcl_energy_delta_watts(
    prev_energy_uj: u64,
    prev_ts_us: u64,
    curr_energy_uj: u64,
    curr_ts_us: u64,
) -> Option<f32> {
    if curr_ts_us <= prev_ts_us || curr_energy_uj < prev_energy_uj {
        return None;
    }
    let delta_uj = (curr_energy_uj - prev_energy_uj) as f64;
    let delta_us = (curr_ts_us - prev_ts_us) as f64;
    let watts = (delta_uj / delta_us) as f32;
    (watts.is_finite() && (0.0..=2000.0).contains(&watts)).then_some(watts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn igcl_energy_delta_computes_watts() {
        // 45 J over 0.5 s = 90 W
        let w = igcl_energy_delta_watts(1_000_000, 10_000_000, 46_000_000, 10_500_000)
            .expect("valid energy delta");
        assert!((w - 90.0).abs() < 0.01);
        assert!(igcl_energy_delta_watts(100, 200, 90, 300).is_none());
        assert!(igcl_energy_delta_watts(100, 200, 200, 200).is_none());
    }

    #[test]
    fn default_vendor_backends_probe_without_panic() {
        let mut backends = default_vendor_backends();
        for b in &mut backends {
            let _ = b.name();
            let _ = b.poll();
        }
    }
}
