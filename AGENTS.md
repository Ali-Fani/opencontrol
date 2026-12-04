# OpenControl Engineering & Agent Guidelines (`AGENTS.md`)

Follow these rules whenever adding features, refactoring, or fixing bugs in OpenControl.

## 0. Application Structure
```text
crates/
  opencontrol-common/src/{config.rs, models.rs}
  opencontrol-storage/src/{db.rs, queries.rs} + tests/storage_tests.rs
  opencontrol-collectors/src/{system.rs, gpu.rs, signature.rs, icon.rs, watchers.rs}
  opencontrol-controls/src/lib.rs
  opencontrol-service/src/{main.rs, api.rs}
  opencontrol-lite/src/{main.rs, client.rs, chart.rs, settings.rs} + ui/app.slint
ui/
  lib/{main.dart, app.dart}
  lib/models/models.dart
  lib/services/{api_client.dart, update_service.dart}
  lib/state/{monitor_controller.dart, settings_controller.dart, theme_controller.dart}
  lib/screens/{monitor_screen.dart, apps_screen.dart, events_screen.dart, alerts_screen.dart, settings_screen.dart}
  lib/widgets/{timeline_chart.dart, custom_title_bar.dart, opencontrol_logo.dart, oc_dropdown.dart, app_action_menu.dart, app_inspector_drawer.dart, app_icon.dart, alert_toast_overlay.dart}
  windows/runner/flutter_window.cpp
installer/opencontrol.iss
scripts/stage_release.ps1
.github/workflows/{ci.yml, release.yml}
```

## 1. Database & Schema Migrations (`crates/opencontrol-storage`)
- **Never break existing user databases.** All schema changes to `metadata.db`, `metrics.db`, and `events.db` MUST use forward-only migrations gated by `PRAGMA user_version` (or explicit `ALTER TABLE` checks) inside `crates/opencontrol-storage`.
- **Keep SQLite in shared-read WAL mode.** Always use `journal_mode = WAL` and `synchronous = NORMAL`. **Never** set `locking_mode = EXCLUSIVE`, because concurrent readers/tools and future multi-process helpers depend on shared WAL reads.
- **Maintain rollups & pruning.** When adding new metric columns to `sys_metrics_1s` or `app_metrics_1s`, update the `10s` and `1m` rollup queries, aggregation structs, and pruning logic in the same change.
- **Test every storage change.** Add or update integration tests in `crates/opencontrol-storage` covering migrations, inserts, and queries.

## 2. Backend ↔ Frontend Wire Contract (`opencontrol-common` ↔ `ui/lib/models/` & `crates/opencontrol-lite/`)
- Keep Rust structs in `crates/opencontrol-common` (`#[serde(rename_all = "snake_case")]` / explicit field names), HTTP/WS handlers in `crates/opencontrol-service`, `crates/opencontrol-lite/` (`client.rs`, `main.rs`), and Dart models/client in `ui/lib/models/models.dart` & `ui/lib/services/api_client.dart` **strictly in sync**.
- Use `#[serde(default)]` on newly added optional fields in Rust and safe null-coalescing (`as Type? ?? default`) in Dart so older persisted JSON files (`alerts.json`, `ui_settings.json`) never fail to parse.

## 3. Zero-Driver-First & Win32 Safety (`crates/opencontrol-collectors`, `crates/opencontrol-controls`)
- **User-mode Win32 APIs only.** Never require a custom `.sys` kernel driver.
- **Always release Win32 handles.** Every `OpenProcess`, `CreateToolhelp32Snapshot`, `GetDC`/`ReleaseDC`, `DestroyIcon`, `DeleteObject`, `WinVerifyTrust` (`WTD_STATEACTION_CLOSE`), and `CryptCATAdminReleaseContext` call must be paired cleanly (prefer RAII drop guards).
- **Process safety.** Never terminate PID `<= 4` or the current OpenControl process/service. Always validate inputs before invoking `netsh advfirewall` or registry edits.

## 4. Zero-Native-Plugin Flutter Windows (`ui/`)
- **Do not add Flutter plugins that require Windows Developer Mode symlinks** (e.g., `window_manager`, `bitsdojo_window`).
- Implement native Windows desktop integrations in `ui/windows/runner/flutter_window.cpp` via `MethodChannel`, or use pure-Dart `dart:io` / `Process` calls when appropriate.

## 5. UI Design System & Cross-Theme Discipline (`ui/lib/`)
- **No Material stock dropdowns.** Always use `OcDropdown<T>` or `OcMenuButton<T>` (`ui/lib/widgets/oc_dropdown.dart`) instead of `DropdownButton` or `PopupMenuButton`.
- **Support all 6 themes (including `Daylight Clean` light mode).** Never hardcode dark-only backgrounds or white text; read colors from `Theme.of(context)` and `Theme.of(context).extension<OpenControlColors>()`.
- **Prevent `RenderFlex` overflows.** Wrap variable-width labels in `Flexible`/`Expanded` with `maxLines: 1, overflow: TextOverflow.ellipsis`.
- **100% FOSS.** Never add paywall/Pro badges or gated features.

## 6. Dual-UI Parity & Anti-Drift (`ui/` ↔ `crates/opencontrol-lite/`)
- **Same-change sync rule:** Any change that adds or modifies live telemetry metrics, GPU/CPU/Memory/Disk/Network/process fields, HTTP API routes/auth, chart refresh modes, or shared `ui_settings.json` keys MUST update **both** `ui/` (Flutter Full UI) and `crates/opencontrol-lite/` (Slint Lite UI) in the same change. If a feature is intentionally Full-UI-only (e.g., Events, Alerts, Rules, or deep Settings management), state that explicitly.
- **Non-destructive `ui_settings.json` sharing:** Neither UI may clobber keys owned by the other. `crates/opencontrol-lite` must merge updates into the existing JSON object map, and Flutter's `SettingsController` must preserve all `lite_*` keys with safe null-coalescing defaults.
- **Dual-UI switching, renderer modes & packaging:** Keep `opencontrol-lite` supporting both CPU Software (`0% GPU` Gaming Mode) and FemtoVG GPU hardware modes, keep 1-click switching (`opencontrol_ui.exe` ↔ `opencontrol-lite.exe`) working, and keep `scripts/stage_release.ps1` and `installer/opencontrol.iss` (shortcuts + `StopRunningOpenControl`) in sync.

## 7. Credits, Packaging & Verification Checklist
- When adding a new crate or Dart package, update `THIRD_PARTY_NOTICES.md` and the credits list in `ui/lib/screens/settings_screen.dart`.
- Before finishing any task, run and verify:
  - `cargo test --workspace` (covers all backend crates and `opencontrol-lite`)
  - `flutter analyze --no-fatal-infos` (in `ui/`)
  - `flutter test` (in `ui/`)
