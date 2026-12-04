import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;

import '../models/models.dart';
import '../services/api_client.dart';
import '../services/error_reporting_service.dart';
import '../services/update_service.dart';
import 'monitor_controller.dart';
import 'theme_controller.dart';

enum ChartRefreshMode {
  powerSaver('1 Hz (Gaming / Power Saver)', 1),
  balanced('15 fps (Balanced)', 15),
  smooth('30 fps (Smooth)', 30),
  native('Native (60+ fps)', 0);

  const ChartRefreshMode(this.label, this.targetFps);

  final String label;
  final int targetFps;
}

class SettingsController extends ChangeNotifier {
  static const _windowChannel = MethodChannel('opencontrol/window');
  static const _runKey =
      r'HKCU\Software\Microsoft\Windows\CurrentVersion\Run';
  static const _runValueName = 'OpenControl';
  static const _serviceTaskName = 'OpenControlService';

  bool _launchAtStartup = false;
  bool _startMinimized = false;
  bool _closeToTray = true;
  bool _minimizeToTray = false;
  bool _showTrayIcon = true;
  bool _confirmBeforeKill = true;
  bool _perDeviceMetrics = false;
  bool _etwPerDeviceAttribution = false;
  bool _restartingService = false;
  bool _serviceTaskInstalled = false;
  bool _installingService = false;
  bool _anonymousErrorReporting = false;
  bool _errorReportingPrompted = false;
  bool _autoCheckUpdates = true;
  String _updateRepo = kDefaultGithubRepo;
  OpenControlApiClient? _api;
  MonitorController? _monitorController;
  TimeRangePreset _defaultTimeRange = TimeRangePreset.m5;
  int _defaultTabIndex = 0;
  ChartRefreshMode _chartRefreshMode = ChartRefreshMode.balanced;
  bool _disableHardwareAcceleration = false;
  bool _initialDisableHardwareAcceleration = false;
  bool _liteHardwareAcceleration = false;
  String? _startupError;
  bool _loaded = false;
  AppThemePreset? _savedThemePreset;
  AccentPreset? _savedAccent;
  Map<String, String> _deviceAliases = {};
  Set<String> _excludedDisks = {};
  Set<String> _excludedInterfaces = {};
  bool _perDeviceSyncInFlight = false;
  bool _perDeviceSyncQueued = false;
  bool _perDeviceSyncPending = false;
  bool _perDeviceSyncFailed = false;
  String? _perDeviceSyncError;
  String? _lastSaveError;

  bool get launchAtStartup => _launchAtStartup;
  bool get startMinimized => _startMinimized;
  bool get closeToTray => _closeToTray;
  bool get minimizeToTray => _minimizeToTray;
  bool get showTrayIcon => _showTrayIcon;
  bool get confirmBeforeKill => _confirmBeforeKill;
  bool get perDeviceMetrics => _perDeviceMetrics;
  bool get etwPerDeviceAttribution => _etwPerDeviceAttribution;
  bool get restartingService => _restartingService;
  bool get serviceTaskInstalled => _serviceTaskInstalled;
  bool get installingService => _installingService;
  bool get anonymousErrorReporting => _anonymousErrorReporting;
  bool get errorReportingPrompted => _errorReportingPrompted;
  bool get autoCheckUpdates => _autoCheckUpdates;
  String get updateRepo => _updateRepo;
  TimeRangePreset get defaultTimeRange => _defaultTimeRange;
  int get defaultTabIndex => _defaultTabIndex;
  ChartRefreshMode get chartRefreshMode => _chartRefreshMode;
  bool get disableHardwareAcceleration => _disableHardwareAcceleration;
  bool get hardwareAccelerationRestartRequired =>
      _disableHardwareAcceleration != _initialDisableHardwareAcceleration;
  bool get liteHardwareAcceleration => _liteHardwareAcceleration;
  String? get startupError => _startupError;
  bool get loaded => _loaded;
  Map<String, String> get deviceAliases => Map.unmodifiable(_deviceAliases);
  String? deviceAlias(String key) => _deviceAliases[key];
  Set<String> get excludedDisks => Set.unmodifiable(_excludedDisks);
  Set<String> get excludedInterfaces => Set.unmodifiable(_excludedInterfaces);
  bool isDiskHidden(String id) => _excludedDisks.contains(id);
  bool isInterfaceHidden(String id) => _excludedInterfaces.contains(id);
  bool get perDeviceSyncPending => _perDeviceSyncPending;
  bool get perDeviceSyncFailed => _perDeviceSyncFailed;
  String? get perDeviceSyncError => _perDeviceSyncError;
  String? get lastSaveError => _lastSaveError;
  PerDeviceConfig get perDeviceConfig => PerDeviceConfig(
        enabled: _perDeviceMetrics,
        etwEnabled: _etwPerDeviceAttribution,
        excludedDisks: _excludedDisks.toList(),
        excludedInterfaces: _excludedInterfaces.toList(),
      );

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
    _monitorController = monitorController ?? _monitorController;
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
          _perDeviceMetrics = decoded['per_device_metrics'] as bool? ?? false;
          _etwPerDeviceAttribution =
              decoded['etw_per_device_attribution'] as bool? ?? false;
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
          _disableHardwareAcceleration =
              decoded['disable_hardware_acceleration'] as bool? ?? false;
          _initialDisableHardwareAcceleration = _disableHardwareAcceleration;
          _liteHardwareAcceleration =
              decoded['lite_hardware_acceleration'] as bool? ?? false;

