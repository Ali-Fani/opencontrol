# Third-Party Notices & Credits

OpenControl is licensed under the **GNU General Public License v3.0 (`GPL-3.0-only`)**.
It is built on top of the following open-source libraries, tools, and runtimes:

## Rust Backend (`crates/`)

| Library | Purpose | License |
| --- | --- | --- |
| [axum](https://github.com/tokio-rs/axum) | Local HTTP & WebSocket API server | MIT |
| [chrono](https://github.com/chronotope/chrono) | Timestamps and date/time formatting | MIT OR Apache-2.0 |
| [clap](https://github.com/clap-rs/clap) | Command-line argument parsing | MIT OR Apache-2.0 |
| [getrandom](https://github.com/rust-random/getrandom) | OS CSPRNG for local API auth token | MIT OR Apache-2.0 |
| [hex](https://github.com/KokaKiwi/rust-hex) | Hexadecimal encoding for SHA-256 digests | MIT OR Apache-2.0 |
| [png](https://github.com/image-rs/image-png) | PNG encoding for extracted application icons | MIT OR Apache-2.0 |
| [rusqlite](https://github.com/rusqlite/rusqlite) | SQLite bindings (with bundled SQLite) | MIT |
| [SQLite](https://www.sqlite.org/) | Embedded local WAL time-series & event database | Public Domain |
| [sentry](https://github.com/getsentry/sentry-rust) | Optional anonymous error reporting (opt-in) | Apache-2.0 |
| [serde](https://github.com/serde-rs/serde) | Serialization & deserialization framework | MIT OR Apache-2.0 |
| [serde_json](https://github.com/serde-rs/json) | JSON wire & configuration serialization | MIT OR Apache-2.0 |
| [sha2](https://github.com/RustCrypto/hashes) | SHA-256 binary hashing | MIT OR Apache-2.0 |
| [Slint](https://slint.dev/) | Lite / Gaming Desktop UI (`crates/opencontrol-lite`) | GPL-3.0-only |
| [sysinfo](https://github.com/GuillaumeGomez/sysinfo) | Cross-platform CPU, memory, disk, and process metrics | MIT |
| [thiserror](https://github.com/dtolnay/thiserror) | Ergonomic error types | MIT OR Apache-2.0 |
| [tokio](https://github.com/tokio-rs/tokio) | Async runtime | MIT |
| [tower-http](https://github.com/tower-rs/tower-http) | HTTP CORS middleware | MIT |
| [tracing](https://github.com/tokio-rs/tracing) | Structured diagnostics & logging | MIT |
| [tracing-subscriber](https://github.com/tokio-rs/tracing) | Log filtering and formatting | MIT |
| [windows](https://github.com/microsoft/windows-rs) | Win32 API bindings (PDH, WinVerifyTrust, CryptCAT, Shell, Registry) | MIT OR Apache-2.0 |
| [zstd](https://github.com/gyscos/zstd-rs) (bindings to [Zstandard](https://facebook.github.io/zstd/)) | Fast compression of older per-app history | MIT (Zstandard: BSD-3-Clause) |

## Flutter Desktop UI (`ui/`)

| Package | Purpose | License |
| --- | --- | --- |
| [Flutter](https://flutter.dev/) | Cross-platform UI framework & Windows desktop runner | BSD-3-Clause |
| [http](https://pub.dev/packages/http) | HTTP client for local API & GitHub release checks | BSD-3-Clause |
| [intl](https://pub.dev/packages/intl) | Date, time, and number formatting | BSD-3-Clause |
| [material_ui](https://pub.dev/packages/material_ui) | Material Design widget library (replaces the deprecated `flutter/material.dart`) | BSD-3-Clause |
| [sentry](https://pub.dev/packages/sentry) | Optional anonymous error reporting (opt-in, pure Dart) | MIT |
| [web_socket_channel](https://pub.dev/packages/web_socket_channel) | Live WebSocket telemetry stream | BSD-3-Clause |
| [flutter_lints](https://pub.dev/packages/flutter_lints) | Static analysis lint rules | BSD-3-Clause |

## Packaging & Distribution

| Tool | Purpose | License |
| --- | --- | --- |
| [Inno Setup](https://jrsoftware.org/isinfo.php) | Custom Windows x64 installer | Inno Setup License |
