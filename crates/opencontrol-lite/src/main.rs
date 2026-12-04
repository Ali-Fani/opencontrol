#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chart;
mod client;
mod settings;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use opencontrol_common::{GpuDeviceSample, LiveSnapshot, RunningProcess, SystemSample};
use slint::{ModelRc, Timer, TimerMode, VecModel};

use chart::{ChartColors, render_stepped_chart};
use client::ServiceClient;

slint::include_modules!();

const FPS_MODES: [u32; 4] = [1, 15, 30, 60];
const CHART_VIEW_SPAN_MS: f64 = 60_000.0;

struct SharedUiState {
    history: VecDeque<SystemSample>,
    latest: Option<LiveSnapshot>,
    connected: bool,
    active_tab: i32,
    dark_mode: bool,
    fps_idx: usize,
    last_sample_ts_ms: f64,
    last_sample_at: Option<Instant>,
}

impl Default for SharedUiState {
    fn default() -> Self {
        Self {
            history: VecDeque::new(),
            latest: None,
            connected: false,
            active_tab: 0,
            dark_mode: true,
            fps_idx: 1, // 15 fps default
            last_sample_ts_ms: 0.0,
            last_sample_at: None,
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

    fn live_end_ms(&self) -> f64 {
        if let Some(at) = self.last_sample_at {
            if self.current_fps() > 1 {
                let extra = (at.elapsed().as_secs_f64() * 1000.0).min(1500.0);
                return self.last_sample_ts_ms + extra;
            }
            return self.last_sample_ts_ms;
        }
        Utc::now().timestamp_millis() as f64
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

    let ui = AppWindow::new()?;
    ui.set_dark_mode(loaded_settings.dark_mode);
    ui.set_can_switch_full_ui(sibling_exe("opencontrol_ui.exe").is_some());
    ui.set_renderer_label(
        if use_gpu {
            "GPU · FemtoVG"
        } else {
            "CPU · 0% GPU"
        }
        .into(),
    );

    let state = Arc::new(Mutex::new(SharedUiState {
        dark_mode: loaded_settings.dark_mode,
        ..Default::default()
    }));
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
                    if let (Some(win), Ok(guard)) = (ui_weak_t.upgrade(), st_t.lock()) {
                        update_chart_only(&win, &guard);
                    }
                });
            }
        }
    };

    configure_anim_timer(15);

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        let cfg_timer = configure_anim_timer.clone();
        ui.on_cycle_fps(move || {
            if let Ok(mut guard) = st.lock() {
                guard.fps_idx = (guard.fps_idx + 1) % FPS_MODES.len();
                let fps = guard.current_fps();
                if let Some(win) = ui_weak.upgrade() {
                    win.set_fps_label(guard.fps_label().into());
                    update_chart_only(&win, &guard);
                }
                cfg_timer(fps);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_tab(move |tab| {
            if let Ok(mut guard) = st.lock() {
                guard.active_tab = tab;
                if let Some(win) = ui_weak.upgrade() {
                    apply_state_to_ui(&win, &guard);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_theme(move || {
            if let Ok(mut guard) = st.lock() {
                guard.dark_mode = !guard.dark_mode;
                if let Some(win) = ui_weak.upgrade() {
                    win.set_dark_mode(guard.dark_mode);
                    apply_state_to_ui(&win, &guard);
                }
            }
        });
    }

    ui.on_toggle_renderer(move || {
        let next_gpu = !use_gpu;
        let _ = settings::save_lite_hardware_acceleration(next_gpu);
        if let Ok(exe) = std::env::current_exe() {
            let flag = if next_gpu { "--gpu" } else { "--software" };
            if spawn_detached(&exe, &[flag], false).is_ok() {
                std::process::exit(0);
            }
        }
    });

    ui.on_switch_to_full_ui(move || {
        if let Some(full_exe) = sibling_exe("opencontrol_ui.exe") {
            if spawn_detached(&full_exe, &[], false).is_ok() {
                std::process::exit(0);
            }
        }
    });

    // Background 1 Hz poller thread
    {
        let ui_weak = ui.as_weak();
        let st = state.clone();
        std::thread::spawn(move || {
            let mut client = ServiceClient::new("127.0.0.1:47621");
            let mut seeded_history = false;
            let mut tried_autostart = false;

            loop {
                if !seeded_history {
                    let now_ms = Utc::now().timestamp_millis();
                    if let Ok(hist) = client.get_system_history(now_ms - 300_000, now_ms, 300) {
                        if let Ok(mut guard) = st.lock() {
                            guard.history = hist.into_iter().collect();
                            while guard.history.len() > 300 {
                                guard.history.pop_front();
                            }
                        }
                        seeded_history = true;
                    }
                }

                match client.get_live() {
                    Ok(snap) => {
                        if let Ok(mut guard) = st.lock() {
                            guard.connected = true;
                            guard.last_sample_ts_ms = snap.system.ts_ms as f64;
                            guard.last_sample_at = Some(Instant::now());
                            if guard
                                .history
                                .back()
                                .is_none_or(|last| last.ts_ms < snap.system.ts_ms)
                            {
                                guard.history.push_back(snap.system.clone());
                                while guard.history.len() > 300 {
                                    guard.history.pop_front();
                                }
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
                let _ = slint::invoke_from_event_loop({
                    let ui_weak = ui_weak.clone();
                    move || {
                        if let (Some(win), Ok(guard)) = (ui_weak.upgrade(), st_ui.lock()) {
                            apply_state_to_ui(&win, &guard);
                        }
                    }
                });

                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    ui.run()?;
    Ok(())
}

fn apply_state_to_ui(ui: &AppWindow, state: &SharedUiState) {
    ui.set_connected(state.connected);
    ui.set_active_tab(state.active_tab);

    let Some(snap) = state.latest.as_ref() else {
        return;
    };
    let sys = &snap.system;
    let primary_gpu = snap.gpus.first();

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

    // Metric Cards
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

    // GPU Strip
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

    update_chart_only(ui, state);

    // Group & sort processes
    ui.set_process_count(snap.processes.len() as i32);
    let rows = build_process_rows(&snap.processes, state.active_tab);
    ui.set_processes(ModelRc::new(VecModel::from(rows)));
}

fn update_chart_only(ui: &AppWindow, state: &SharedUiState) {
    let Some(snap) = state.latest.as_ref() else {
        return;
    };
    let sys = &snap.system;
    let primary_gpu = snap.gpus.first();
    let gpu_pct = primary_gpu.map(|g| g.utilization_pct).or(sys.gpu_pct);
    let mem_pct = if sys.mem_total_bytes > 0 {
        (sys.mem_used_bytes as f64 / sys.mem_total_bytes as f64) * 100.0
    } else {
        0.0
    };

    let view_end_ms = state.live_end_ms();
    let view_start_ms = view_end_ms - CHART_VIEW_SPAN_MS;

    let mut series = Vec::with_capacity(state.history.len());
    let mut max_y = 0.0f32;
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

    let (title, live_readout) = match state.active_tab {
        0 => ("CPU Usage (Last 60s)", format!("{:.1}%", sys.cpu_pct)),
        1 => ("Memory Usage (Last 60s)", format!("{mem_pct:.1}%")),
        2 => (
            "Disk Activity (Last 60s)",
            fmt_bps(sys.disk_read_bps + sys.disk_write_bps),
        ),
        3 => (
            "Network Activity (Last 60s)",
            fmt_bps(sys.net_rx_bps + sys.net_tx_bps),
        ),
        _ => (
            "GPU Activity (Last 60s)",
            gpu_pct
                .map(|v| format!("{v:.1}%"))
                .unwrap_or_else(|| "N/A".to_string()),
        ),
    };
    ui.set_chart_title(title.into());
    ui.set_chart_live_readout(live_readout.into());
    ui.set_y_max_label(format_axis_val(nice_max, is_pct).into());
    ui.set_y_mid_label(format_axis_val(nice_max * 0.5, is_pct).into());
    ui.set_y_zero_label(if is_pct { "0%" } else { "0 B/s" }.into());

    let img = render_stepped_chart(
        &series,
        view_start_ms,
        view_end_ms,
        880,
        170,
        nice_max,
        ChartColors::theme(state.dark_mode),
    );
    ui.set_chart_image(img);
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
    name: String,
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

fn build_process_rows(processes: &[RunningProcess], active_tab: i32) -> Vec<ProcessRow> {
    let mut map: HashMap<i64, ProcGroup> = HashMap::new();
    for p in processes {
        let entry = map.entry(p.binary_id).or_insert_with(|| ProcGroup {
            name: p
                .display_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&p.name)
                .to_string(),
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

    let mut groups: Vec<ProcGroup> = map.into_values().collect();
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
        .take(60)
        .map(|g| ProcessRow {
            name: g.name.into(),
            signer: g.signer.into(),
            is_signed: g.is_signed,
            cpu_text: format!("{:.1}%", g.cpu_pct).into(),
            mem_text: fmt_bytes(g.mem_bytes).into(),
            disk_text: fmt_bps(g.disk_bps).into(),
            net_text: fmt_bps(g.net_bps).into(),
            gpu_text: format!("{:.1}%", g.gpu_pct).into(),
            vram_text: fmt_bytes(g.gpu_vram_bytes).into(),
            instances: g.instances,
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
