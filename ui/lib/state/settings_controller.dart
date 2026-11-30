import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../services/api_client.dart';
import '../services/error_reporting_service.dart';
import '../services/update_service.dart';
import 'monitor_controller.dart';
import 'theme_controller.dart';

class SettingsController extends ChangeNotifier {
  static const _windowChannel = MethodChannel('opencontrol/window');
  static const _runKey =
      r'HKCU\Software\Microsoft\Windows\CurrentVersion\Run';
  static const _runValueName = 'OpenControl';

  bool _launchAtStartup = false;
  bool _startMinimized = false;
  bool _closeToTray = true;
  bool _minimizeToTray = false;
  bool _showTrayIcon = true;
  bool _confirmBeforeKill = true;
  bool _anonymousErrorReporting = false;
  bool _errorReportingPrompted = false;
  bool _autoCheckUpdates = true;
  String _updateRepo = kDefaultGithubRepo;
  OpenControlApiClient? _api;
  TimeRangePreset _defaultTimeRange = TimeRangePreset.m5;
  int _defaultTabIndex = 0;
  String? _startupError;
  bool _loaded = false;
  AppThemePreset? _savedThemePreset;
  AccentPreset? _savedAccent;

  bool get launchAtStartup => _launchAtStartup;
  bool get startMinimized => _startMinimized;
  bool get closeToTray => _closeToTray;
  bool get minimizeToTray => _minimizeToTray;
  bool get showTrayIcon => _showTrayIcon;
  bool get confirmBeforeKill => _confirmBeforeKill;
  bool get anonymousErrorReporting => _anonymousErrorReporting;
  bool get errorReportingPrompted => _errorReportingPrompted;
  bool get autoCheckUpdates => _autoCheckUpdates;
  String get updateRepo => _updateRepo;
  TimeRangePreset get defaultTimeRange => _defaultTimeRange;
  int get defaultTabIndex => _defaultTabIndex;
  String? get startupError => _startupError;
  bool get loaded => _loaded;

  String get defaultDataDir {
    final localAppData = Platform.environment['LOCALAPPDATA'];
    if (localAppData != null && localAppData.isNotEmpty) {
      return '$localAppData\\OpenControl';
    }
    return '${Directory.systemTemp.path}\\OpenControl';
  }

  File get _settingsFile => File('$defaultDataDir\\ui_settings.json');

  Future<void> load({
    ThemeController? themeController,
    MonitorController? monitorController,
    OpenControlApiClient? api,
  }) async {
    _api = api ?? _api;
    try {
      final file = _settingsFile;
      if (await file.exists()) {
        final raw = await file.readAsString();
        final decoded = jsonDecode(raw);
        if (decoded is Map<String, dynamic>) {
          _startMinimized = decoded['start_minimized'] as bool? ?? false;
          _closeToTray = decoded['close_to_tray'] as bool? ?? true;
          _minimizeToTray = decoded['minimize_to_tray'] as bool? ?? false;
          _showTrayIcon = decoded['show_tray_icon'] as bool? ?? true;
          _confirmBeforeKill = decoded['confirm_before_kill'] as bool? ?? true;
          _anonymousErrorReporting =
              decoded['anonymous_error_reporting'] as bool? ?? false;
          _errorReportingPrompted =
              decoded['error_reporting_prompted'] as bool? ?? false;
          _autoCheckUpdates = decoded['auto_check_updates'] as bool? ?? true;
          final rawRepo = (decoded['update_repo'] as String? ?? '').trim();
          if (rawRepo.isNotEmpty) {
            _updateRepo = rawRepo;
          }
          _defaultTabIndex =
              ((decoded['default_tab_index'] as num?)?.toInt() ?? 0)
                  .clamp(0, 3);

          final rangeName = decoded['default_time_range'] as String?;
          if (rangeName != null) {
            for (final p in TimeRangePreset.values) {
              if (p.name == rangeName) {
                _defaultTimeRange = p;
                break;
              }
            }
          }

          final themeName = decoded['theme_preset'] as String?;
          if (themeName != null) {
            for (final t in AppThemePreset.values) {
              if (t.name == themeName) {
                _savedThemePreset = t;
                break;
              }
            }
          }

          final accentName = decoded['accent'] as String?;
          if (accentName != null) {
            for (final a in AccentPreset.values) {
              if (a.name == accentName) {
                _savedAccent = a;
                break;
              }
            }
          }
        }
      }
    } catch (_) {}

    if (themeController != null) {
      if (_savedThemePreset != null) {
        themeController.setThemePreset(_savedThemePreset!);
      }
      if (_savedAccent != null) {
        themeController.setAccent(_savedAccent!);
      }
    }

    if (monitorController != null && _defaultTimeRange != TimeRangePreset.m5) {
      await monitorController.setTimeRange(_defaultTimeRange);
    }

    if (Platform.isWindows) {
      try {
        final res = await Process.run(
          'reg',
          ['query', _runKey, '/v', _runValueName],
        );
        _launchAtStartup = res.exitCode == 0;
      } catch (_) {}
    }

    _loaded = true;
    await _syncTrayToNative();
    await ErrorReportingService.instance
        .configure(enabled: _anonymousErrorReporting);
    if (_api != null) {
      _api!.setTelemetryEnabled(_anonymousErrorReporting).catchError((_) {});
    }
    notifyListeners();
  }

  Future<void> _syncTrayToNative() async {
    if (!Platform.isWindows) return;
    try {
      await _windowChannel.invokeMethod('setTrayOptions', {
        'closeToTray': _closeToTray,
        'minimizeToTray': _minimizeToTray,
        'showTrayIcon': _showTrayIcon,
      });
    } catch (_) {}
  }

