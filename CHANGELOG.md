# Changelog

All notable changes to OpenControl will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.7.0] - 2026-12-14

### Added
- **Open files, live file activity and file access history (#8)** in the Full UI's **Accessed Files** dialog:
  - **Open Files** lists the file handles an app holds right now (user-mode handle table, no driver).
  - **Live Activity** shows what the app is reading, writing, creating, deleting or renaming as it happens (kernel ETW `FileIo`; needs the service to run as Administrator).
  - **History** (opt-in, **Settings → Rules & Data → File access history**) keeps a local log of file access per app. It is recorded in 1-second event-time buckets, so selecting a moment on the timeline shows what the app touched at that moment. Scopes: Now (auto-refreshing), Selected moment, Last hour / 24 hours / 7 days, All time. Retention is 1–365 days (default 7); the log can be cleared at any time. Stored locally in `events.db` (`file_access_history`); the service's own process is never recorded. New API: `GET`/`DELETE /api/v1/file-history`, `GET /api/v1/file-history/status`, `PUT /api/v1/file-history/config`.
- **Compressed older metrics.** Per-app history older than `archive_after_minutes` (default 120, minimum 30, `0` turns it off) is moved into columnar zstd chunks in `metrics.db`, about 27x smaller for the 1-second tier. Queries read hot and archived data together and return identical results; archived chunks expire with their tier's retention.
- New dependency: [`zstd`](https://github.com/gyscos/zstd-rs) (credited in `THIRD_PARTY_NOTICES.md` and Settings).

### Changed
- **Smaller `metrics.db`.** The per-app metric tables use a compact layout (`WITHOUT ROWID`, percentages stored as integer hundredths, fewer secondary indexes), about 40% smaller on a real database, and the file is switched to incremental auto-vacuum so freed space is returned to the OS.
- **Process and system metrics now follow Windows Task Manager** more closely (#11).
- **UI:** migrated to `material_ui` (requires Flutter 3.47+ / Dart 3.13+ to build from source).

### Fixed
- The Accessed Files card showed the previous app's files after selecting a different process until refreshed.
- The process list disappeared while the window was unfocused.
- Several robustness fixes in the file recorder: failed database writes are retried instead of dropped, a trace whose consumer thread dies is reported as stopped and restarted, "Clear history" can no longer be undone by a pending flush, and the retention setting can't re-enable a just-disabled recorder.

### Upgrade notes
- **Databases migrate one way.** `metrics.db` goes to schema version 7 and `events.db` to version 1 on first start; the first start also runs a one-time compaction of `metrics.db`, so it can take a moment on a large database. An older build can't use a database a 0.7.0 build has already migrated. Back up `%LOCALAPPDATA%\OpenControl` first if you may want to go back.
- Recording file access history requires running the service elevated; without it the setting stays on but nothing is captured.

## [0.6.0] - 2026-12-04

### Added
- **`OpenControl Lite` Full Feature Parity (`crates/opencontrol-lite`)**:
  - Full 5-screen navigation (**Monitor, Apps, Events, Alerts & Rules, Settings**) with a non-blocking background worker thread.
  - Collapsible **App Inspector & Process Controls** (Kill, CPU Priority, Firewall Block/Unblock, Disable/Re-enable, Open File Location) plus binary metadata (Publisher, Version, File Size, SHA-256) and recent binary events.
  - Interactive chart hover crosshair + click-to-inspect historical moments (`/api/v1/history/apps`) + timeline pin markers (`/api/v1/pins`) + Time Range selector (`1m`, `5m`, `30m`, `6h`, `24h`).
  - Per-disk (`/api/v1/history/disks`), per-NIC (`/api/v1/history/network-interfaces`), and multi-GPU selectors.
  - Lazy-loaded 16×16 app executable icons (`/api/v1/binaries/{id}/icon`) in Monitor and Apps tables.
  - All 6 theme presets (`Midnight Indigo`, `Obsidian Emerald`, `Nord Frost`, `Catppuccin Mocha`, `Carbon OLED`, `Daylight Clean`) and 6 accent colors synced with `ui_settings.json`.
  - Native Win32 System Tray (`Shell_NotifyIconW`) with Show / Switch to Full UI / Quit menu, Close-to-Tray (`lite_close_to_tray`), `--minimized`, and Windows Startup (`HKCU\...\Run`) toggle.

### Fixed
- **Smooth Anti-Aliased Lite Chart**: Eliminated Lite UI chart jitter and lag via monotonic EMA clock scrolling, precomputed row heat-gradient LUTs with integer alpha blending, sub-pixel anti-aliased strokes, smooth Y-axis lerping, and `< 0.4px` pixel-threshold skipping.
- **CI Storage Test Stability**: Relaxed debug `inc_rollup` storage test budget in `storage_tests.rs` to prevent timing flakes on shared CI runners.

## [0.5.0] - 2026-12-04

### Added
- **Dual-UI Architecture — `OpenControl Lite` (Rust + Slint)**: Ships a standalone ultra-lightweight `opencontrol-lite.exe` alongside the Flutter Full UI (`opencontrol_ui.exe`) and `opencontrol-service.exe`, with both **CPU Software (`0% GPU` Gaming Mode, default)** and **FemtoVG GPU** renderer backends, live 1 Hz / 15 / 30 / 60 fps stepped heat-gradient charts, GPU telemetry strip, top-60 grouped live process table, self resource usage badge (`Self: CPU · RAM · GPU · VRAM`), and automatic background startup of co-located `opencontrol-service.exe`.
- **1-Click Dual-UI Switching & Shortcuts**: Added **Switch to Lite UI** and **Lite UI hardware acceleration (FemtoVG GPU)** controls in Flutter **Settings → General → Performance & Gaming** (plus a quick-switch title bar button when co-located), an in-app **Full UI** switch and `CPU · 0% GPU` ↔ `GPU · FemtoVG` renderer toggle in `OpenControl Lite`, and `OpenControl Lite` Start Menu / optional Desktop shortcuts in Inno Setup.

### Changed
- **Packaging & Credits**: Updated `scripts/stage_release.ps1`, `installer/opencontrol.iss` (including `opencontrol-lite.exe` cleanup in `StopRunningOpenControl`), `THIRD_PARTY_NOTICES.md`, and in-app credits for Slint (`GPL-3.0-only`).

## [0.4.4] - 2026-12-04

### Changed
- **Zero-visual-loss chart GPU & CPU rendering optimizations (#10)**:
  - Replaced `canvas.saveLayer` + `BlendMode.dstIn` in `_SteppedTimelinePainter` with a lightweight 28px surface-color left-edge gradient overlay, eliminating full-chart offscreen GPU framebuffer passes on every repaint.
  - Added spike-preserving sub-pixel column decimation (`decimateChartPoints`) and raised the Bezier corner threshold (`dx >= 4.0 && |dy| >= 3.0`) to avoid tessellating thousands of invisible sub-pixel curves.
  - Cached axis `TextPainter`s and chart heat-gradient `Shader`s across frames.
  - Isolated `MonitorScreen` metric cards and process table with `RepaintBoundary` and paused live process table rebuilds/sorting when the window is minimized or hidden.

## [0.4.3] - 2026-12-04

### Added
- **Gaming Mode (Disable Hardware Acceleration) & Low-Power GPU Preference (#9)**: Added a **Disable hardware acceleration (Gaming Mode)** toggle in **Settings → General** (with 1-click **Restart OpenControl**) that sets Flutter's `enable-software-rendering` switch in `main.cpp` for `0%` UI GPU usage and `~0 MB` VRAM, and defaults hardware-accelerated launches to `GpuPreference::LowPowerPreference` on dual-GPU systems.
- **Configurable Chart Refresh Rate (#7)**: Added **Chart refresh rate** selector (`1 Hz Gaming / Power Saver`, `15 fps Balanced` default, `30 fps Smooth`, `Native 60+ fps`) in **Settings → General**, persisted to `ui_settings.json`.

### Changed
- **`TimelineChart` GPU & CPU optimizations (#7)**: Added adaptive frame pacing with `< 0.5px` horizontal pixel-threshold skipping, automatic `WidgetsBindingObserver` ticker pause when minimized/hidden, and `RepaintBoundary` decoupling of `_MiniScrubberPainter` and range timestamps from the live animation ticker.

## [0.4.2] - 2026-12-04

### Fixed
- **History API `TimeoutException` (`OPENCONTROL-2`, `OPENCONTROL-4`)**: Increased `OpenControlApiClient` timeout for `/history/system`, `/history/disks`, `/history/network-interfaces`, `/history/gpus`, and `/history/apps` from 6s to 20s, and added a single automatic retry on transient `TimeoutException` in `MonitorController._fetchHistoryAndPins` and `MonitorController.inspectMoment`.
- **`401 Unauthorized` retry hardening (`OPENCONTROL-3`)**: Added a 150ms pause before reloading `auth.token` and retrying `401` responses in `_getJson`, `_postJson`, and `_putJson` so mid-restart token rotation completes cleanly.

## [0.4.1] - 2026-12-04

### Fixed
- **Installer & auto-updater `Access is denied` (code 5) when replacing elevated `opencontrol-service.exe`**: Both the Inno Setup installer (`StopRunningOpenControl`) and the in-app updater (`UpdateService.downloadAndInstall`) now send an authenticated `POST /api/v1/service/shutdown` request and wait for `opencontrol-service.exe` to exit cleanly before replacing files, avoiding UAC `taskkill` failures when the service is running as Administrator.

## [0.4.0] - 2026-12-04

### Added
- **Zero-driver multi-GPU telemetry & pluggable sensor backends**: Added DXGI 1.4 physical adapter discovery, 5-counter PDH GPU engine (`3D`, `Copy`, `VideoDecode`, `VideoEncode`, `Compute`) and adapter/per-process VRAM & shared memory sampling, plus dynamic user-mode vendor backends (`NvmlBackend` for NVIDIA, `AdlBackend` for AMD, `IgclBackend` for Intel) behind a pluggable `GpuSensorBackend` trait with clean `Drop` handle release.
- **CPU thermal collection**: Wired `ThermalCollector` into `SystemCollector` to populate `temp_cpu_c` alongside GPU edge/hotspot temperatures.
- **GPU metrics storage & history API**: Added forward-only `metrics.db` `PRAGMA user_version = 4` migration (`gpu_metrics_{1s,10s,1m}` tables, VRAM/power columns on `sys_metrics_*` and `app_metrics_*`), `10s`/`1m` rollups and retention pruning, `GET /api/v1/history/gpus`, and `SortMetric::Gpu` / `SortMetric::GpuVram` app queries.
- **Rich GPU Monitor UI**: Upgraded the GPU metric card subtitle (`Temp · VRAM`), added multi-GPU selector pills, theme-aware **GPU Telemetry Strip** (VRAM progress bar, shared memory, edge/hotspot temp, power/limit W, core/memory clocks, fan %/RPM, engine breakdown pills), GPU & VRAM process table columns, and a **VRAM** tile in `AppInspectorDrawer`.

### Changed
- **SQLite & service write-path optimizations**: Added in-memory `BinaryCache` with batched 60s `touch_binaries_batch` and `checkpoint_metadata_wal`, unified single-transaction `insert_tick_metrics`, atomic `StatsCache` for `/api/v1/health` row counts, tuned WAL pragmas (`cache_size=-16384`, `temp_store=MEMORY`), and forward-only `user_version = 5` migration dropping redundant single-column `*_ts` indexes covered by composite primary keys.

### Fixed
- **GPU tab hover tooltip & app sorting**: Ranked and displayed `avgGpuPct` and `avgGpuVramBytes` on the GPU tab instead of falling back to CPU metrics.
- **Responsive GPU tab layout**: Scaled chart height and kept the GPU telemetry strip single-row horizontally scrollable at compact/medium heights to prevent `RenderFlex` overflows across all themes.

## [0.3.2] - 2026-12-02

### Fixed
- **Startup `auth.token` clobber race (401 after Windows restart)**: `opencontrol-service.exe` now binds `127.0.0.1:47621` before opening storage or writing `auth.token` (atomically), exiting cleanly on `AddrInUse` so concurrent startup launches never overwrite the active service's token.
- **Restart as Admin & Auto-Admin Task**: Added `--replace` flag to `opencontrol-service.exe`, updated **Run Service as Admin** to stop/replace any stuck instance with an explicit `--data-dir`, reload `auth.token`, and reconnect WebSocket, and updated the Auto-Admin scheduled task to pass `--replace --data-dir` and clean up the redundant `HKCU\Run\OpenControlService` entry.
- **Cold-boot UI startup readiness**: `_ensureBundledServiceRunning()` now passes `--data-dir` and waits up to 3s for the service to bind before initializing the API client.

## [0.3.1] - 2026-12-02

### Added
- **Storage performance tests**: Added `test_query_and_rollup_performance_budget` and 470k-row `test_heavy_storage_query_and_rollup_stress` benchmarks in `opencontrol-storage`.

### Fixed
- **Exact-moment Disk/Network rates**: Paused moment inspection (`Apps at <time>`) and hover tooltips now query the exact active time bucket (`1s` / `10s` / `1m`) and display `B/s` rates so the bottom table matches the top metric card and hover tooltip.
- **Incremental 60s SQLite rollups**: `run_rollup_and_prune` now rolls up only new buckets (`1s -> 10s -> 1m`) instead of scanning all historical rows every minute, eliminating periodic `opencontrol-service.exe` cached-read spikes and query lag.

## [0.3.0] - 2026-12-02

### Added
- **Per-device process attribution (Admin ETW)**: Optional user-mode Windows ETW (`DiskIo` / `TcpIp` / `UdpIp`) collector attributing individual physical drive and network interface I/O to specific processes, with SQLite schema v3 migration, rollups, and pruning.
- **Service Privileges & Auto-Admin**: One-click **Run Service as Admin** (elevates `opencontrol-service.exe` via UAC without closing the UI) and **Install/Uninstall Auto-Admin Service** (Windows Task Scheduler `HighestAvailable` task) in Settings.
- **Monitor Network column**: Added per-process **Network** column and sorting on the Monitor Network tab.
- **Sentry diagnostics**: Added DSN status chip and **Send Test Report** button in Settings (`POST /api/v1/telemetry/test`).

### Fixed
- **Hover tooltip consistency & sorting**: Shows Read/Write (Disk) and Download/Upload (Network) consistently in both "All" and single-device views, and defensively sorts processes by the active metric descending.
- **Timeline click-to-inspect**: Micro-drags (`<= 12px`) on the chart now trigger moment inspection instead of being ignored.
- **Sentry reporting**: Moved Rust `sentry::init` outside `#[tokio::main]`, added `build.rs` (`cargo:rerun-if-env-changed=OPENCONTROL_SENTRY_DSN`) for CI cache invalidation, wired UI `ErrorReportingService.captureError`, and re-synced telemetry config on service reconnect.

## [0.2.1] - 2026-12-01

### Fixed
- **Per-device hover tooltip**: When filtering the Disk or Network chart to a single device, the hover tooltip now shows that device's Read/Write (or Download/Upload) breakdown instead of unrelated system-wide process I/O.
- **Top apps sort query parameter**: Fixed `/api/v1/history/apps` query parameter mismatch (`sort_by` -> `sort`, with `sort_by` accepted as an alias) so Disk, Network, and Memory process lists sort by the active metric instead of falling back to CPU.
- **Hover tooltip I/O rates**: Divided 4-second window totals by 4 when rendering per-process Disk and Network `/s` rates in the chart hover tooltip.

## [0.2.0] - 2026-11-30

### Added
- Optional per-disk and per-network interface telemetry, filtering, device aliases, and exclusions.
- Windows 11 Snap Layouts support and optimized Win32 borderless window resizing.

### Fixed
- Responsive layout improvements across all screens.

## [0.1.1] - 2026-11-30

### Fixed
- Aligned service and UI `auth.token` path for installed builds.

## [0.1.0] - 2026-11-30

### Added
- Initial release of OpenControl system monitor, SQLite history and rollups, privacy & integrity watchers, and Windows installer.