          final refreshName = decoded['chart_refresh_mode'] as String?;
          if (refreshName != null) {
            for (final m in ChartRefreshMode.values) {
              if (m.name == refreshName) {
                _chartRefreshMode = m;
                break;
              }
            }
          }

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

          final rawAliases = decoded['device_aliases'];
          if (rawAliases is Map) {
            final parsed = <String, String>{};
            for (final entry in rawAliases.entries) {
              final k = entry.key?.toString().trim() ?? '';
              final v = entry.value?.toString().trim() ?? '';
              if (k.isNotEmpty && v.isNotEmpty) {
                parsed[k] = v;
              }
            }
            _deviceAliases = parsed;
          }

          final rawExcludedDisks = decoded['excluded_disks'];
          if (rawExcludedDisks is List) {
            _excludedDisks = rawExcludedDisks
                .map((e) => e.toString().trim())
                .where((s) => s.isNotEmpty)
                .toSet();
          }

          final rawExcludedIfs = decoded['excluded_interfaces'];
          if (rawExcludedIfs is List) {
            _excludedInterfaces = rawExcludedIfs
                .map((e) => e.toString().trim())
                .where((s) => s.isNotEmpty)
                .toSet();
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
      await refreshServiceTaskStatus();
    }

    _loaded = true;
    await _syncTrayToNative();
    await ErrorReportingService.instance
        .configure(enabled: _anonymousErrorReporting);
    _monitorController = monitorController ?? _monitorController;
    if (_monitorController != null) {
      _monitorController!.onConnectedResync = () {
        if (_loaded) {
          _syncPerDeviceConfig();
          _api?.setTelemetryEnabled(_anonymousErrorReporting).catchError((_) {});
        }
      };
    }
    _syncPerDeviceConfig();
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

