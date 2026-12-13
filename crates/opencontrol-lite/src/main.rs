#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chart;
mod client;
mod icons;
mod settings;
mod theme;
mod tray;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone, Utc};
use opencontrol_common::{
    AlertConfig, AlertMode, AppAggregate, AppRule, BinaryDetail, BinaryInfo, DiskSample,
    GpuDeviceSample, HealthStatus, LiveSnapshot, NetIfSample, PerDeviceConfig, RunningProcess,
    SecurityEvent, Severity, SystemSample, TimelinePin,
};
use slint::{CloseRequestResponse, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};

use chart::{ChartOverlay, render_stepped_chart};
use client::ServiceClient;
use icons::IconStore;
use theme::{AccentPreset, ThemePreset};
use tray::TrayAction;

slint::include_modules!();

const FPS_MODES: [u32; 4] = [1, 15, 30, 60];
const RANGE_SECS: [i64; 5] = [60, 300, 1800, 21600, 86400];
const RANGE_LABELS: [&str; 5] = ["1m", "5m", "30m", "6h", "24h"];

const ALERT_MODE_LABELS: [(&str, &str); 10] = [
    ("binary_first_seen", "New executable first seen"),
    ("unsigned_launch", "Unsigned executable launch"),
    ("hash_changed", "Executable SHA-256 hash changed"),
    ("camera_access", "Camera access"),
    ("mic_access", "Microphone access"),
    ("location_access", "Location access"),
    ("hosts_file_changed", "Windows hosts file modified"),
    ("new_startup_app", "New startup application"),
    ("new_browser_extension", "New browser extension"),
    ("timeline_pin", "Timeline pin created"),
];

enum WorkerCmd {
    FetchHistory(i64),
    FetchDiskHistory(String, i64),
    FetchNetHistory(String, i64),
    InspectMoment {
        ts_ms: i64,
        range_secs: i64,
        active_tab: i32,
        disk_id: Option<String>,
        if_id: Option<String>,
    },
    FetchBinaryDetail(i64),
    FetchOpenFiles(i64),
    FetchIcons(Vec<i64>),
    RefreshApps,
    RefreshEvents,
    RefreshAlertsAndRules,
    RefreshSettings,
    SaveAlerts(AlertConfig),
    SavePerDevice(bool),
    PinMoment,
    KillBinary(i64),
    SetPriority(i64, String),
    SetNetworkBlock(i64, bool),
    SetDisable(i64, bool),
}

struct SharedUiState {
    history: VecDeque<SystemSample>,
    disk_history: Vec<DiskSample>,
    net_history: Vec<NetIfSample>,
    pins: Vec<TimelinePin>,
    latest: Option<LiveSnapshot>,
    connected: bool,
    active_screen: i32,
    active_tab: i32,
    range_idx: usize,
    selected_gpu_idx: usize,
    selected_disk: String,
    selected_net_if: String,
    theme_preset: ThemePreset,
    accent: AccentPreset,
    close_to_tray: bool,
    launch_at_startup: bool,
    fps_idx: usize,
    last_sample_ts_ms: f64,
    last_sample_at: Option<Instant>,
    clock_offset_ms: Option<f64>,
    last_view_end_ms: f64,
    last_chart_end_ms: f64,
    display_max_y: f32,
    chart_dirty: bool,
    hover_x_frac: Option<f32>,
    inspected_ts_ms: Option<f64>,
    inspected_apps: Vec<AppAggregate>,
    monitor_search: String,
    apps_search: String,
    binaries: Vec<BinaryInfo>,
    events: Vec<SecurityEvent>,
    event_severity_filter: i32,
    rules: Vec<AppRule>,
    alert_config: AlertConfig,
    per_device: PerDeviceConfig,
    health: Option<HealthStatus>,
    inspected_binary_id: Option<i64>,
    inspected_binary_detail: Option<BinaryDetail>,
    inspected_open_files: Option<(i64, opencontrol_common::OpenFilesResponse)>,
    icon_store: IconStore,
    icon_requested: HashSet<i64>,
    toast_text: String,
}

impl Default for SharedUiState {
    fn default() -> Self {
        Self {
            history: VecDeque::new(),
            disk_history: Vec::new(),
            net_history: Vec::new(),
            pins: Vec::new(),
            latest: None,
            connected: false,
            active_screen: 0,
            active_tab: 0,
            range_idx: 0,
            selected_gpu_idx: 0,
            selected_disk: String::new(),
            selected_net_if: String::new(),
            theme_preset: ThemePreset::MidnightIndigo,
            accent: AccentPreset::Indigo,
            close_to_tray: true,
            launch_at_startup: false,
            fps_idx: 1,
            last_sample_ts_ms: 0.0,
            last_sample_at: None,
            clock_offset_ms: None,
            last_view_end_ms: 0.0,
            last_chart_end_ms: 0.0,
            display_max_y: 0.0,
            chart_dirty: true,
            hover_x_frac: None,
            inspected_ts_ms: None,
            inspected_apps: Vec::new(),
            monitor_search: String::new(),
            apps_search: String::new(),
            binaries: Vec::new(),
            events: Vec::new(),
            event_severity_filter: 0,
            rules: Vec::new(),
            alert_config: AlertConfig::default(),
            per_device: PerDeviceConfig::default(),
            health: None,
            inspected_binary_id: None,
            inspected_binary_detail: None,
            inspected_open_files: None,
            icon_store: IconStore::default(),
            icon_requested: HashSet::new(),
            toast_text: String::new(),
        }
    }
}

impl SharedUiState {
    fn current_fps(&self) -> u32 {
        FPS_MODES[self.fps_idx % FPS_MODES.len()]
    }

    fn fps_label(&self) -> String {
        let fps = self.current_fps();
        if fps == 1 {
            "1 Hz".to_string()
        } else {
            format!("{fps} fps")
        }
    }

    fn range_secs(&self) -> i64 {
        RANGE_SECS[self.range_idx.min(RANGE_SECS.len() - 1)]
    }

    fn range_span_ms(&self) -> f64 {
        (self.range_secs() as f64) * 1000.0
    }

    fn range_label(&self) -> &'static str {
        RANGE_LABELS[self.range_idx.min(RANGE_LABELS.len() - 1)]
    }

    fn live_end_ms(&mut self) -> f64 {
        if self.inspected_ts_ms.is_some() || self.current_fps() <= 1 || self.range_idx > 0 {
            if self.last_sample_ts_ms > 0.0 {
                return self.last_sample_ts_ms;
            }
            return Utc::now().timestamp_millis() as f64;
        }
        let now_ms = Utc::now().timestamp_millis() as f64;
        let target = match self.clock_offset_ms {
            Some(off) => now_ms + off - 1000.0,
            None if self.last_sample_ts_ms > 0.0 => self.last_sample_ts_ms,
            None => now_ms - 1000.0,
        };
        let clamped = if self.last_view_end_ms > 0.0 {
            if target < self.last_view_end_ms && (self.last_view_end_ms - target) < 3000.0 {
                self.last_view_end_ms
            } else {
                target
            }
        } else {
            target
        };
        self.last_view_end_ms = clamped;
        clamped
    }
}

