# OpenControl

**OpenControl** is a Free and Open-Source (`GPL-3.0-only`) Windows 10/11 system performance monitor, historical task manager, privacy watcher, and application controller.

## Architecture (Zero-Driver-First)

OpenControl avoids requiring an expensive EV/WHQL-signed kernel driver so anyone can build, audit, and contribute from source:

- **Backend (`crates/`)**: Rust workspace (`opencontrol-common`, `opencontrol-storage`, `opencontrol-collectors`, `opencontrol-controls`, `opencontrol-service`)
  - Shared-read SQLite WAL databases (`metadata.db`, `metrics.db`, `events.db`) with automatic `1s` → `10s` → `1m` rollups.
  - Native Windows collectors (`sysinfo`, PDH GPU counters, `WinVerifyTrust` + `CryptCAT` + MSIX Authenticode verification, PE `VersionInfo`, SHA-256 caching, `ExtractIconExW` icon cache, and Privacy Watchers for Webcam/Mic/Location/Hosts/Startup/Browser Extensions).
  - Local Axum HTTP + WebSocket API on `127.0.0.1:47621`.
- **Desktop UI (`ui/`)**: Flutter for Windows (zero-native-plugin custom Win32 frame, 60fps conveyor-belt timeline chart, 6 themes, rich alert toasts with timed snooze, and built-in GitHub auto-updater).

## Application Structure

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
│   │   ├── services/                 # api_client.dart, update_service.dart (GitHub updater)
│   │   ├── state/                    # monitor_controller, settings_controller, theme_controller
│   │   ├── screens/                  # monitor, apps, events, alerts, settings
│   │   └── widgets/                  # timeline_chart, custom_title_bar, logo, oc_dropdown, etc.
│   └── windows/runner/flutter_window.cpp  # Native Win32 borderless frame & MethodChannel
├── installer/opencontrol.iss         # Custom Inno Setup Windows x64 installer
├── scripts/stage_release.ps1         # Release build, portable ZIP, installer & SHA256SUMS
└── .github/workflows/                # ci.yml (PR/main checks) & release.yml (tag releases)
```

## Packaging & Installation

- **Windows Installer (`.exe`)**: Built with Inno Setup (`installer/opencontrol.iss`) — installs per-user by default (with optional all-users elevation), bundles both `opencontrol_ui.exe` and `opencontrol-service.exe`, supports optional Windows startup registration, and cleanly handles silent in-place upgrades.
- **Portable ZIP (`.zip`)**: Self-contained `OpenControl-vX.Y.Z-windows-x64-portable.zip` containing the Flutter bundle and `opencontrol-service.exe` (launching `opencontrol_ui.exe` automatically starts the bundled service if it isn't already running).
- **Auto-Updates**: OpenControl checks GitHub Releases (`Settings → About & Credits`) and can download & silently run the latest installer or open the portable archive.

To stage release artifacts locally:
```powershell
pwsh -File scripts/stage_release.ps1 -Version 0.1.0
```

## Building & Running from Source

### 1. Rust Backend Service
```powershell
cargo test --workspace
cargo run -p opencontrol-service -- --dev
```

### 2. Flutter Windows UI
Make sure the Flutter SDK (3.24+) with Windows desktop support is installed, then:
```powershell
cd ui
flutter pub get
flutter run -d windows
```

## Contributing & Documentation
- [CONTRIBUTING.md](CONTRIBUTING.md) — Setup, workflow, and PR checklist
- [AGENTS.md](AGENTS.md) — Architecture invariants (DB migrations, wire contracts, Win32 safety, UI rules)
- [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) — Open-source libraries and licenses

## License
GNU General Public License v3.0 (`GPL-3.0-only`). See [LICENSE](LICENSE).
