<div align="center">

<img src="assets/opencontrol_icon.png" alt="OpenControl Logo" width="96" height="96" />

# OpenControl

**100% Free & Open-Source Windows 10/11 System Monitor, Historical Task Manager, Privacy Watcher & Application Controller**

[![CI](https://github.com/Ali-Fani/opencontrol/actions/workflows/ci.yml/badge.svg)](https://github.com/Ali-Fani/opencontrol/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Ali-Fani/opencontrol?color=7C83FF&label=Release&logo=github)](https://github.com/Ali-Fani/opencontrol/releases)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-10B981.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-06B6D4.svg?logo=windows)](https://github.com/Ali-Fani/opencontrol/releases)
[![Backend: Rust](https://img.shields.io/badge/Backend-Rust%202024-F59E0B.svg?logo=rust)](crates/)
[![UI: Flutter](https://img.shields.io/badge/UI-Flutter%20Windows-38BDF8.svg?logo=flutter)](ui/)

</div>

---

> [!NOTE]
> **Zero-Driver-First & 100% FOSS:** OpenControl runs entirely on user-mode Windows APIs—no expensive EV/WHQL-signed `.sys` kernel drivers, no paywalls, and no Developer Mode symlinks required to build from source.

## ✨ Highlights

| | Feature | Details |
| :-: | :--- | :--- |
| 📈 | **60fps Conveyor-Belt Timeline** | Smooth sub-millisecond scrolling across **CPU, Memory, Disk I/O, Network & GPU** with usage heat gradients, drag-to-zoom, mini-scrubber, and **Top-5 Apps Hover Overlay** (`HH:MM:SS`). |
| ⚡ | **Active App Controls** | **Kill**, **Disable**, **Block Network** (`netsh advfirewall`), and **Pin CPU Priority** per application—enforced automatically by the background service. |
| 🛡️ | **Privacy & Integrity Watchers** | Real-time detection for **Webcam**, **Microphone**, **Location**, **Hosts File**, **Startup Apps**, **Browser Extensions**, **New / Updated Binaries**, and **Unsigned Launches**. |
| 🔔 | **Rich Alert Toasts & Snooze** | Hover-to-pause desktop toasts with app icon, PID, publisher/unsigned badge, 1-click **Exclude** / **Kill**, and **Snooze** presets (`15m`, `30m`, `1h`, or `DND`). |
| 🎨 | **6 Desktop Themes** | `Midnight Indigo`, `Obsidian Emerald`, `Nord Frost`, `Catppuccin Mocha`, `Carbon OLED`, and `Daylight Clean` light mode + custom accent colors. |
| 📥 | **System Tray & Auto-Updates** | Native Win32 system tray (`Close to tray`, `Minimize to tray`, `Start minimized`), Windows startup toggle, and built-in **GitHub Releases Auto-Updater**. |
| 🔒 | **Local Security & Opt-In Errors** | Loopback-only (`127.0.0.1:47621`) API protected by a per-boot CSPRNG bearer token (`auth.token`), plus optional, strictly redacted anonymous error reporting. |

---

## 🏗️ Architecture

```mermaid
flowchart LR
    UI["Flutter Windows UI<br/>(Custom Win32 Frame & Tray)"] <-->|"127.0.0.1:47621<br/>Bearer Token + WS/HTTP"| SVC["opencontrol-service<br/>(Axum + Tokio Daemon)"]
    SVC --> COL["opencontrol-collectors<br/>(sysinfo, PDH GPU, Authenticode, Icons, Watchers)"]
    SVC --> CTRL["opencontrol-controls<br/>(Process Kill, Priority, Firewall)"]
    SVC --> DB[("SQLite WAL<br/>metadata.db · metrics.db · events.db<br/>1s → 10s → 1m rollups")]
```

## 📁 Application Structure

```text
opencontrol/
├── crates/
│   ├── opencontrol-common/src/       # Shared config & wire DTOs (config.rs, models.rs)
│   ├── opencontrol-storage/
│   │   ├── src/                      # SQLite WAL DBs, 1s→10s→1m rollups, pruning (db.rs, queries.rs)
│   │   └── tests/storage_tests.rs    # Storage & migration integration tests
│   ├── opencontrol-collectors/src/   # Metrics, GPU PDH, signatures, icons, watchers
│   ├── opencontrol-controls/src/     # Process kill, CPU priority, netsh firewall rules
│   └── opencontrol-service/src/      # Axum HTTP/WS daemon (127.0.0.1:47621) & tick loop
├── ui/
│   ├── lib/
│   │   ├── main.dart, app.dart       # Bootstrap, bundled service launcher, sidebar shell
│   │   ├── models/models.dart        # Dart wire models
│   │   ├── services/                 # api_client.dart, update_service.dart, error_reporting_service.dart
│   │   ├── state/                    # monitor_controller, settings_controller, theme_controller
│   │   ├── screens/                  # monitor, apps, events, alerts, settings
│   │   └── widgets/                  # timeline_chart, custom_title_bar, logo, oc_dropdown, etc.
│   └── windows/runner/flutter_window.cpp  # Native Win32 borderless frame, tray & MethodChannel
├── installer/opencontrol.iss         # Custom Inno Setup Windows x64 installer
├── scripts/                          # stage_release.ps1 & generate_icon.ps1
└── .github/workflows/                # ci.yml (PR/main checks) & release.yml (tag releases)
```

---

## 📦 Installation & Releases

Grab the latest build from [**GitHub Releases**](https://github.com/Ali-Fani/opencontrol/releases):

- **Windows Installer (`OpenControl-Setup-vX.Y.Z-x64.exe`)**: Installs both `opencontrol_ui.exe` and the silent background `opencontrol-service.exe`, with optional Desktop shortcut and Windows Startup registration.
- **Portable Archive (`OpenControl-vX.Y.Z-windows-x64-portable.zip`)**: Extract anywhere and run `opencontrol_ui.exe` (it automatically launches the co-located `opencontrol-service.exe`).

> [!TIP]
> To stage a release locally (portable ZIP + Inno Setup `.exe` + `SHA256SUMS.txt`):
> ```powershell
> pwsh -File scripts/stage_release.ps1 -Version 0.1.0
> ```

---

## 🛠️ Building & Running from Source

### 1. Rust Backend Service
```powershell
cargo test --workspace
cargo run -p opencontrol-service -- --dev
```

### 2. Flutter Windows UI
Make sure **Flutter 3.24+** (with Windows desktop enabled) is installed, then:
```powershell
cd ui
flutter pub get
flutter run -d windows
```

---

## 🤝 Contributing & Documentation

- [CONTRIBUTING.md](CONTRIBUTING.md) — Prerequisites, dev workflow, and PR checklist
- [AGENTS.md](AGENTS.md) — Architecture invariants (DB migrations, wire contracts, Win32 safety, UI rules)
- [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — Open-source libraries and licenses

## 📄 License

GNU General Public License v3.0 (`GPL-3.0-only`). See [LICENSE](LICENSE).