  Future<void> setChartRefreshMode(ChartRefreshMode mode) async {
    if (_chartRefreshMode == mode) return;
    _chartRefreshMode = mode;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setDisableHardwareAcceleration(bool value) async {
    if (_disableHardwareAcceleration == value) return;
    _disableHardwareAcceleration = value;
    await _saveToDisk();
    notifyListeners();
  }

  Future<void> setLiteHardwareAcceleration(bool value) async {
    if (_liteHardwareAcceleration == value) return;
    _liteHardwareAcceleration = value;
    await _saveToDisk();
    notifyListeners();
  }

  String? get liteUiExecutablePath {
    if (!Platform.isWindows) return null;
    try {
      final dir = File(Platform.resolvedExecutable).parent.path;
      final candidate = File('$dir\\opencontrol-lite.exe');
      if (candidate.existsSync()) {
        return candidate.path;
      }
    } catch (_) {}
    return null;
  }

  bool get hasLiteUiBinary => liteUiExecutablePath != null;

  Future<bool> launchLiteUi() async {
    final exePath = liteUiExecutablePath;
    if (exePath == null) return false;
    await _saveToDisk();
    try {
      await Process.start(
        exePath,
        [_liteHardwareAcceleration ? '--gpu' : '--software'],
        mode: ProcessStartMode.detached,
      );
      exit(0);
    } catch (_) {
      return false;
    }
  }

  Future<void> restartApp() async {
    await _saveToDisk();
    if (!Platform.isWindows) return;
    try {
      await Process.start(
        Platform.resolvedExecutable,
        const [],
        mode: ProcessStartMode.detached,
      );
      exit(0);
    } catch (_) {}
  }

  Future<bool> _saveToDisk() async {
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
        'per_device_metrics': _perDeviceMetrics,
        'etw_per_device_attribution': _etwPerDeviceAttribution,
        'anonymous_error_reporting': _anonymousErrorReporting,
        'error_reporting_prompted': _errorReportingPrompted,
        'auto_check_updates': _autoCheckUpdates,
        'update_repo': _updateRepo,
        'default_time_range': _defaultTimeRange.name,
        'default_tab_index': _defaultTabIndex,
        'chart_refresh_mode': _chartRefreshMode.name,
        'disable_hardware_acceleration': _disableHardwareAcceleration,
        'lite_hardware_acceleration': _liteHardwareAcceleration,
        if (_deviceAliases.isNotEmpty) 'device_aliases': _deviceAliases,
        if (_excludedDisks.isNotEmpty)
          'excluded_disks': _excludedDisks.toList(),
        if (_excludedInterfaces.isNotEmpty)
          'excluded_interfaces': _excludedInterfaces.toList(),
        if (_savedThemePreset != null) 'theme_preset': _savedThemePreset!.name,
        if (_savedAccent != null) 'accent': _savedAccent!.name,
      };
      await _settingsFile.writeAsString(jsonEncode(payload));
      _lastSaveError = null;
      return true;
    } catch (e, st) {
      _lastSaveError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
      return false;
    }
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

  void _syncPerDeviceConfig() {
    final cfg = perDeviceConfig;
    _monitorController?.setPerDeviceConfig(cfg);
    if (_api == null) return;
    _perDeviceSyncPending = true;
    _perDeviceSyncFailed = false;
    _perDeviceSyncError = null;
    if (_perDeviceSyncInFlight) {
      _perDeviceSyncQueued = true;
      return;
    }
    _runSerializedPerDeviceSync();
  }

  Future<void> _runSerializedPerDeviceSync() async {
    if (_perDeviceSyncInFlight || _api == null) return;
    _perDeviceSyncInFlight = true;
    try {
      do {
        _perDeviceSyncQueued = false;
        final desired = perDeviceConfig;
        try {
          await _api!.updatePerDeviceConfig(desired);
          if (!_perDeviceSyncQueued) {
            _perDeviceSyncPending = false;
            _perDeviceSyncFailed = false;
            _perDeviceSyncError = null;
          }
        } catch (e) {
          _perDeviceSyncPending = true;
          _perDeviceSyncFailed = true;
          _perDeviceSyncError = e.toString();
        }
        notifyListeners();
      } while (_perDeviceSyncQueued);
    } finally {
      _perDeviceSyncInFlight = false;
    }
  }

  Future<void> retryPerDeviceSync() async {
    _syncPerDeviceConfig();
  }

