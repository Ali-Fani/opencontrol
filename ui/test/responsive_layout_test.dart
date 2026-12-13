import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:opencontrol_ui/screens/alerts_screen.dart';
import 'package:opencontrol_ui/screens/apps_screen.dart';
import 'package:opencontrol_ui/screens/events_screen.dart';
import 'package:opencontrol_ui/screens/monitor_screen.dart';
import 'package:opencontrol_ui/screens/settings_screen.dart';
import 'package:opencontrol_ui/services/api_client.dart';
import 'package:opencontrol_ui/state/monitor_controller.dart';
import 'package:opencontrol_ui/state/settings_controller.dart';
import 'package:opencontrol_ui/state/theme_controller.dart';

OpenControlApiClient _createStubApi() {
  final mockHttp = MockClient((request) async {
    final path = request.url.path;
    if (path.endsWith('/events') || path.endsWith('/binaries')) {
      return http.Response('[]', 200);
    }
    return http.Response('{}', 200);
  });
  return OpenControlApiClient(httpClient: mockHttp);
}

Future<void> _pumpAndVerifyNoOverflow(
  WidgetTester tester, {
  required Size size,
  required Widget child,
  required ThemeData theme,
}) async {
  final errors = <FlutterErrorDetails>[];
  final prevOnError = FlutterError.onError;
  FlutterError.onError = (details) {
    errors.add(details);
  };

  try {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;

    await tester.pumpWidget(
      MaterialApp(
        theme: theme,
        home: Scaffold(body: child),
      ),
    );
    await tester.pump(const Duration(milliseconds: 50));

    final overflowErrors = errors
        .where((e) => e.exceptionAsString().contains('overflowed'))
        .toList();
    expect(
      overflowErrors,
      isEmpty,
      reason:
          'Unexpected RenderFlex overflow at ${size.width}x${size.height}: '
          '${overflowErrors.map((e) => e.exceptionAsString()).join('\n')}',
    );
  } finally {
    FlutterError.onError = prevOnError;
    tester.view.resetPhysicalSize();
    tester.view.resetDevicePixelRatio();
  }
}

void main() {
  const testSizes = [
    Size(887, 581), // Inner viewport inside OpenControlApp at 960x620
    Size(960, 620),
    Size(1440, 900),
  ];

  testWidgets('All 5 screens render without overflow at 960x620 and 1440x900',
      (tester) async {
    final api = _createStubApi();
    final monitorCtrl = MonitorController(api);
    final settingsCtrl = SettingsController();
    final themeCtrl = ThemeController();
    final theme = themeCtrl.buildActiveTheme();

    addTearDown(() {
      monitorCtrl.dispose();
      settingsCtrl.dispose();
      themeCtrl.dispose();
      api.dispose();
    });

    for (final size in testSizes) {
      await _pumpAndVerifyNoOverflow(
        tester,
        size: size,
        theme: theme,
        child: MonitorScreen(controller: monitorCtrl),
      );
      await _pumpAndVerifyNoOverflow(
        tester,
        size: size,
        theme: theme,
        child: AppsScreen(api: api, controller: monitorCtrl),
      );
      await _pumpAndVerifyNoOverflow(
        tester,
        size: size,
        theme: theme,
        child: EventsScreen(api: api, controller: monitorCtrl),
      );
      await _pumpAndVerifyNoOverflow(
        tester,
        size: size,
        theme: theme,
        child: AlertsScreen(controller: monitorCtrl),
      );
      await _pumpAndVerifyNoOverflow(
        tester,
        size: size,
        theme: theme,
        child: SettingsScreen(
          themeController: themeCtrl,
          monitorController: monitorCtrl,
          settingsController: settingsCtrl,
        ),
      );
    }
  });

  testWidgets('MonitorScreen GPU tab renders without overflow across themes and sizes',
      (tester) async {
    final mockHttp = MockClient((request) async {
      if (request.url.path.endsWith('/live')) {
        return http.Response(
          jsonEncode({
            'system': {
              'ts_ms': 1700000020000,
              'cpu_pct': 18.0,
              'mem_used_bytes': 8 * 1024 * 1024 * 1024,
              'mem_total_bytes': 16 * 1024 * 1024 * 1024,
              'disk_read_bps': 0,
              'disk_write_bps': 0,
              'net_rx_bps': 0,
              'net_tx_bps': 0,
              'gpu_pct': 62.0,
              'temp_gpu_c': 82.0,
              'gpu_vram_used_bytes': 3200000000,
              'gpu_vram_total_bytes': 12000000000,
              'gpu_power_w': 190.0,
              'process_count': 1,
            },
            'processes': [
              {
                'pid': 101,
                'binary_id': 11,
                'name': 'blender.exe',
                'path': r'C:\Program Files\Blender\blender.exe',
                'start_time_ms': 1000,
                'cpu_pct': 12.0,
                'mem_bytes': 512 * 1024 * 1024,
                'disk_read_bps': 0,
                'disk_write_bps': 0,
                'gpu_pct': 55.0,
                'gpu_vram_bytes': 2 * 1024 * 1024 * 1024,
                'is_app': true,
                'is_signed': true,
              },
            ],
            'gpus': [
              {
                'ts_ms': 1700000020000,
                'gpu_id': 'gpu:0',
                'name': 'NVIDIA GeForce RTX 4070',
                'vendor': 'nvidia',
                'utilization_pct': 62.0,
                'engine_3d_pct': 58.0,
                'engine_video_decode_pct': 12.0,
                'vram_used_bytes': 3200000000,
                'vram_total_bytes': 12000000000,
                'shared_mem_used_bytes': 268435456,
                'shared_mem_total_bytes': 8589934592,
                'temp_c': 82.0,
                'temp_hotspot_c': 91.0,
                'power_w': 190.0,
                'power_limit_w': 220.0,
                'clock_core_mhz': 2505,
                'clock_mem_mhz': 10501,
                'fan_speed_pct': 65.0,
                'fan_rpm': 1850,
              },
            ],
          }),
          200,
        );
      }
      if (request.url.path.endsWith('/events') ||
          request.url.path.endsWith('/binaries') ||
          request.url.path.endsWith('/history/system') ||
          request.url.path.endsWith('/history/apps') ||
          request.url.path.endsWith('/pins') ||
          request.url.path.endsWith('/rules')) {
        return http.Response('[]', 200);
      }
      return http.Response('{}', 200);
    });

    final api = OpenControlApiClient(httpClient: mockHttp);
    final monitorCtrl = MonitorController(api);
    final themeCtrl = ThemeController();

    addTearDown(() {
      monitorCtrl.dispose();
      themeCtrl.dispose();
      api.dispose();
    });

    await monitorCtrl.initialize();
    monitorCtrl.setActiveTab(MonitorTab.gpu);

    final gpuTestSizes = [
      ...testSizes,
      const Size(1200, 690),
      const Size(1200, 740),
    ];

    for (final preset in [
      AppThemePreset.midnightIndigo,
      AppThemePreset.daylightClean,
    ]) {
      themeCtrl.setThemePreset(preset);
      final theme = themeCtrl.buildActiveTheme();
      for (final size in gpuTestSizes) {
        await _pumpAndVerifyNoOverflow(
          tester,
          size: size,
          theme: theme,
          child: MonitorScreen(controller: monitorCtrl),
        );
      }
    }
  });
}
