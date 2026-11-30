# Contributing to OpenControl

Thank you for helping make **OpenControl** a fast, transparent, 100% Free and Open-Source (`GPL-3.0-only`) Windows system monitor and application controller.

## Core Project Principles

1. **100% FOSS (`GPL-3.0-only`)**: Every feature in OpenControl is free and open-source. Never introduce paywalls, license keys, or closed-source binaries.
2. **Zero-Driver-First**: OpenControl uses standard **user-mode Windows APIs** (PDH, `WinVerifyTrust`, `CryptCATAdmin*`, `EnumWindows`, `netsh advfirewall`, `CapabilityAccessManager`, etc.) rather than requiring a custom `.sys` kernel driver. Any contributor can build and run from source without EV/WHQL driver signing.
3. **Zero-Native-Plugin Flutter Windows**: Avoid Flutter plugins that require Windows Developer Mode symlinks. Native Win32 integrations belong in `ui/windows/runner/flutter_window.cpp` via `MethodChannel`.

## Prerequisites

- **Windows 10 / 11 (x64)**
- **Rust toolchain** (edition 2024, e.g. `rustup default stable`)
- **Visual Studio Build Tools 2022+** with *Desktop development with C++*
- **Flutter SDK 3.24+** with Windows desktop enabled (`flutter config --enable-windows-desktop`)
- *(Optional, for installer builds)* **Inno Setup 6** (`iscc`)

## Repository Layout

- `crates/opencontrol-common`: Shared data models, config, and wire DTOs
- `crates/opencontrol-storage`: SQLite WAL databases (`metadata.db`, `metrics.db`, `events.db`), rollups, and pruning
- `crates/opencontrol-collectors`: System/GPU metrics, Authenticode signature cache, icon extraction, privacy watchers
- `crates/opencontrol-controls`: Process kill, CPU priority, network firewall blocking
- `crates/opencontrol-service`: Axum HTTP + WebSocket daemon (`127.0.0.1:47621`)
- `ui/`: Flutter Windows desktop application
- `installer/`: Inno Setup script (`opencontrol.iss`)
- `scripts/`: Release staging script (`stage_release.ps1`)

## Local Development

```powershell
# 1. Run backend tests and start the service
cargo test --workspace
cargo run -p opencontrol-service -- --dev

# 2. In a second terminal, run the Flutter UI
cd ui
flutter pub get
flutter run -d windows
```

## Pull Request Checklist

Before opening a PR:
1. Run backend tests:
   ```powershell
   cargo test --workspace
   ```
2. Run Flutter static analysis and tests:
   ```powershell
   cd ui
   flutter analyze --no-fatal-infos
   flutter test
   ```
3. If you added or modified SQLite tables/columns, verify schema migrations in `crates/opencontrol-storage` (see `AGENTS.md`).
4. If you added a Rust crate or Dart package, update `THIRD_PARTY_NOTICES.md` and the **About & Credits** list in `ui/lib/screens/settings_screen.dart`.

## Security Disclosures

If you discover a security vulnerability (for example, privilege escalation, unsafe process termination, or command injection in firewall rules), please report it privately via GitHub Security Advisories before opening a public issue.