  Future<void> quitApp() async {
    if (!Platform.isWindows) return;
    try {
      await _windowChannel.invokeMethod('quit');
    } catch (_) {}
  }

  Future<void> _saveToDisk() async {
    try {
      final dir = Directory(defaultDataDir);
      if (!await dir.exists()) {
        await dir.create(recursive: true);
      }
      final payload = <String, dynamic>{
        'start_minimized': _startMinimized,
        'close_to_tray': _closeToTray,
        'minimize_to_tray': _minimizeToTray,
        'show_tray_icon': _showTrayIcon,
        'confirm_before_kill': _confirmBeforeKill,
        'anonymous_error_reporting': _anonymousErrorReporting,
        'error_reporting_prompted': _errorReportingPrompted,
        'auto_check_updates': _autoCheckUpdates,
        'update_repo': _updateRepo,
        'default_time_range': _defaultTimeRange.name,
        'default_tab_index': _defaultTabIndex,
        if (_savedThemePreset != null) 'theme_preset': _savedThemePreset!.name,
        if (_savedAccent != null) 'accent': _savedAccent!.name,
      };
      await _settingsFile.writeAsString(jsonEncode(payload));
    } catch (_) {}
  }

  Future<void> setLaunchAtStartup(bool enabled) async {
    _startupError = null;
    if (Platform.isWindows) {
      try {
        if (enabled) {
          final exe = Platform.resolvedExecutable;
          final cmdValue = _startMinimized ? '"$exe" --minimized' : '"$exe"';
          final res = await Process.run(
            'reg',
            [
              'add',
              _runKey,
              '/v',
              _runValueName,
              '/t',
              'REG_SZ',
              '/d',
              cmdValue,
              '/f',
            ],
          );
          if (res.exitCode == 0) {
            _launchAtStartup = true;
          } else {
            _startupError = res.stderr.toString().trim().isNotEmpty
                ? res.stderr.toString().trim()
                : 'Failed to update Windows startup registry.';
          }
        } else {
          final res = await Process.run(
            'reg',
            ['delete', _runKey, '/v', _runValueName, '/f'],
          );
          // Exit code 0 = deleted, 1 = value didn't exist anyway
          if (res.exitCode == 0 || res.exitCode == 1) {
            _launchAtStartup = false;
          } else {
            _startupError = res.stderr.toString().trim().isNotEmpty
                ? res.stderr.toString().trim()
                : 'Failed to remove Windows startup entry.';
          }
        }
      } catch (e) {
        _startupError = e.toString();
      }
    } else {
      _launchAtStartup = enabled;
    }

    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setStartMinimized(bool value) async {
    _startMinimized = value;
    await _saveToDisk();
    if (_launchAtStartup) {
      await setLaunchAtStartup(true);
    } else {
      notifyListeners();
    }
  }

  Future<void> setConfirmBeforeKill(bool value) async {
    _confirmBeforeKill = value;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setAnonymousErrorReporting(
    bool value, {
    bool markPrompted = true,
  }) async {
    _anonymousErrorReporting = value;
    if (markPrompted) {
      _errorReportingPrompted = true;
    }
    await _saveToDisk();
    await ErrorReportingService.instance.configure(enabled: value);
    if (_api != null) {
      _api!.setTelemetryEnabled(value).catchError((_) {});
    }
    notifyListeners();
  }

  Future<void> setCloseToTray(bool value) async {
    _closeToTray = value;
    await _saveToDisk();
    await _syncTrayToNative();
    notifyListeners();
  }

  Future<void> setMinimizeToTray(bool value) async {
    _minimizeToTray = value;
    await _saveToDisk();
    await _syncTrayToNative();
    notifyListeners();
  }

  Future<void> setShowTrayIcon(bool value) async {
    _showTrayIcon = value;
    await _saveToDisk();
    await _syncTrayToNative();
    notifyListeners();
  }

  Future<void> setAutoCheckUpdates(bool value) async {
    _autoCheckUpdates = value;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setUpdateRepo(String repo) async {
    final trimmed = repo.trim();
    _updateRepo = trimmed.isEmpty ? kDefaultGithubRepo : trimmed;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setDefaultTimeRange(TimeRangePreset preset) async {
    _defaultTimeRange = preset;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setDefaultTabIndex(int index) async {
    _defaultTabIndex = index.clamp(0, 3);
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> saveThemeSelection(
    AppThemePreset preset,
    AccentPreset accent,
  ) async {
    if (_savedThemePreset == preset && _savedAccent == accent) return;
    _savedThemePreset = preset;
    _savedAccent = accent;
    await _saveToDisk();
  }

  Future<void> openDataFolder(String? serviceDataDir) async {
    final target = (serviceDataDir != null && serviceDataDir.trim().isNotEmpty)
        ? serviceDataDir.trim()
        : defaultDataDir;
    try {
      final dir = Directory(target);
      if (!await dir.exists()) {
        await dir.create(recursive: true);
      }
      if (Platform.isWindows) {
        await Process.start('explorer.exe', [dir.path]);
      }
    } catch (_) {}
  }

  Future<void> resetDefaults({ThemeController? themeController}) async {
    _startMinimized = false;
    _closeToTray = true;
    _minimizeToTray = false;
    _showTrayIcon = true;
    _confirmBeforeKill = true;
    _defaultTimeRange = TimeRangePreset.m5;
    _defaultTabIndex = 0;
    _startupError = null;
    if (_launchAtStartup) {
      await setLaunchAtStartup(false);
    }
    if (themeController != null) {
      themeController.setThemePreset(AppThemePreset.midnightIndigo);
      _savedThemePreset = themeController.themePreset;
      _savedAccent = themeController.accent;
    }
    await _saveToDisk();
    await _syncTrayToNative();
    notifyListeners();
  }
}