  Future<void> setPerDeviceMetrics(bool value) async {
    _perDeviceMetrics = value;
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<void> setEtwPerDeviceAttribution(bool value) async {
    _etwPerDeviceAttribution = value;
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  static String _xmlEscape(String s) => s
      .replaceAll('&', '&amp;')
      .replaceAll('<', '&lt;')
      .replaceAll('>', '&gt;')
      .replaceAll('"', '&quot;')
      .replaceAll("'", '&apos;');

  Future<void> refreshServiceTaskStatus() async {
    if (!Platform.isWindows) return;
    try {
      final res = await Process.run(
        'schtasks',
        ['/Query', '/TN', _serviceTaskName],
      );
      _serviceTaskInstalled = res.exitCode == 0;
    } catch (_) {
      _serviceTaskInstalled = false;
    }
    notifyListeners();
  }

  Future<bool> _isServiceListening() async {
    try {
      final res = await http
          .get(Uri.parse('http://127.0.0.1:47621/api/v1/health'))
          .timeout(const Duration(milliseconds: 350));
      return res.statusCode == 200 || res.statusCode == 401;
    } catch (_) {
      return false;
    }
  }

  Future<bool> installElevatedServiceTask() async {
    if (!Platform.isWindows || _installingService) return false;
    _installingService = true;
    notifyListeners();
    File? tempXml;
    try {
      final exeDir = File(Platform.resolvedExecutable).parent.path;
      final serviceExe = File('$exeDir\\opencontrol-service.exe');
      if (!await serviceExe.exists()) {
        return false;
      }

      final xml = '''<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>${_xmlEscape(serviceExe.path)}</Command>
      <Arguments>--replace --data-dir &quot;${_xmlEscape(defaultDataDir)}&quot;</Arguments>
      <WorkingDirectory>${_xmlEscape(exeDir)}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>''';

      tempXml = File('${Directory.systemTemp.path}\\opencontrol_service_task.xml');
      await tempXml.writeAsString(xml);

      final launched = await _windowChannel.invokeMethod<bool>(
        'launchElevated',
        {
          'path': 'schtasks.exe',
          'args': '/Create /TN "$_serviceTaskName" /XML "${tempXml.path}" /F',
          'workingDir': exeDir,
        },
      );
      if (launched != true) {
        return false;
      }

      await Future<void>.delayed(const Duration(milliseconds: 900));
      await refreshServiceTaskStatus();
      if (_serviceTaskInstalled) {
        try {
          await Process.run(
            'reg',
            ['delete', _runKey, '/v', _serviceTaskName, '/f'],
          );
        } catch (_) {}
      }
      if (_serviceTaskInstalled &&
          !(_monitorController?.health?.isElevated ?? false)) {
        await restartServiceElevated();
      }
      return _serviceTaskInstalled;
    } catch (_) {
      return false;
    } finally {
      try {
        if (tempXml != null && await tempXml.exists()) {
          await tempXml.delete();
        }
      } catch (_) {}
      _installingService = false;
      notifyListeners();
    }
  }

  Future<bool> uninstallElevatedServiceTask() async {
    if (!Platform.isWindows || _installingService) return false;
    _installingService = true;
    notifyListeners();
    try {
      final exeDir = File(Platform.resolvedExecutable).parent.path;
      final launched = await _windowChannel.invokeMethod<bool>(
        'launchElevated',
        {
          'path': 'schtasks.exe',
          'args': '/Delete /TN "$_serviceTaskName" /F',
          'workingDir': exeDir,
        },
      );
      if (launched != true) {
        return false;
      }
      await Future<void>.delayed(const Duration(milliseconds: 900));
      await refreshServiceTaskStatus();
      return !_serviceTaskInstalled;
    } catch (_) {
      return false;
    } finally {
      _installingService = false;
      notifyListeners();
    }
  }

  /// Gracefully shuts down the background service (including an elevated Admin
  /// instance) before launching an installer update so its binary isn't locked.
  Future<void> shutdownServiceForUpdate() async {
    try {
      await _api?.shutdownService();
    } catch (_) {}
    for (var i = 0; i < 10; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      if (!await _isServiceListening()) break;
    }
  }

  Future<bool> restartServiceElevated() async {
    if (!Platform.isWindows || _restartingService) return false;
    _restartingService = true;
    notifyListeners();
    try {
      final exeDir = File(Platform.resolvedExecutable).parent.path;
      final serviceExe = File('$exeDir\\opencontrol-service.exe');
      if (!await serviceExe.exists()) {
        return false;
      }

      try {
        await _api?.shutdownService();
      } catch (_) {}

      for (var i = 0; i < 10; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 150));
        if (!await _isServiceListening()) break;
      }

      if (await _isServiceListening()) {
        try {
          await Process.run(
            'taskkill',
            ['/F', '/IM', 'opencontrol-service.exe'],
          );
        } catch (_) {}
        for (var i = 0; i < 5; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 150));
          if (!await _isServiceListening()) break;
        }
      }