fn sibling_exe(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidate = dir.join(name);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn spawn_detached(exe: &std::path::Path, args: &[&str], hide_console: bool) -> std::io::Result<()> {
    let mut cmd = Command::new(exe);
    cmd.args(args);
    #[cfg(windows)]
    if hide_console {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = hide_console;
    cmd.spawn()?;
    Ok(())
}

fn maybe_start_service() {
    let Some(service_exe) = sibling_exe("opencontrol-service.exe") else {
        return;
    };
    if let Some(dir) = settings::data_dir() {
        let dir_str = dir.to_string_lossy().into_owned();
        let _ = spawn_detached(&service_exe, &["--data-dir", &dir_str], true);
    } else {
        let _ = spawn_detached(&service_exe, &[], true);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let loaded_settings = settings::load_settings();
    let has_gpu_flag = std::env::args().any(|a| a == "--gpu");
    let has_sw_flag = std::env::args().any(|a| a == "--software");
    let start_minimized = std::env::args().any(|a| a == "--minimized");
    let use_gpu = if has_gpu_flag {
        true
    } else if has_sw_flag {
        false
    } else {
        loaded_settings.lite_hardware_acceleration
    };

    if std::env::var_os("SLINT_BACKEND").is_none() {
        // SAFETY: called at process startup before spawning background threads.
        unsafe {
            std::env::set_var(
                "SLINT_BACKEND",
                if use_gpu {
                    "winit-femtovg"
                } else {
                    "winit-software"
                },
            );
        }
    }

    let initial_fps_idx = FPS_MODES
        .iter()
        .position(|&f| f == loaded_settings.chart_refresh_fps)
        .unwrap_or(1);

    let has_full_ui = sibling_exe("opencontrol_ui.exe").is_some();
    let ui = AppWindow::new()?;
    ui.set_can_switch_full_ui(has_full_ui);
    ui.set_renderer_label(
        if use_gpu {
            "GPU · FemtoVG"
        } else {
            "CPU · 0% GPU"
        }
        .into(),
    );
    apply_theme_to_ui(&ui, loaded_settings.theme_preset, loaded_settings.accent);
    ui.set_close_to_tray(loaded_settings.lite_close_to_tray);
    let startup_enabled = tray::is_launch_at_startup();
    ui.set_launch_at_startup(startup_enabled);

    let state = Arc::new(Mutex::new(SharedUiState {
        theme_preset: loaded_settings.theme_preset,
        accent: loaded_settings.accent,
        close_to_tray: loaded_settings.lite_close_to_tray,
        launch_at_startup: startup_enabled,
        fps_idx: initial_fps_idx,
        ..Default::default()
    }));
    if let Ok(guard) = state.lock() {
        ui.set_fps_label(guard.fps_label().into());
    }

    // Native Win32 System Tray
    let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
    let tray_handle = Arc::new(tray::start_tray(has_full_ui, tray_tx));
    {
        let ui_weak = ui.as_weak();
        let tray_for_bridge = tray_handle.clone();
        std::thread::spawn(move || {
            while let Ok(action) = tray_rx.recv() {
                match action {
                    TrayAction::Show => {
                        let w = ui_weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = w.upgrade() {
                                let _ = win.window().show();
                            }
                        });
                    }
                    TrayAction::SwitchFull => {
                        if let Some(full_exe) = sibling_exe("opencontrol_ui.exe")
                            && spawn_detached(&full_exe, &[], false).is_ok()
                        {
                            tray_for_bridge.shutdown();
                            std::process::exit(0);
                        }
                    }
                    TrayAction::Quit => {
                        tray_for_bridge.shutdown();
                        std::process::exit(0);
                    }
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tray_for_close = tray_handle.clone();
        ui.window().on_close_requested(move || {
            let close_to_tray = st.lock().map(|g| g.close_to_tray).unwrap_or(true);
            if close_to_tray {
                if let Some(win) = ui_weak.upgrade() {
                    let _ = win.window().hide();
                }
                CloseRequestResponse::KeepWindowShown
            } else {
                tray_for_close.shutdown();
                CloseRequestResponse::HideWindow
            }
        });
    }

    if start_minimized {
        let _ = ui.window().hide();
    }

    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let anim_timer = Rc::new(Timer::default());

    let configure_anim_timer = {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let timer = anim_timer.clone();
        move |fps: u32| {
            if fps <= 1 {
                timer.stop();
            } else {
                let interval = Duration::from_millis((1000 / fps).max(16) as u64);
                let ui_weak_t = ui_weak.clone();
                let st_t = st.clone();
                timer.start(TimerMode::Repeated, interval, move || {
                    if let (Some(win), Ok(mut guard)) = (ui_weak_t.upgrade(), st_t.lock())
                        && guard.active_screen == 0
                    {
                        update_chart_only(&win, &mut guard, false);
                    }
                });
            }
        }
    };
    configure_anim_timer(FPS_MODES[initial_fps_idx]);

    // Navigation & Global Callbacks
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_screen(move |screen| {
            if let Ok(mut guard) = st.lock() {
                guard.active_screen = screen;
                guard.chart_dirty = true;
                if let Some(win) = ui_weak.upgrade() {
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
            match screen {
                1 => {
                    let _ = tx.send(WorkerCmd::RefreshApps);
                }
                2 => {
                    let _ = tx.send(WorkerCmd::RefreshEvents);
                }
                3 => {
                    let _ = tx.send(WorkerCmd::RefreshAlertsAndRules);
                }
                4 => {
                    let _ = tx.send(WorkerCmd::RefreshSettings);
                }
                _ => {}
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_tab(move |tab| {
            if let Ok(mut guard) = st.lock() {
                guard.active_tab = tab;
                guard.display_max_y = 0.0;
                guard.chart_dirty = true;
                if let Some(win) = ui_weak.upgrade() {
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_range(move |idx| {
            let range_secs = RANGE_SECS.get(idx as usize).copied().unwrap_or(60);
            let mut disk_sel = None;
            let mut net_sel = None;
            if let Ok(mut guard) = st.lock() {
                guard.range_idx = (idx as usize).min(RANGE_SECS.len() - 1);
                guard.last_view_end_ms = 0.0;
                guard.display_max_y = 0.0;
                guard.chart_dirty = true;
                if !guard.selected_disk.is_empty() {
                    disk_sel = Some(guard.selected_disk.clone());
                }
                if !guard.selected_net_if.is_empty() {
                    net_sel = Some(guard.selected_net_if.clone());
                }
                if let Some(win) = ui_weak.upgrade() {
                    win.set_range_idx(guard.range_idx as i32);
                    update_chart_only(&win, &mut guard, true);
                }
            }
            let _ = tx.send(WorkerCmd::FetchHistory(range_secs));
            if let Some(d) = disk_sel {
                let _ = tx.send(WorkerCmd::FetchDiskHistory(d, range_secs));
            }
            if let Some(n) = net_sel {
                let _ = tx.send(WorkerCmd::FetchNetHistory(n, range_secs));
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_disk(move |disk_id| {
            let d = disk_id.to_string();
            let mut range_secs = 60;
            if let Ok(mut guard) = st.lock() {
                guard.selected_disk = d.clone();
                guard.disk_history.clear();
                guard.display_max_y = 0.0;
                guard.chart_dirty = true;
                range_secs = guard.range_secs();
                if let Some(win) = ui_weak.upgrade() {
                    win.set_selected_disk(disk_id);
                    update_chart_only(&win, &mut guard, true);
                }
            }
            if !d.is_empty() {
                let _ = tx.send(WorkerCmd::FetchDiskHistory(d, range_secs));
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_net_if(move |if_id| {
            let n = if_id.to_string();
            let mut range_secs = 60;
            if let Ok(mut guard) = st.lock() {
                guard.selected_net_if = n.clone();
                guard.net_history.clear();
                guard.display_max_y = 0.0;
                guard.chart_dirty = true;
                range_secs = guard.range_secs();
                if let Some(win) = ui_weak.upgrade() {
                    win.set_selected_net_if(if_id);
                    update_chart_only(&win, &mut guard, true);
                }
            }
            if !n.is_empty() {
                let _ = tx.send(WorkerCmd::FetchNetHistory(n, range_secs));
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_cycle_gpu(move || {
            if let Ok(mut guard) = st.lock() {
                let count = guard.latest.as_ref().map(|s| s.gpus.len()).unwrap_or(0);
                if count > 1 {
                    guard.selected_gpu_idx = (guard.selected_gpu_idx + 1) % count;
                    if let Some(win) = ui_weak.upgrade() {
                        apply_state_to_ui(&win, &mut guard, &tx);
                    }
                }
            }
        });
    }

    // Chart hover & click scrubbing
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_chart_hover(move |frac| {
            if let Ok(mut guard) = st.lock() {
                guard.hover_x_frac = if frac >= 0.0 {
                    Some(frac.clamp(0.0, 1.0))
                } else {
                    None
                };
                guard.chart_dirty = true;
                if let Some(win) = ui_weak.upgrade() {
                    update_chart_only(&win, &mut guard, true);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_chart_click(move |frac| {
            let mut req: Option<WorkerCmd> = None;
            if let Ok(mut guard) = st.lock() {
                let end_ms = guard.live_end_ms();
                let span_ms = guard.range_span_ms();
                let start_ms = end_ms - span_ms;
                let ts_ms = start_ms + (frac.clamp(0.0, 1.0) as f64) * span_ms;
                guard.inspected_ts_ms = Some(ts_ms);
                guard.chart_dirty = true;
                if let Some(win) = ui_weak.upgrade() {
                    win.set_inspecting_moment(true);
                    win.set_inspected_time_text(fmt_ts_ms(ts_ms.round() as i64).into());
                    update_chart_only(&win, &mut guard, true);
                }
                req = Some(WorkerCmd::InspectMoment {
                    ts_ms: ts_ms.round() as i64,
                    range_secs: guard.range_secs(),
                    active_tab: guard.active_tab,
                    disk_id: (!guard.selected_disk.is_empty()).then(|| guard.selected_disk.clone()),
                    if_id: (!guard.selected_net_if.is_empty())
                        .then(|| guard.selected_net_if.clone()),
                });
            }
            if let Some(cmd) = req {
                let _ = tx.send(cmd);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_clear_inspect_moment(move || {
            if let Ok(mut guard) = st.lock() {
                guard.inspected_ts_ms = None;
                guard.inspected_apps.clear();
                guard.chart_dirty = true;
                if let Some(win) = ui_weak.upgrade() {
                    win.set_inspecting_moment(false);
                    win.set_inspected_time_text(SharedString::new());
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let cfg_timer = configure_anim_timer.clone();
        ui.on_cycle_fps(move || {
            if let Ok(mut guard) = st.lock() {
                guard.fps_idx = (guard.fps_idx + 1) % FPS_MODES.len();
                guard.chart_dirty = true;
                let fps = guard.current_fps();
                let _ = settings::save_chart_refresh_fps(fps);
                if let Some(win) = ui_weak.upgrade() {
                    win.set_fps_label(guard.fps_label().into());
                    update_chart_only(&win, &mut guard, true);
                }
                cfg_timer(fps);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_toggle_theme(move || {
            if let Ok(mut guard) = st.lock() {
                let next = if guard.theme_preset == ThemePreset::DaylightClean {
                    ThemePreset::MidnightIndigo
                } else {
                    ThemePreset::DaylightClean
                };
                guard.theme_preset = next;
                guard.accent = next.default_accent();
                guard.chart_dirty = true;
                let _ = settings::save_theme_and_accent(guard.theme_preset, guard.accent);
                if let Some(win) = ui_weak.upgrade() {
                    apply_theme_to_ui(&win, guard.theme_preset, guard.accent);
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_theme(move |idx| {
            if let Some(&preset) = ThemePreset::ALL.get(idx as usize)
                && let Ok(mut guard) = st.lock()
            {
                guard.theme_preset = preset;
                guard.accent = preset.default_accent();
                guard.chart_dirty = true;
                let _ = settings::save_theme_and_accent(guard.theme_preset, guard.accent);
                if let Some(win) = ui_weak.upgrade() {
                    apply_theme_to_ui(&win, guard.theme_preset, guard.accent);
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_select_accent(move |idx| {
            if let Some(&acc) = AccentPreset::ALL.get(idx as usize)
                && let Ok(mut guard) = st.lock()
            {
                guard.accent = acc;
                guard.chart_dirty = true;
                let _ = settings::save_theme_and_accent(guard.theme_preset, guard.accent);
                if let Some(win) = ui_weak.upgrade() {
                    apply_theme_to_ui(&win, guard.theme_preset, guard.accent);
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let tray_for_restart = tray_handle.clone();
        ui.on_toggle_renderer(move || {
            let next_gpu = !use_gpu;
            let _ = settings::save_lite_hardware_acceleration(next_gpu);
            if let Ok(exe) = std::env::current_exe() {
                let flag = if next_gpu { "--gpu" } else { "--software" };
                if spawn_detached(&exe, &[flag], false).is_ok() {
                    tray_for_restart.shutdown();
                    std::process::exit(0);
                }
            }
        });
    }

    {
        let tray_for_switch = tray_handle.clone();
        ui.on_switch_to_full_ui(move || {
            if let Some(full_exe) = sibling_exe("opencontrol_ui.exe")
                && spawn_detached(&full_exe, &[], false).is_ok()
            {
                tray_for_switch.shutdown();
                std::process::exit(0);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_dismiss_toast(move || {
            if let Ok(mut guard) = st.lock() {
                guard.toast_text.clear();
                if let Some(win) = ui_weak.upgrade() {
                    win.set_toast_text(SharedString::new());
                }
            }
        });
    }

    // Search & Filters
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_monitor_search_changed(move |txt| {
            if let Ok(mut guard) = st.lock() {
                guard.monitor_search = txt.to_string().to_lowercase();
                if let Some(win) = ui_weak.upgrade() {
                    apply_state_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_apps_search_changed(move |txt| {
            if let Ok(mut guard) = st.lock() {
                guard.apps_search = txt.to_string().to_lowercase();
                if let Some(win) = ui_weak.upgrade() {
                    apply_binaries_to_ui(&win, &mut guard, &tx);
                }
            }
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_refresh_apps(move || {
            let _ = tx.send(WorkerCmd::RefreshApps);
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_event_filter(move |f| {
            if let Ok(mut guard) = st.lock() {
                guard.event_severity_filter = f;
                if let Some(win) = ui_weak.upgrade() {
                    win.set_event_severity_filter(f);
                    apply_events_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_refresh_events(move || {
            let _ = tx.send(WorkerCmd::RefreshEvents);
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_pin_moment(move || {
            let _ = tx.send(WorkerCmd::PinMoment);
        });
    }

    // Alerts & Rules
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_alerts_enabled(move || {
            if let Ok(mut guard) = st.lock() {
                guard.alert_config.enabled = !guard.alert_config.enabled;
                if let Some(win) = ui_weak.upgrade() {
                    apply_alerts_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_alerts_dnd(move || {
            if let Ok(mut guard) = st.lock() {
                guard.alert_config.do_not_disturb = !guard.alert_config.do_not_disturb;
                if let Some(win) = ui_weak.upgrade() {
                    apply_alerts_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_alerts_native_toasts(move || {
            if let Ok(mut guard) = st.lock() {
                guard.alert_config.native_windows_toasts =
                    !guard.alert_config.native_windows_toasts;
                if let Some(win) = ui_weak.upgrade() {
                    apply_alerts_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_cycle_alert_mode(move |key| {
            if let Ok(mut guard) = st.lock() {
                let k = key.to_string();
                let next = match guard.alert_config.modes.get(&k).copied() {
                    Some(AlertMode::ShowAlert) => AlertMode::LogOnly,
                    Some(AlertMode::LogOnly) => AlertMode::Disabled,
                    _ => AlertMode::ShowAlert,
                };
                guard.alert_config.modes.insert(k, next);
                if let Some(win) = ui_weak.upgrade() {
                    apply_alerts_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_save_alerts(move || {
            if let Ok(guard) = st.lock() {
                let _ = tx.send(WorkerCmd::SaveAlerts(guard.alert_config.clone()));
            }
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_remove_rule(move |bin_id, action| {
            if action == "block_network" {
                let _ = tx.send(WorkerCmd::SetNetworkBlock(bin_id as i64, false));
            } else {
                let _ = tx.send(WorkerCmd::SetDisable(bin_id as i64, false));
            }
        });
    }

    // Settings
    {
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_toggle_per_device_metrics(move || {
            if let Ok(guard) = st.lock() {
                let next = !guard.per_device.enabled;
                let _ = tx.send(WorkerCmd::SavePerDevice(next));
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_close_to_tray(move || {
            if let Ok(mut guard) = st.lock() {
                guard.close_to_tray = !guard.close_to_tray;
                let _ = settings::save_lite_close_to_tray(guard.close_to_tray);
                if let Some(win) = ui_weak.upgrade() {
                    win.set_close_to_tray(guard.close_to_tray);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_launch_at_startup(move || {
            if let Ok(mut guard) = st.lock() {
                let next = !guard.launch_at_startup;
                match tray::set_launch_at_startup(next) {
                    Ok(()) => {
                        guard.launch_at_startup = next;
                        if let Some(win) = ui_weak.upgrade() {
                            win.set_launch_at_startup(next);
                        }
                    }
                    Err(e) => {
                        guard.toast_text = e.clone();
                        if let Some(win) = ui_weak.upgrade() {
                            win.set_toast_text(e.into());
                        }
                    }
                }
            }
        });
    }

    {
        let st = state.clone();
        ui.on_open_data_folder(move || {
            let dir = st
                .lock()
                .ok()
                .and_then(|g| g.health.as_ref().map(|h| h.data_dir.clone()))
                .or_else(|| settings::data_dir().map(|p| p.to_string_lossy().into_owned()));
            if let Some(d) = dir {
                let _ = Command::new("explorer.exe").arg(d).spawn();
            }
        });
    }

    // App Inspector & Controls
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_open_inspector_process(move |row| {
            let bin_id = row.binary_id as i64;
            if let Ok(mut guard) = st.lock() {
                guard.inspected_binary_id = Some(bin_id);
                guard.inspected_binary_detail = None;
                guard.inspected_open_files = None;
            }
            if let Some(win) = ui_weak.upgrade() {
                win.set_inspector_open(true);
                win.set_inspector_binary_id(row.binary_id);
                win.set_inspector_name(row.name);
                win.set_inspector_path(row.path);
                win.set_inspector_signer(row.signer);
                win.set_inspector_is_signed(row.is_signed);
                win.set_inspector_is_disabled(row.is_disabled);
                win.set_inspector_is_net_blocked(row.is_net_blocked);
                win.set_inspector_live_stats(
                    format!(
                        "CPU {} · RAM {} · GPU {} · {} inst",
                        row.cpu_text, row.mem_text, row.gpu_text, row.instances
                    )
                    .into(),
                );
                clear_inspector_detail(&win);
            }
            let _ = tx.send(WorkerCmd::FetchBinaryDetail(bin_id));
            let _ = tx.send(WorkerCmd::FetchOpenFiles(bin_id));
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx = cmd_tx.clone();
        ui.on_open_inspector_binary(move |b| {
            let bin_id = b.binary_id as i64;
            if let Ok(mut guard) = st.lock() {
                guard.inspected_binary_id = Some(bin_id);
                guard.inspected_binary_detail = None;
                guard.inspected_open_files = None;
            }
            if let Some(win) = ui_weak.upgrade() {
                win.set_inspector_open(true);
                win.set_inspector_binary_id(b.binary_id);
                win.set_inspector_name(b.name);
                win.set_inspector_path(b.path);
                win.set_inspector_signer(b.signer);
                win.set_inspector_is_signed(b.is_signed);
                win.set_inspector_is_disabled(b.is_disabled);
                win.set_inspector_is_net_blocked(b.is_net_blocked);
                win.set_inspector_live_stats(SharedString::new());
                clear_inspector_detail(&win);
            }
            let _ = tx.send(WorkerCmd::FetchBinaryDetail(bin_id));
            let _ = tx.send(WorkerCmd::FetchOpenFiles(bin_id));
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_close_inspector(move || {
            if let Ok(mut guard) = st.lock() {
                guard.inspected_binary_id = None;
                guard.inspected_binary_detail = None;
                guard.inspected_open_files = None;
            }
            if let Some(win) = ui_weak.upgrade() {
                win.set_inspector_open(false);
            }
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_inspector_kill(move |bin_id| {
            let _ = tx.send(WorkerCmd::KillBinary(bin_id as i64));
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_inspector_priority(move |bin_id, prio| {
            let _ = tx.send(WorkerCmd::SetPriority(bin_id as i64, prio.to_string()));
        });
    }

    {
        let ui_weak = ui.as_weak();
        let tx = cmd_tx.clone();
        ui.on_inspector_toggle_network(move |bin_id, blocked| {
            if let Some(win) = ui_weak.upgrade() {
                win.set_inspector_is_net_blocked(blocked);
            }
            let _ = tx.send(WorkerCmd::SetNetworkBlock(bin_id as i64, blocked));
        });
    }

    {
        let ui_weak = ui.as_weak();
        let tx = cmd_tx.clone();
        ui.on_inspector_toggle_disable(move |bin_id, disabled| {
            if let Some(win) = ui_weak.upgrade() {
                win.set_inspector_is_disabled(disabled);
            }
            let _ = tx.send(WorkerCmd::SetDisable(bin_id as i64, disabled));
        });
    }

    ui.on_open_path_folder(move |path| {
        let p = path.to_string();
        if !p.is_empty() {
            let _ = Command::new("explorer.exe")
                .args(["/select,", &p])
                .spawn();
        }
    });

    // Command Worker Thread
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx_self = cmd_tx.clone();
        std::thread::spawn(move || {
            let mut client = ServiceClient::new("127.0.0.1:47621");
            while let Ok(cmd) = cmd_rx.recv() {
                let mut toast: Option<String> = None;
                match cmd {
                    WorkerCmd::FetchHistory(range_secs) => {
                        let now_ms = Utc::now().timestamp_millis();
                        let from_ms = now_ms - (range_secs * 1000);
                        if let Ok(hist) = client.get_system_history(from_ms, now_ms, 600)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.history = hist.into_iter().collect();
                            guard.chart_dirty = true;
                        }
                        if let Ok(pins) = client.get_pins(from_ms, now_ms)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.pins = pins;
                            guard.chart_dirty = true;
                        }
                    }
                    WorkerCmd::FetchDiskHistory(disk_id, range_secs) => {
                        let now_ms = Utc::now().timestamp_millis();
                        let from_ms = now_ms - (range_secs * 1000);
                        if let Ok(hist) = client.get_disk_history(from_ms, now_ms, Some(&disk_id), 600)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.disk_history = hist;
                            guard.chart_dirty = true;
                        }
                    }
                    WorkerCmd::FetchNetHistory(if_id, range_secs) => {
                        let now_ms = Utc::now().timestamp_millis();
                        let from_ms = now_ms - (range_secs * 1000);
                        if let Ok(hist) = client.get_net_if_history(from_ms, now_ms, Some(&if_id), 600)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.net_history = hist;
                            guard.chart_dirty = true;
                        }
                    }
                    WorkerCmd::InspectMoment {
                        ts_ms,
                        range_secs,
                        active_tab,
                        disk_id,
                        if_id,
                    } => {
                        let half = match range_secs {
                            0..=300 => 5_000,
                            301..=1800 => 15_000,
                            _ => 60_000,
                        };
                        let sort = match active_tab {
                            1 => "mem",
                            2 => "disk",
                            3 => "net",
                            4 => "gpu",
                            _ => "cpu",
                        };
                        match client.get_history_apps(
                            ts_ms - half,
                            ts_ms + half,
                            sort,
                            disk_id.as_deref(),
                            if_id.as_deref(),
                            80,
                        ) {
                            Ok(apps) => {
                                if let Ok(mut guard) = st.lock() {
                                    guard.inspected_apps = apps;
                                }
                            }
                            Err(e) => toast = Some(format!("Moment inspect failed: {e}")),
                        }
                    }
                    WorkerCmd::FetchBinaryDetail(bin_id) => {
                        if let Ok(detail) = client.get_binary_detail(bin_id)
                            && let Ok(mut guard) = st.lock()
                            && guard.inspected_binary_id == Some(bin_id)
                        {
                            guard.inspected_binary_detail = Some(detail);
                        }
                    }
                    WorkerCmd::FetchOpenFiles(bin_id) => {
                        if let Ok(files) = client.get_binary_open_files(bin_id)
                            && let Ok(mut guard) = st.lock()
                            && guard.inspected_binary_id == Some(bin_id)
                        {
                            guard.inspected_open_files = Some((bin_id, files));
                        }
                    }
                    WorkerCmd::FetchIcons(ids) => {
                        for id in ids.into_iter().take(40) {
                            let png_bytes = client.get_binary_icon_png(id).ok();
                            if let Ok(mut guard) = st.lock() {
                                guard.icon_store.insert_png(id, png_bytes.as_deref());
                            }
                        }
                    }
                    WorkerCmd::RefreshApps => {
                        if let Ok(bins) = client.get_binaries(500)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.binaries = bins;
                        }
                        if let Ok(rules) = client.get_rules()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.rules = rules;
                        }
                    }
                    WorkerCmd::RefreshEvents => {
                        if let Ok(evs) = client.get_events(300)
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.events = evs;
                        }
                    }
                    WorkerCmd::RefreshAlertsAndRules => {
                        if let Ok(cfg) = client.get_alert_config()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.alert_config = cfg;
                        }
                        if let Ok(rules) = client.get_rules()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.rules = rules;
                        }
                    }
                    WorkerCmd::RefreshSettings => {
                        if let Ok(h) = client.get_health()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.health = Some(h);
                        }
                        if let Ok(pd) = client.get_per_device_config()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.per_device = pd;
                        }
                    }
                    WorkerCmd::SaveAlerts(cfg) => match client.put_alert_config(&cfg) {
                        Ok(saved) => {
                            if let Ok(mut guard) = st.lock() {
                                guard.alert_config = saved;
                            }
                            toast = Some("Alert settings saved.".to_string());
                        }
                        Err(e) => toast = Some(format!("Failed to save alerts: {e}")),
                    },
                    WorkerCmd::SavePerDevice(enabled) => {
                        let mut next = st
                            .lock()
                            .map(|g| g.per_device.clone())
                            .unwrap_or_default();
                        next.enabled = enabled;
                        match client.put_per_device_config(&next) {
                            Ok(saved) => {
                                if let Ok(mut guard) = st.lock() {
                                    guard.per_device = saved;
                                }
                                toast = Some(format!(
                                    "Per-device metrics {}.",
                                    if enabled { "enabled" } else { "disabled" }
                                ));
                            }
                            Err(e) => toast = Some(format!("Failed to update setting: {e}")),
                        }
                    }
                    WorkerCmd::PinMoment => {
                        let label = format!("Pin {}", Local::now().format("%H:%M:%S"));
                        match client.create_pin(&label, "Created from OpenControl Lite") {
                            Ok(pin) => {
                                if let Ok(mut guard) = st.lock() {
                                    guard.pins.push(pin);
                                    guard.chart_dirty = true;
                                }
                                if let Ok(evs) = client.get_events(300)
                                    && let Ok(mut guard) = st.lock()
                                {
                                    guard.events = evs;
                                }
                                toast = Some(format!("Timeline moment pinned ({label})."));
                            }
                            Err(e) => toast = Some(format!("Failed to pin moment: {e}")),
                        }
                    }
                    WorkerCmd::KillBinary(bin_id) => match client.control_kill(bin_id) {
                        Ok(res) => toast = Some(res.message),
                        Err(e) => toast = Some(format!("Kill failed: {e}")),
                    },
                    WorkerCmd::SetPriority(bin_id, prio) => {
                        match client.control_priority(bin_id, &prio) {
                            Ok(res) => toast = Some(res.message),
                            Err(e) => toast = Some(format!("Priority failed: {e}")),
                        }
                    }
                    WorkerCmd::SetNetworkBlock(bin_id, blocked) => {
                        match client.control_network(bin_id, blocked) {
                            Ok(res) => {
                                if let Ok(rules) = client.get_rules()
                                    && let Ok(mut guard) = st.lock()
                                {
                                    guard.rules = rules;
                                }
                                toast = Some(res.message);
                            }
                            Err(e) => toast = Some(format!("Firewall update failed: {e}")),
                        }
                    }
                    WorkerCmd::SetDisable(bin_id, disabled) => {
                        match client.control_disable(bin_id, disabled) {
                            Ok(res) => {
                                if let Ok(rules) = client.get_rules()
                                    && let Ok(mut guard) = st.lock()
                                {
                                    guard.rules = rules;
                                }
                                toast = Some(res.message);
                            }
                            Err(e) => toast = Some(format!("Disable update failed: {e}")),
                        }
                    }
                }

                if let Some(msg) = toast
                    && let Ok(mut guard) = st.lock()
                {
                    guard.toast_text = msg;
                }

                let st_ui = st.clone();
                let tx_ui = tx_self.clone();
                let _ = slint::invoke_from_event_loop({
                    let ui_weak = ui_weak.clone();
                    move || {
                        if let (Some(win), Ok(mut guard)) = (ui_weak.upgrade(), st_ui.lock()) {
                            apply_all_screens(&win, &mut guard, &tx_ui);
                        }
                    }
                });
            }
        });
    }

    // Background 1 Hz Live Poller Thread
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let tx_poll = cmd_tx.clone();
        std::thread::spawn(move || {
            let mut client = ServiceClient::new("127.0.0.1:47621");
            let mut seeded_history = false;
            let mut tried_autostart = false;
            let mut tick_count: u64 = 0;

            loop {
                tick_count += 1;
                let range_secs = st.lock().map(|g| g.range_secs()).unwrap_or(60);

                if !seeded_history || (range_secs > 60 && tick_count % 5 == 0) {
                    let now_ms = Utc::now().timestamp_millis();
                    let fetch_span = range_secs.max(300) * 1000;
                    if let Ok(hist) = client.get_system_history(now_ms - fetch_span, now_ms, 600) {
                        if let Ok(mut guard) = st.lock() {
                            guard.history = hist.into_iter().collect();
                            while guard.history.len() > 600 {
                                guard.history.pop_front();
                            }
                            guard.chart_dirty = true;
                        }
                        seeded_history = true;
                    }
                    if let Ok(pins) = client.get_pins(now_ms - fetch_span, now_ms)
                        && let Ok(mut guard) = st.lock()
                    {
                        guard.pins = pins;
                    }
                }

                match client.get_live() {
                    Ok(snap) => {
                        if tick_count == 1
                            && let Ok(rules) = client.get_rules()
                            && let Ok(mut guard) = st.lock()
                        {
                            guard.rules = rules;
                        }
                        if let Ok(mut guard) = st.lock() {
                            guard.connected = true;
                            let sample_ts = snap.system.ts_ms as f64;
                            let now_ms = Utc::now().timestamp_millis() as f64;
                            let measured_off = sample_ts - now_ms;
                            guard.clock_offset_ms = Some(match guard.clock_offset_ms {
                                Some(prev) => prev * 0.95 + measured_off * 0.05,
                                None => measured_off,
                            });
                            guard.last_sample_ts_ms = sample_ts;
                            guard.last_sample_at = Some(Instant::now());
                            guard.chart_dirty = true;
                            if guard
                                .history
                                .back()
                                .is_none_or(|last| last.ts_ms < snap.system.ts_ms)
                            {
                                guard.history.push_back(snap.system.clone());
                                while guard.history.len() > 600 {
                                    guard.history.pop_front();
                                }
                            }
                            if !guard.selected_disk.is_empty()
                                && let Some(d) =
                                    snap.disks.iter().find(|d| d.disk_id == guard.selected_disk)
                                && guard
                                    .disk_history
                                    .last()
                                    .is_none_or(|last| last.ts_ms < d.ts_ms)
                            {
                                guard.disk_history.push(d.clone());
                            }
                            if !guard.selected_net_if.is_empty()
                                && let Some(n) = snap
                                    .interfaces
                                    .iter()
                                    .find(|n| n.if_id == guard.selected_net_if)
                                && guard
                                    .net_history
                                    .last()
                                    .is_none_or(|last| last.ts_ms < n.ts_ms)
                            {
                                guard.net_history.push(n.clone());
                            }
                            guard.latest = Some(snap);
                        }
                    }
                    Err(_) => {
                        if !tried_autostart {
                            tried_autostart = true;
                            maybe_start_service();
                        }
                        if let Ok(mut guard) = st.lock() {
                            guard.connected = false;
                        }
                    }
                }

                let st_ui = st.clone();
                let tx_ui = tx_poll.clone();
                let _ = slint::invoke_from_event_loop({
                    let ui_weak = ui_weak.clone();
                    move || {
                        if let (Some(win), Ok(mut guard)) = (ui_weak.upgrade(), st_ui.lock()) {
                            apply_state_to_ui(&win, &mut guard, &tx_ui);
                        }
                    }
                });

                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    ui.run()?;
    tray_handle.shutdown();
    Ok(())
}

fn apply_theme_to_ui(ui: &AppWindow, preset: ThemePreset, accent: AccentPreset) {
    let p = preset.palette();
    ui.set_dark_mode(p.dark_mode);
    ui.set_theme_idx(preset.index());
    ui.set_accent_idx(accent.index());
    ui.set_bg(p.bg);
    ui.set_rail_bg(p.rail_bg);
    ui.set_card_bg(p.card_bg);
    ui.set_border_col(p.border_col);
    ui.set_text_main(p.text_main);
    ui.set_text_muted(p.text_muted);
    ui.set_chip_bg(p.chip_bg);
    ui.set_accent(accent.color());
}

fn clear_inspector_detail(ui: &AppWindow) {
    ui.set_inspector_company(SharedString::new());
    ui.set_inspector_version(SharedString::new());
    ui.set_inspector_file_size(SharedString::new());
    ui.set_inspector_sha256(SharedString::new());
    ui.set_inspector_events(ModelRc::new(VecModel::from(Vec::<EventRow>::new())));
    ui.set_inspector_open_files(SharedString::new());
}

/// Hides Windows system paths and directories, then summarizes the rest for the Lite inspector.
fn format_open_files_summary(resp: &opencontrol_common::OpenFilesResponse) -> String {
    let visible: Vec<&opencontrol_common::OpenFileEntry> = resp
        .files
        .iter()
        .filter(|f| {
            !f.is_directory && !f.path.to_ascii_lowercase().starts_with("c:\\windows\\")
        })
        .collect();
    let mut out = format!(
        "Open files: {} across {} process(es)",
        visible.len(),
        resp.pids_inspected
    );
    for f in visible.iter().take(5) {
        out.push_str("\n");
        out.push_str(&f.path);
    }
    if !resp.access_denied_pids.is_empty() {
        out.push_str(&format!(
            "\n{} process(es) {}",
            resp.access_denied_pids.len(),
            if resp.is_elevated {
                "are protected"
            } else {
                "need Administrator rights"
            }
        ));
    }
    out
}

fn apply_inspector_detail_to_ui(ui: &AppWindow, state: &SharedUiState) {
    let Some(detail) = state.inspected_binary_detail.as_ref() else {
        return;
    };
    if state.inspected_binary_id != Some(detail.binary.id) {
        return;
    }
    ui.set_inspector_company(detail.binary.company.clone().unwrap_or_default().into());
    ui.set_inspector_version(
        detail
            .binary
            .file_version
            .clone()
            .unwrap_or_else(|| "—".to_string())
            .into(),
    );
    ui.set_inspector_file_size(
        detail
            .binary
            .file_size
            .map(fmt_bytes)
            .unwrap_or_else(|| "—".to_string())
            .into(),
    );
    ui.set_inspector_sha256(detail.binary.sha256.clone().unwrap_or_default().into());
    let ev_rows: Vec<EventRow> = detail
        .recent_events
        .iter()
        .take(25)
        .map(|ev| EventRow {
            time_text: fmt_ts_ms(ev.ts_ms).into(),
            severity: format!("{:?}", ev.severity).to_lowercase().into(),
            event_type: format!("{:?}", ev.event_type).into(),
            summary: ev.summary.clone().into(),
        })
        .collect();
    ui.set_inspector_events(ModelRc::new(VecModel::from(ev_rows)));
    if let Some((id, files)) = state.inspected_open_files.as_ref()
        && state.inspected_binary_id == Some(*id)
    {
        ui.set_inspector_open_files(format_open_files_summary(files).into());
    }
}

fn apply_all_screens(ui: &AppWindow, state: &mut SharedUiState, cmd_tx: &mpsc::Sender<WorkerCmd>) {
    ui.set_toast_text(state.toast_text.clone().into());
    apply_state_to_ui(ui, state, cmd_tx);
    apply_binaries_to_ui(ui, state, cmd_tx);
    apply_events_to_ui(ui, state);
    apply_alerts_to_ui(ui, state);
    apply_settings_to_ui(ui, state);
    apply_inspector_detail_to_ui(ui, state);
}

fn apply_state_to_ui(ui: &AppWindow, state: &mut SharedUiState, cmd_tx: &mpsc::Sender<WorkerCmd>) {
    ui.set_connected(state.connected);
    ui.set_active_screen(state.active_screen);
    ui.set_active_tab(state.active_tab);
    ui.set_toast_text(state.toast_text.clone().into());

    let Some(snap) = state.latest.as_ref() else {
        return;
    };
    let sys = &snap.system;
    let gpu_count = snap.gpus.len();
    let gpu_idx = state.selected_gpu_idx.min(gpu_count.saturating_sub(1));
    let primary_gpu = snap.gpus.get(gpu_idx);
    ui.set_gpu_count(gpu_count as i32);
    ui.set_selected_gpu_idx(gpu_idx as i32);

    let self_pid = std::process::id();
    if let Some(me) = snap.processes.iter().find(|p| p.pid == self_pid) {
        let gpu_txt = me
            .gpu_pct
            .map(|g| format!("{g:.1}%"))
            .unwrap_or_else(|| "0.0%".to_string());
        let vram_txt = fmt_bytes(me.gpu_vram_bytes.unwrap_or(0));
        ui.set_self_stats_text(
            format!(
                "Self: CPU {:.1}% · RAM {} · GPU {} · VRAM {}",
                me.cpu_pct,
                fmt_bytes(me.mem_bytes),
                gpu_txt,
                vram_txt
            )
            .into(),
        );
    } else {
        ui.set_self_stats_text("Self: —".into());
    }

    if state.active_screen != 0 {
        return;
    }

    // Per-device selector lists
    let disk_ids: Vec<SharedString> = snap
        .disks
        .iter()
        .map(|d| SharedString::from(d.disk_id.as_str()))
        .collect();
    ui.set_disk_devices(ModelRc::new(VecModel::from(disk_ids)));

    let net_ids: Vec<SharedString> = snap
        .interfaces
        .iter()
        .filter(|n| n.if_kind.as_deref() != Some("filter"))
        .map(|n| SharedString::from(n.if_id.as_str()))
        .collect();
    ui.set_net_devices(ModelRc::new(VecModel::from(net_ids)));

    ui.set_cpu_value(format!("{:.1}%", sys.cpu_pct).into());
    ui.set_cpu_sub(format!("{} processes", sys.process_count).into());

    let mem_pct = if sys.mem_total_bytes > 0 {
        (sys.mem_used_bytes as f64 / sys.mem_total_bytes as f64) * 100.0
    } else {
        0.0
    };
    ui.set_mem_value(format!("{mem_pct:.1}%").into());
    ui.set_mem_sub(
        format!(
            "{} / {}",
            fmt_bytes(sys.mem_used_bytes),
            fmt_bytes(sys.mem_total_bytes)
        )
        .into(),
    );

    ui.set_disk_value(fmt_bps(sys.disk_read_bps + sys.disk_write_bps).into());
    ui.set_disk_sub(
        format!(
            "R {} · W {}",
            fmt_bps(sys.disk_read_bps),
            fmt_bps(sys.disk_write_bps)
        )
        .into(),
    );

    ui.set_net_value(fmt_bps(sys.net_rx_bps + sys.net_tx_bps).into());
    ui.set_net_sub(
        format!(
            "↓ {} · ↑ {}",
            fmt_bps(sys.net_rx_bps),
            fmt_bps(sys.net_tx_bps)
        )
        .into(),
    );

    let gpu_pct = primary_gpu.map(|g| g.utilization_pct).or(sys.gpu_pct);
    ui.set_gpu_value(
        gpu_pct
            .map(|v| format!("{v:.1}%"))
            .unwrap_or_else(|| "N/A".to_string())
            .into(),
    );
    ui.set_gpu_sub(format_gpu_card_sub(sys, primary_gpu).into());

    if let Some(gpu) = primary_gpu {
        ui.set_gpu_strip_visible(true);
        ui.set_gpu_name(gpu.name.clone().into());
        ui.set_gpu_vram_text(
            if gpu.vram_total_bytes > 0 {
                format!(
                    "{} / {}",
                    fmt_bytes(gpu.vram_used_bytes),
                    fmt_bytes(gpu.vram_total_bytes)
                )
            } else {
                String::new()
            }
            .into(),
        );
        ui.set_gpu_temp_text(
            gpu.temp_c
                .map(|t| match gpu.temp_hotspot_c {
                    Some(hs) => format!("{t:.0}°C (HS {hs:.0}°C)"),
                    None => format!("{t:.0}°C"),
                })
                .unwrap_or_default()
                .into(),
        );
        ui.set_gpu_power_text(
            gpu.power_w
                .map(|w| match gpu.power_limit_w {
                    Some(lim) if lim > 0.0 => format!("{w:.0} / {lim:.0} W"),
                    _ => format!("{w:.0} W"),
                })
                .unwrap_or_default()
                .into(),
        );
        ui.set_gpu_clocks_text(
            match (gpu.clock_core_mhz, gpu.clock_mem_mhz) {
                (Some(c), Some(m)) => format!("{c} / {m} MHz"),
                (Some(c), None) => format!("{c} MHz"),
                _ => String::new(),
            }
            .into(),
        );
        ui.set_gpu_fan_text(
            gpu.fan_speed_pct
                .map(|f| match gpu.fan_rpm {
                    Some(rpm) => format!("{f:.0}% ({rpm} RPM)"),
                    None => format!("{f:.0}%"),
                })
                .unwrap_or_default()
                .into(),
        );
        let mut eng = Vec::new();
        if let Some(v) = gpu.engine_3d_pct {
            eng.push(format!("3D {v:.0}%"));
        }
        if let Some(v) = gpu.engine_video_decode_pct {
            eng.push(format!("Dec {v:.0}%"));
        }
        if let Some(v) = gpu.engine_copy_pct {
            eng.push(format!("Copy {v:.0}%"));
        }
        ui.set_gpu_engines_text(eng.join(" · ").into());
    } else {
        ui.set_gpu_strip_visible(false);
    }

    let mut missing_icons = Vec::new();
    if state.inspected_ts_ms.is_some() {
        let rows = build_inspected_rows(
            &state.inspected_apps,
            &state.monitor_search,
            &state.rules,
            &state.icon_store,
        );
        for r in &rows {
            let id = r.binary_id as i64;
            if id > 0 && state.icon_requested.insert(id) {
                missing_icons.push(id);
            }
        }
        ui.set_processes(ModelRc::new(VecModel::from(rows)));
    } else {
        ui.set_process_count(snap.processes.len() as i32);
        let rows = build_process_rows(
            &snap.processes,
            state.active_tab,
            &state.monitor_search,
            &state.rules,
            &state.icon_store,
        );
        for r in &rows {
            let id = r.binary_id as i64;
            if id > 0 && state.icon_requested.insert(id) {
                missing_icons.push(id);
            }
        }
        ui.set_processes(ModelRc::new(VecModel::from(rows)));
    }

    if !missing_icons.is_empty() {
        let _ = cmd_tx.send(WorkerCmd::FetchIcons(missing_icons));
    }

    update_chart_only(ui, state, true);
}

fn apply_binaries_to_ui(ui: &AppWindow, state: &mut SharedUiState, cmd_tx: &mpsc::Sender<WorkerCmd>) {
    let disabled_paths: HashSet<&str> = state
        .rules
        .iter()
        .filter(|r| r.enabled && r.action == "disable")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();
    let blocked_paths: HashSet<&str> = state
        .rules
        .iter()
        .filter(|r| r.enabled && r.action == "block_network")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();

    let mut missing_icons = Vec::new();
    let rows: Vec<BinaryRow> = state
        .binaries
        .iter()
        .filter(|b| {
            state.apps_search.is_empty()
                || b.name.to_lowercase().contains(&state.apps_search)
                || b.path.to_lowercase().contains(&state.apps_search)
        })
        .take(250)
        .map(|b| {
            let icon_opt = state.icon_store.get_image(b.id);
            if icon_opt.is_none() && state.icon_requested.insert(b.id) {
                missing_icons.push(b.id);
            }
            BinaryRow {
                binary_id: b.id as i32,
                name: b.name.clone().into(),
                path: b.path.clone().into(),
                signer: if b.is_signed {
                    b.signer_cn
                        .clone()
                        .unwrap_or_else(|| "Signed".to_string())
                } else {
                    "Unsigned".to_string()
                }
                .into(),
                is_signed: b.is_signed,
                has_icon: icon_opt.is_some(),
                icon: icon_opt.unwrap_or_default(),
                last_seen: fmt_ts_ms(b.last_seen_ms).into(),
                is_disabled: disabled_paths.contains(b.path.as_str()),
                is_net_blocked: blocked_paths.contains(b.path.as_str()),
            }
        })
        .collect();
    if !missing_icons.is_empty() {
        let _ = cmd_tx.send(WorkerCmd::FetchIcons(missing_icons));
    }
    ui.set_binary_count(rows.len() as i32);
    ui.set_binaries(ModelRc::new(VecModel::from(rows)));
}

fn apply_events_to_ui(ui: &AppWindow, state: &SharedUiState) {
    let rows: Vec<EventRow> = state
        .events
        .iter()
        .filter(|ev| match state.event_severity_filter {
            1 => ev.severity == Severity::Info,
            2 => ev.severity == Severity::Notice,
            3 => ev.severity == Severity::Warning,
            4 => ev.severity == Severity::Critical,
            _ => true,
        })
        .take(250)
        .map(|ev| EventRow {
            time_text: fmt_ts_ms(ev.ts_ms).into(),
            severity: match ev.severity {
                Severity::Info => "info",
                Severity::Notice => "notice",
                Severity::Warning => "warning",
                Severity::Critical => "critical",
            }
            .into(),
            event_type: format!("{:?}", ev.event_type).into(),
            summary: ev.summary.clone().into(),
        })
        .collect();
    ui.set_events(ModelRc::new(VecModel::from(rows)));
}

fn apply_alerts_to_ui(ui: &AppWindow, state: &SharedUiState) {
    ui.set_alerts_enabled(state.alert_config.enabled);
    ui.set_alerts_dnd(state.alert_config.do_not_disturb);
    ui.set_alerts_native_toasts(state.alert_config.native_windows_toasts);

    let mode_rows: Vec<AlertModeRow> = ALERT_MODE_LABELS
        .iter()
        .map(|(k, label)| {
            let mode = match state.alert_config.modes.get(*k).copied() {
                Some(AlertMode::ShowAlert) => "show_alert",
                Some(AlertMode::LogOnly) => "log_only",
                Some(AlertMode::Disabled) | None => "disabled",
            };
            AlertModeRow {
                key: (*k).into(),
                label: (*label).into(),
                mode: mode.into(),
            }
        })
        .collect();
    ui.set_alert_modes(ModelRc::new(VecModel::from(mode_rows)));

    let bin_by_path: HashMap<&str, i64> = state
        .binaries
        .iter()
        .map(|b| (b.path.as_str(), b.id))
        .collect();
    let rule_rows: Vec<RuleRow> = state
        .rules
        .iter()
        .filter(|r| r.enabled)
        .map(|r| {
            let bin_id = r
                .binary_path
                .as_deref()
                .and_then(|p| bin_by_path.get(p).copied())
                .unwrap_or(0);
            RuleRow {
                binary_id: bin_id as i32,
                name: r.name.clone().into(),
                path: r.binary_path.clone().unwrap_or_default().into(),
                action: r.action.clone().into(),
            }
        })
        .collect();
    ui.set_rules(ModelRc::new(VecModel::from(rule_rows)));
}

fn apply_settings_to_ui(ui: &AppWindow, state: &SharedUiState) {
    ui.set_per_device_metrics(state.per_device.enabled);
    ui.set_close_to_tray(state.close_to_tray);
    ui.set_launch_at_startup(state.launch_at_startup);
    if let Some(h) = &state.health {
        ui.set_service_version(format!("v{}", h.version).into());
        ui.set_service_uptime(fmt_uptime(h.uptime_secs).into());
        ui.set_service_rows(
            format!(
                "{} sys · {} app · {} binaries · {} events",
                h.sys_1s_rows, h.app_1s_rows, h.binary_count, h.event_count
            )
            .into(),
        );
        ui.set_service_data_dir(h.data_dir.clone().into());
    }
}

fn update_chart_only(ui: &AppWindow, state: &mut SharedUiState, force: bool) {
    let view_end_ms = state.live_end_ms();
    let span_ms = state.range_span_ms();
    let view_start_ms = view_end_ms - span_ms;

    let Some(snap) = state.latest.as_ref() else {
        return;
    };
    let sys = &snap.system;
    let gpu_idx = state
        .selected_gpu_idx
        .min(snap.gpus.len().saturating_sub(1));
    let primary_gpu = snap.gpus.get(gpu_idx);
    let gpu_pct = primary_gpu.map(|g| g.utilization_pct).or(sys.gpu_pct);
    let mem_pct = if sys.mem_total_bytes > 0 {
        (sys.mem_used_bytes as f64 / sys.mem_total_bytes as f64) * 100.0
    } else {
        0.0
    };

    let mut series = Vec::with_capacity(state.history.len());
    let mut max_y = 0.0f32;
    let using_disk_dev = state.active_tab == 2 && !state.selected_disk.is_empty();
    let using_net_dev = state.active_tab == 3 && !state.selected_net_if.is_empty();

    if using_disk_dev {
        for d in &state.disk_history {
            let v = (d.read_bps + d.write_bps) as f32;
            if (d.ts_ms as f64) >= view_start_ms - 2000.0 && v > max_y {
                max_y = v;
            }
            series.push((d.ts_ms, v));
        }
    } else if using_net_dev {
        for n in &state.net_history {
            let v = (n.rx_bps + n.tx_bps) as f32;
            if (n.ts_ms as f64) >= view_start_ms - 2000.0 && v > max_y {
                max_y = v;
            }
            series.push((n.ts_ms, v));
        }
    } else {
        for s in &state.history {
            let v = match state.active_tab {
                0 => s.cpu_pct,
                1 => {
                    if s.mem_total_bytes > 0 {
                        (s.mem_used_bytes as f32 / s.mem_total_bytes as f32) * 100.0
                    } else {
                        0.0
                    }
                }
                2 => (s.disk_read_bps + s.disk_write_bps) as f32,
                3 => (s.net_rx_bps + s.net_tx_bps) as f32,
                _ => s.gpu_pct.unwrap_or(0.0),
            };
            if (s.ts_ms as f64) >= view_start_ms - 2000.0 && v > max_y {
                max_y = v;
            }
            series.push((s.ts_ms, v));
        }
    }

    let is_pct = matches!(state.active_tab, 0 | 1 | 4);
    let nice_max = if is_pct {
        if max_y <= 20.0 {
            25.0
        } else if max_y <= 45.0 {
            50.0
        } else if max_y <= 75.0 {
            80.0
        } else {
            100.0
        }
    } else {
        (max_y * 1.18).max(1024.0)
    };

    if state.display_max_y <= 0.0 || (nice_max - state.display_max_y).abs() < 0.5 {
        state.display_max_y = nice_max;
    } else {
        state.display_max_y += (nice_max - state.display_max_y) * 0.25;
        state.chart_dirty = true;
    }
    let effective_max = state.display_max_y;

    // Update hover readout text
    if let Some(hx) = state.hover_x_frac {
        let hover_ts = view_start_ms + (hx as f64) * span_ms;
        let val = sample_value_at(&series, hover_ts);
        let val_txt = match val {
            Some(v) if is_pct => format!("{v:.1}%"),
            Some(v) => fmt_bps(v.round().max(0.0) as u64),
            None => "—".to_string(),
        };
        ui.set_chart_hover_text(
            format!("{} · {val_txt}", fmt_time_only(hover_ts.round() as i64)).into(),
        );
    } else {
        ui.set_chart_hover_text(SharedString::new());
    }

    let pixel_dx = ((view_end_ms - state.last_chart_end_ms) / span_ms * 880.0).abs();
    if !force && !state.chart_dirty && pixel_dx < 0.4 {
        return;
    }
    state.last_chart_end_ms = view_end_ms;
    state.chart_dirty = false;

    let span = state.range_label();
    let (title, live_readout) = match state.active_tab {
        0 => (format!("CPU Usage (Last {span})"), format!("{:.1}%", sys.cpu_pct)),
        1 => (format!("Memory Usage (Last {span})"), format!("{mem_pct:.1}%")),
        2 => {
            if using_disk_dev {
                let d_bps = snap
                    .disks
                    .iter()
                    .find(|d| d.disk_id == state.selected_disk)
                    .map(|d| d.read_bps + d.write_bps)
                    .unwrap_or(0);
                (
                    format!("Disk {} (Last {span})", state.selected_disk),
                    fmt_bps(d_bps),
                )
            } else {
                (
                    format!("Disk Activity (Last {span})"),
                    fmt_bps(sys.disk_read_bps + sys.disk_write_bps),
                )
            }
        }
        3 => {
            if using_net_dev {
                let n_bps = snap
                    .interfaces
                    .iter()
                    .find(|n| n.if_id == state.selected_net_if)
                    .map(|n| n.rx_bps + n.tx_bps)
                    .unwrap_or(0);
                (
                    format!("Adapter {} (Last {span})", state.selected_net_if),
                    fmt_bps(n_bps),
                )
            } else {
                (
                    format!("Network Activity (Last {span})"),
                    fmt_bps(sys.net_rx_bps + sys.net_tx_bps),
                )
            }
        }
        _ => (
            format!("GPU Activity (Last {span})"),
            gpu_pct
                .map(|v| format!("{v:.1}%"))
                .unwrap_or_else(|| "N/A".to_string()),
        ),
    };
    ui.set_chart_title(title.into());
    ui.set_chart_live_readout(live_readout.into());
    ui.set_y_max_label(format_axis_val(effective_max, is_pct).into());
    ui.set_y_mid_label(format_axis_val(effective_max * 0.5, is_pct).into());
    ui.set_y_zero_label(if is_pct { "0%" } else { "0 B/s" }.into());

    let pin_ts: Vec<i64> = state.pins.iter().map(|p| p.ts_ms).collect();
    let overlay = ChartOverlay {
        pin_timestamps_ms: &pin_ts,
        hover_x_frac: state.hover_x_frac,
        inspected_ts_ms: state.inspected_ts_ms,
    };

    let img = render_stepped_chart(
        &series,
        view_start_ms,
        view_end_ms,
        880,
        150,
        effective_max,
        state.theme_preset.chart_colors(state.accent),
        &overlay,
    );
    ui.set_chart_image(img);
}

fn sample_value_at(series: &[(i64, f32)], ts_ms: f64) -> Option<f32> {
    if series.is_empty() {
        return None;
    }
    let idx = series.partition_point(|&(t, _)| (t as f64) <= ts_ms);
    if idx == 0 {
        Some(series[0].1)
    } else {
        Some(series[idx - 1].1)
    }
}

fn format_gpu_card_sub(sys: &SystemSample, gpu: Option<&GpuDeviceSample>) -> String {
    let temp = gpu.and_then(|g| g.temp_c).or(sys.temp_gpu_c);
    let used = gpu
        .map(|g| g.vram_used_bytes)
        .or(sys.gpu_vram_used_bytes)
        .unwrap_or(0);
    let total = gpu
        .map(|g| g.vram_total_bytes)
        .or(sys.gpu_vram_total_bytes)
        .unwrap_or(0);
    let mut parts = Vec::new();
    if let Some(t) = temp {
        parts.push(format!("{t:.0}°C"));
    }
    if total > 0 {
        parts.push(format!("{} / {}", fmt_bytes(used), fmt_bytes(total)));
    }
    if parts.is_empty() {
        "GPU utilization".to_string()
    } else {
        parts.join(" · ")
    }
}

struct ProcGroup {
    binary_id: i64,
    name: String,
    path: String,
    signer: String,
    is_signed: bool,
    cpu_pct: f32,
    mem_bytes: u64,
    disk_bps: u64,
    net_bps: u64,
    gpu_pct: f32,
    gpu_vram_bytes: u64,
    instances: i32,
}

fn build_process_rows(
    processes: &[RunningProcess],
    active_tab: i32,
    search_lower: &str,
    rules: &[AppRule],
    icon_store: &IconStore,
) -> Vec<ProcessRow> {
    let disabled_paths: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled && r.action == "disable")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();
    let blocked_paths: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled && r.action == "block_network")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();

    let mut map: HashMap<i64, ProcGroup> = HashMap::new();
    for p in processes {
        let entry = map.entry(p.binary_id).or_insert_with(|| ProcGroup {
            binary_id: p.binary_id,
            name: p
                .display_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&p.name)
                .to_string(),
            path: p.path.clone(),
            signer: if p.is_signed {
                p.signer_cn.clone().unwrap_or_else(|| "Signed".to_string())
            } else {
                "Unsigned".to_string()
            },
            is_signed: p.is_signed,
            cpu_pct: 0.0,
            mem_bytes: 0,
            disk_bps: 0,
            net_bps: 0,
            gpu_pct: 0.0,
            gpu_vram_bytes: 0,
            instances: 0,
        });
        entry.cpu_pct += p.cpu_pct;
        entry.mem_bytes = entry.mem_bytes.saturating_add(p.mem_bytes);
        entry.disk_bps = entry
            .disk_bps
            .saturating_add(p.disk_read_bps)
            .saturating_add(p.disk_write_bps);
        entry.net_bps = entry
            .net_bps
            .saturating_add(p.net_rx_bps)
            .saturating_add(p.net_tx_bps);
        entry.gpu_pct += p.gpu_pct.unwrap_or(0.0);
        entry.gpu_vram_bytes = entry
            .gpu_vram_bytes
            .saturating_add(p.gpu_vram_bytes.unwrap_or(0));
        entry.instances += 1;
    }

    let mut groups: Vec<ProcGroup> = map
        .into_values()
        .filter(|g| {
            search_lower.is_empty()
                || g.name.to_lowercase().contains(search_lower)
                || g.path.to_lowercase().contains(search_lower)
        })
        .collect();

    groups.sort_by(|a, b| match active_tab {
        1 => b.mem_bytes.cmp(&a.mem_bytes),
        2 => b.disk_bps.cmp(&a.disk_bps),
        3 => b.net_bps.cmp(&a.net_bps),
        4 => b
            .gpu_pct
            .total_cmp(&a.gpu_pct)
            .then_with(|| b.gpu_vram_bytes.cmp(&a.gpu_vram_bytes)),
        _ => b.cpu_pct.total_cmp(&a.cpu_pct),
    });

    groups
        .into_iter()
        .take(80)
        .map(|g| {
            let is_disabled = disabled_paths.contains(g.path.as_str());
            let is_net_blocked = blocked_paths.contains(g.path.as_str());
            let icon_opt = icon_store.get_image(g.binary_id);
            ProcessRow {
                binary_id: g.binary_id as i32,
                name: g.name.into(),
                path: g.path.into(),
                signer: g.signer.into(),
                is_signed: g.is_signed,
                has_icon: icon_opt.is_some(),
                icon: icon_opt.unwrap_or_else(Image::default),
                cpu_text: format!("{:.1}%", g.cpu_pct).into(),
                mem_text: fmt_bytes(g.mem_bytes).into(),
                disk_text: fmt_bps(g.disk_bps).into(),
                net_text: fmt_bps(g.net_bps).into(),
                gpu_text: format!("{:.1}%", g.gpu_pct).into(),
                vram_text: fmt_bytes(g.gpu_vram_bytes).into(),
                instances: g.instances,
                is_disabled,
                is_net_blocked,
            }
        })
        .collect()
}

fn build_inspected_rows(
    apps: &[AppAggregate],
    search_lower: &str,
    rules: &[AppRule],
    icon_store: &IconStore,
) -> Vec<ProcessRow> {
    let disabled_paths: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled && r.action == "disable")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();
    let blocked_paths: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled && r.action == "block_network")
        .filter_map(|r| r.binary_path.as_deref())
        .collect();

    apps.iter()
        .filter(|a| {
            search_lower.is_empty()
                || a.name.to_lowercase().contains(search_lower)
                || a.path.to_lowercase().contains(search_lower)
        })
        .map(|a| {
            let icon_opt = icon_store.get_image(a.binary_id);
            ProcessRow {
                binary_id: a.binary_id as i32,
                name: a.name.clone().into(),
                path: a.path.clone().into(),
                signer: if a.is_signed {
                    a.signer_cn
                        .clone()
                        .unwrap_or_else(|| "Signed".to_string())
                } else {
                    "Unsigned".to_string()
                }
                .into(),
                is_signed: a.is_signed,
                has_icon: icon_opt.is_some(),
                icon: icon_opt.unwrap_or_else(Image::default),
                cpu_text: format!("{:.1}%", a.avg_cpu_pct).into(),
                mem_text: fmt_bytes(a.avg_mem_bytes).into(),
                disk_text: fmt_bytes(a.total_disk_read_bytes + a.total_disk_write_bytes).into(),
                net_text: fmt_bytes(a.total_net_rx_bytes + a.total_net_tx_bytes).into(),
                gpu_text: format!("{:.1}%", a.avg_gpu_pct).into(),
                vram_text: fmt_bytes(a.max_gpu_vram_bytes).into(),
                instances: 1,
                is_disabled: disabled_paths.contains(a.path.as_str()),
                is_net_blocked: blocked_paths.contains(a.path.as_str()),
            }
        })
        .collect()
}

fn format_axis_val(val: f32, is_pct: bool) -> String {
    if is_pct {
        format!("{val:.0}%")
    } else {
        fmt_bps(val.round().max(0.0) as u64)
    }
}

fn fmt_ts_ms(ts_ms: i64) -> String {
    match Local.timestamp_millis_opt(ts_ms).single() {
        Some(dt) => dt.format("%m-%d %H:%M:%S").to_string(),
        None => "—".to_string(),
    }
}

fn fmt_time_only(ts_ms: i64) -> String {
    match Local.timestamp_millis_opt(ts_ms).single() {
        Some(dt) => dt.format("%H:%M:%S").to_string(),
        None => "—".to_string(),
    }
}

fn fmt_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

fn fmt_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn fmt_bps(bps: u64) -> String {
    format!("{}/s", fmt_bytes(bps))
}

#[cfg(test)]
mod open_files_summary_tests {
    use super::format_open_files_summary;
    use opencontrol_common::{OpenFileEntry, OpenFilesResponse};

    fn entry(path: &str, dir: bool) -> OpenFileEntry {
        OpenFileEntry {
            pid: 1,
            path: path.into(),
            is_directory: dir,
            can_read: true,
            can_write: false,
            can_delete: false,
            handle_count: 1,
            file_size: None,
        }
    }

    #[test]
    fn summary_hides_system_and_directories_and_notes_denied() {
        let resp = OpenFilesResponse {
            pids_inspected: 2,
            access_denied_pids: vec![9],
            files: vec![
                entry(r"C:\Users\me\a.txt", false),
                entry(r"C:\Windows\System32\x.dll", false),
                entry(r"C:\Users\me", true),
            ],
            truncated: false,
            is_elevated: false,
        };
        let s = format_open_files_summary(&resp);
        assert!(s.starts_with("Open files: 1 across 2 process(es)"));
        assert!(s.contains(r"C:\Users\me\a.txt"));
        assert!(!s.contains("System32"));
        assert!(s.contains("need Administrator rights"));
    }
}
