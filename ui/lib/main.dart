import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:http/http.dart' as http;

import 'app.dart';
import 'services/api_client.dart';
import 'services/error_reporting_service.dart';
import 'state/monitor_controller.dart';
import 'state/settings_controller.dart';
import 'state/theme_controller.dart';

Future<void> _ensureBundledServiceRunning() async {
  if (!Platform.isWindows) return;
  try {
    final exeDir = File(Platform.resolvedExecutable).parent.path;
    final serviceExe = File('$exeDir\\opencontrol-service.exe');
    if (!await serviceExe.exists()) return;

    try {
      final res = await http
          .get(Uri.parse('http://127.0.0.1:47621/api/v1/health'))
          .timeout(const Duration(milliseconds: 400));
      if (res.statusCode == 200 || res.statusCode == 401) return;
    } catch (_) {
      // Service is not listening yet; launch it detached.
    }

    try {
      final q = await Process.run(
        'schtasks',
        ['/Query', '/TN', 'OpenControlService'],
      );
      if (q.exitCode == 0) {
        final r = await Process.run(
          'schtasks',
          ['/Run', '/TN', 'OpenControlService'],
        );
        if (r.exitCode == 0) return;
      }
    } catch (_) {}

    await Process.start(
      serviceExe.path,
      const [],
      workingDirectory: exeDir,
      mode: ProcessStartMode.detached,
    );
  } catch (_) {}
}

Future<void> main(List<String> args) async {
  WidgetsFlutterBinding.ensureInitialized();
  ErrorReportingService.instance.installGlobalHandlers();
  await _ensureBundledServiceRunning();
  runApp(
    _OpenControlBootstrap(
      startMinimizedArg: args.contains('--minimized'),
    ),
  );
}

class _OpenControlBootstrap extends StatefulWidget {
  const _OpenControlBootstrap({this.startMinimizedArg = false});

  final bool startMinimizedArg;

  @override
  State<_OpenControlBootstrap> createState() => _OpenControlBootstrapState();
}

class _OpenControlBootstrapState extends State<_OpenControlBootstrap> {
  static const _windowChannel = MethodChannel('opencontrol/window');

  late final OpenControlApiClient _api;
  late final ThemeController _themeController;
  late final MonitorController _monitorController;
  late final SettingsController _settingsController;

  @override
  void initState() {
    super.initState();
    _api = OpenControlApiClient();
    _themeController = ThemeController();
    _monitorController = MonitorController(_api)..initialize();
    _settingsController = SettingsController();
    _settingsController
        .load(
          themeController: _themeController,
          monitorController: _monitorController,
          api: _api,
        )
        .then((_) {
          if (widget.startMinimizedArg) {
            final useTray = _settingsController.showTrayIcon ||
                _settingsController.closeToTray ||
                _settingsController.minimizeToTray;
            _windowChannel
                .invokeMethod(useTray ? 'hideToTray' : 'minimize')
                .catchError((_) {});
          }
        });
    _themeController.addListener(_onThemeChanged);
  }

  void _onThemeChanged() {
    if (_settingsController.loaded) {
      _settingsController.saveThemeSelection(
        _themeController.themePreset,
        _themeController.accent,
      );
    }
  }

  @override
  void dispose() {
    _themeController.removeListener(_onThemeChanged);
    _settingsController.dispose();
    _monitorController.dispose();
    _themeController.dispose();
    _api.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return OpenControlApp(
      api: _api,
      themeController: _themeController,
      monitorController: _monitorController,
      settingsController: _settingsController,
    );
  }
}