      final stillListening = await _isServiceListening();
      var launched = false;
      if (_serviceTaskInstalled && !stillListening) {
        try {
          final taskRun = await Process.run(
            'schtasks',
            ['/Run', '/TN', _serviceTaskName],
          );
          launched = taskRun.exitCode == 0;
        } catch (_) {}
      }

      if (!launched) {
        launched = (await _windowChannel.invokeMethod<bool>(
              'launchElevated',
              {
                'path': serviceExe.path,
                'args': '--replace --data-dir "$defaultDataDir"',
                'workingDir': exeDir,
              },
            )) ==
            true;
      }

      if (!launched) {
        if (!stillListening) {
          try {
            await Process.start(
              serviceExe.path,
              ['--data-dir', defaultDataDir],
              workingDirectory: exeDir,
              mode: ProcessStartMode.detached,
            );
          } catch (_) {}
        }
        return false;
      }

      for (var i = 0; i < 15; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 400));
        try {
          if (_api != null) {
            _api!.reloadAuthToken();
            final h = await _api!.getHealth();
            _api!.connectWebSocket();
            await _monitorController?.refreshHealth();
            _syncPerDeviceConfig();
            return h.isElevated;
          }
        } catch (_) {}
      }
      await _monitorController?.refreshHealth();
      return _monitorController?.health?.isElevated ?? false;
    } catch (_) {
      return false;
    } finally {
      _restartingService = false;
      notifyListeners();
    }
  }

  Future<void> setDiskExcluded(String id, bool excluded) async {
    final changed =
        excluded ? _excludedDisks.add(id) : _excludedDisks.remove(id);
    if (!changed) return;
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<void> setInterfaceExcluded(String id, bool excluded) async {
    final changed = excluded
        ? _excludedInterfaces.add(id)
        : _excludedInterfaces.remove(id);
    if (!changed) return;
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<void> setExcludedInterfaces(Iterable<String> ids) async {
    final next = ids.map((e) => e.trim()).where((e) => e.isNotEmpty).toSet();
    _excludedInterfaces = next;
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<void> showAllDisks() async {
    if (_excludedDisks.isEmpty) return;
    _excludedDisks.clear();
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<void> showAllInterfaces() async {
    if (_excludedInterfaces.isEmpty) return;
    _excludedInterfaces.clear();
    await _saveToDisk();
    _syncPerDeviceConfig();
    notifyListeners();
  }

  Future<bool> setDeviceAlias(String key, String? alias) async {
    final trimmed = alias?.trim() ?? '';
    final hadKey = _deviceAliases.containsKey(key);
    final prevValue = _deviceAliases[key];
    if (trimmed.isEmpty) {
      if (!hadKey) return true;
      _deviceAliases.remove(key);
    } else {
      if (prevValue == trimmed) return true;
      _deviceAliases[key] = trimmed;
    }
    final saved = await _saveToDisk();
    if (!saved) {
      if (hadKey && prevValue != null) {
        _deviceAliases[key] = prevValue;
      } else {
        _deviceAliases.remove(key);
      }
      notifyListeners();
      return false;
    }
    notifyListeners();
    return true;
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

  Future<({bool uiSent, bool serviceSent})> sendTestErrorReport() async {
    final uiSent = await ErrorReportingService.instance.sendTestReport();
    final serviceSent =
        _api != null ? await _api!.sendTestTelemetryReport() : false;
    return (uiSent: uiSent, serviceSent: serviceSent);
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
    _perDeviceMetrics = false;
    _etwPerDeviceAttribution = false;
    _defaultTimeRange = TimeRangePreset.m5;
    _defaultTabIndex = 0;
    _deviceAliases = {};
    _excludedDisks = {};
    _excludedInterfaces = {};
    _startupError = null;
    if (_launchAtStartup) {
      await setLaunchAtStartup(false);
    }
    if (themeController != null) {
      themeController.setThemePreset(AppThemePreset.midnightIndigo);
      _savedThemePreset = themeController.themePreset;
      _savedAccent = themeController.accent;
    }
    _syncPerDeviceConfig();
    await _saveToDisk();
    await _syncTrayToNative();
    notifyListeners();
  }
}
