import 'package:flutter/material.dart';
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
}
