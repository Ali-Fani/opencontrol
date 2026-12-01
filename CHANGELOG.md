# Changelog

All notable changes to OpenControl will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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
