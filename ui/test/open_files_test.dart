import 'dart:async';
import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:opencontrol_ui/models/models.dart';
import 'package:opencontrol_ui/screens/monitor_screen.dart';
import 'package:opencontrol_ui/services/api_client.dart';
import 'package:opencontrol_ui/state/monitor_controller.dart';
import 'package:opencontrol_ui/state/theme_controller.dart';
import 'package:opencontrol_ui/widgets/app_inspector_drawer.dart';
import 'package:opencontrol_ui/widgets/file_history_card.dart';
import 'package:opencontrol_ui/widgets/process_files_dialog.dart';

void main() {
  fileTraceTests();
  inspectorCardTests();
  focusLossTests();
  fileHistoryTests();
  test('OpenFilesResponse parses and tolerates missing fields', () {
    final full = OpenFilesResponse.fromJson({
      'pids_inspected': 2,
      'access_denied_pids': [4, 8],
      'truncated': true,
      'is_elevated': true,
      'files': [
        {
          'pid': 10,
          'path': r'C:\a\b.txt',
          'can_read': true,
          'can_write': true,
          'handle_count': 3,
          'file_size': 42,
        },
      ],
    });
    expect(full.pidsInspected, 2);
    expect(full.accessDeniedPids, [4, 8]);
    expect(full.files.single.fileSize, 42);
    expect(full.files.single.canDelete, false);

    final empty = OpenFilesResponse.fromJson({});
    expect(empty.files, isEmpty);
    expect(empty.isElevated, false);
  });

  test('filterOpenFiles applies search and toggles', () {
    const files = [
      OpenFileEntry(pid: 1, path: r'C:\Users\me\notes.txt'),
      OpenFileEntry(pid: 1, path: r'C:\Windows\System32\x.dll'),
      OpenFileEntry(pid: 1, path: r'C:\Users\me', isDirectory: true),
    ];
    expect(filterOpenFiles(files).map((f) => f.path), [r'C:\Users\me\notes.txt']);
    expect(
      filterOpenFiles(files, hideDirectories: false, hideSystem: false).length,
      3,
    );
    expect(filterOpenFiles(files, query: 'NOTES').length, 1);
  });
}

void fileTraceTests() {
  test('FileTraceSnapshot parses entries and defaults', () {
    final s = FileTraceSnapshot.fromJson({
      'active': true,
      'target_pids': [5],
      'dropped_events': 2,
      'entries': [
        {
          'pid': 5,
          'path': r'C:\x.txt',
          'ops': ['read', 'write'],
          'read_bytes': 10,
          'write_bytes': 20,
          'event_count': 3,
        },
      ],
    });
    expect(s.active, true);
    expect(s.entries.single.ops, ['read', 'write']);
    expect(s.entries.single.writeBytes, 20);
    expect(s.requiresElevation, false);
    expect(FileTraceSnapshot.fromJson({}).entries, isEmpty);
  });
}

void inspectorCardTests() {
  BinaryDetail detailFor(int id, String name) => BinaryDetail(
        binary: BinaryInfo(
          id: id,
          path: 'C:\\Apps\\$name.exe',
          name: '$name.exe',
          sha256: null,
          fileSize: 1024,
          company: null,
          description: null,
          fileVersion: null,
          signerCn: null,
          isSigned: false,
          firstSeenMs: 1000,
          lastSeenMs: 2000,
        ),
        recentEvents: const [],
        recentMetrics: const [],
      );

  testWidgets(
    'Accessed Files card reloads when a different app is selected',
    (tester) async {
      final calls = <String>[];
      final mockHttp = MockClient((request) async {
        final path = request.url.path;
        calls.add(path);
        if (path.endsWith('/binaries/1/files')) {
          return http.Response(
            jsonEncode({
              'pids_inspected': 1,
              'files': [
                {'pid': 1, 'path': r'C:\Users\me\first_app_file.txt'},
              ],
            }),
            200,
          );
        }
        if (path.endsWith('/binaries/2/files')) {
          return http.Response(
            jsonEncode({
              'pids_inspected': 1,
              'files': [
                {'pid': 2, 'path': r'C:\Users\me\second_app_file.txt'},
              ],
            }),
            200,
          );
        }
        return http.Response('{}', 200);
      });
      final api = OpenControlApiClient(httpClient: mockHttp);
      final ctrl = MonitorController(api);
      final themeCtrl = ThemeController();
      addTearDown(() {
        ctrl.dispose();
        themeCtrl.dispose();
        api.dispose();
      });

      tester.view.physicalSize = const Size(900, 1600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(() {
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
      });

      Widget drawerFor(BinaryDetail d) => MaterialApp(
            theme: themeCtrl.buildActiveTheme(),
            home: Scaffold(
              body: AppInspectorDrawer(
                controller: ctrl,
                detail: d,
                isLoading: false,
                onClose: () {},
              ),
            ),
          );

      await tester.pumpWidget(drawerFor(detailFor(1, 'first')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('first_app_file.txt'), findsOneWidget);

      // Select a different app: no Refresh tap, the card must follow the selection.
      await tester.pumpWidget(drawerFor(detailFor(2, 'second')));
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.textContaining('second_app_file.txt'), findsOneWidget);
      expect(find.textContaining('first_app_file.txt'), findsNothing);
      expect(calls.where((p) => p.endsWith('/files')).length, 2);
    },
  );
}

void focusLossTests() {
  testWidgets(
    'Process list stays visible when the window loses focus',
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
                  'is_app': true,
                  'is_signed': true,
                },
              ],
              'gpus': [],
            }),
            200,
          );
        }
        final p = request.url.path;
        if (p.endsWith('/events') ||
            p.endsWith('/binaries') ||
            p.endsWith('/pins') ||
            p.endsWith('/rules') ||
            p.contains('/history/')) {
          return http.Response('[]', 200);
        }
        return http.Response('{}', 200);
      });
      final api = OpenControlApiClient(httpClient: mockHttp);
      final ctrl = MonitorController(api);
      final themeCtrl = ThemeController();
      addTearDown(() {
        ctrl.dispose();
        themeCtrl.dispose();
        api.dispose();
      });
      await ctrl.initialize();

      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(() {
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
      });

      await tester.pumpWidget(
        MaterialApp(
          theme: themeCtrl.buildActiveTheme(),
          home: Scaffold(body: MonitorScreen(controller: ctrl)),
        ),
      );
      await tester.pump(const Duration(milliseconds: 50));
      expect(find.text('blender'), findsOneWidget);

      // Clicking another window only deactivates this one.
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump();
      expect(find.text('blender'), findsOneWidget);

      // Minimized / hidden windows really do skip rendering.
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
      await tester.pump();
      expect(find.text('blender'), findsNothing);

      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await tester.pump();
      expect(find.text('blender'), findsOneWidget);
    },
  );
}

void fileHistoryTests() {
  test('FileHistoryStatus and FileHistoryEntry tolerate missing fields', () {
    final status = FileHistoryStatus.fromJson(const {});
    expect(status.enabled, isFalse);
    expect(status.retentionDays, 7);
    final e = FileHistoryEntry.fromJson(const {'path': r'C:\a.txt'});
    expect(e.ops, isEmpty);
    expect(e.binaryId, isNull);
    expect(e.lastSeenMs, 0);
  });

  /// Builds a controller backed by a mock that records requests.
  ({MonitorController ctrl, List<http.Request> reqs}) harness({
    required bool enabled,
    bool active = true,
    bool requiresElevation = false,
    int rows = 2,
  }) {
    final reqs = <http.Request>[];
    var isEnabled = enabled;
    final mock = MockClient((request) async {
      reqs.add(request);
      final path = request.url.path;
      if (path.endsWith('/file-history/status')) {
        return http.Response(
          jsonEncode({
            'enabled': isEnabled,
            'active': isEnabled && active,
            'requires_elevation': isEnabled && requiresElevation,
            'retention_days': 7,
            'row_count': rows,
          }),
          200,
        );
      }
      if (path.endsWith('/file-history/config')) {
        isEnabled = (jsonDecode(request.body) as Map)['enabled'] as bool;
        return http.Response(
          jsonEncode({
            'enabled': isEnabled,
            'active': false,
            'requires_elevation': false,
            'retention_days': 7,
            'row_count': rows,
          }),
          200,
        );
      }
      if (path.endsWith('/file-history')) {
        if (request.method == 'DELETE') return http.Response('', 204);
        return http.Response(
          jsonEncode({
            'entries': [
              {
                'binary_id': 1,
                'process_name': 'app.exe',
                'path': r'C:\Users\me\notes.txt',
                'ops': ['read', 'write'],
                'read_bytes': 2048,
                'write_bytes': 512,
                'event_count': 6,
                'first_seen_ms': 1700000000000,
                'last_seen_ms': 1700000060000,
              },
            ],
          }),
          200,
        );
      }
      return http.Response('{}', 200);
    });
    final api = OpenControlApiClient(httpClient: mock);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });
    return (ctrl: ctrl, reqs: reqs);
  }

  Future<void> openDialogHistoryTab(
    WidgetTester tester,
    MonitorController ctrl, {
    String binaryName = 'app.exe',
  }) async {
    tester.view.physicalSize = const Size(1200, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });
    final theme = ThemeController();
    addTearDown(theme.dispose);
    await tester.pumpWidget(
      MaterialApp(
        theme: theme.buildActiveTheme(),
        home: Scaffold(
          body: ProcessFilesDialog(
            controller: ctrl,
            binaryId: 1,
            binaryName: binaryName,
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 50));
    await tester.tap(find.text('History'));
    // Status and entries are two sequential requests, so give them a few frames.
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  testWidgets('History tab lists recorded access for the selected app', (
    tester,
  ) async {
    final h = harness(enabled: true);
    await openDialogHistoryTab(tester, h.ctrl);

    expect(find.text(r'C:\Users\me\notes.txt'), findsOneWidget);
    expect(find.text('R'), findsOneWidget);
    expect(find.text('W'), findsOneWidget);
    expect(find.textContaining('Recording'), findsOneWidget);
    expect(find.text('Enable recording'), findsNothing);

    final q = h.reqs
        .lastWhere((r) => r.url.path.endsWith('/file-history'))
        .url
        .queryParameters;
    expect(q['binary_id'], '1');
    expect(int.parse(q['from_ms']!), greaterThan(0));
  });

  testWidgets('History tab offers to enable recording when it is off', (
    tester,
  ) async {
    final h = harness(enabled: false, rows: 0);
    await openDialogHistoryTab(tester, h.ctrl);

    expect(find.text('Enable recording'), findsOneWidget);
    await tester.tap(find.text('Enable recording'));
    await tester.pump(const Duration(milliseconds: 100));

    final put = h.reqs.lastWhere((r) => r.url.path.endsWith('/file-history/config'));
    expect(put.method, 'PUT');
    expect(jsonDecode(put.body), {'enabled': true, 'retention_days': 7});
    expect(find.text('Enable recording'), findsNothing);
  });

  testWidgets('History tab explains when the service is not elevated', (
    tester,
  ) async {
    final h = harness(enabled: true, active: false, requiresElevation: true);
    await openDialogHistoryTab(tester, h.ctrl);
    expect(find.textContaining('not running as'), findsOneWidget);
  });

  testWidgets('Settings card toggles recording and clears with confirmation', (
    tester,
  ) async {
    final h = harness(enabled: false, rows: 3);
    final theme = ThemeController();
    addTearDown(theme.dispose);
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });
    await tester.pumpWidget(
      MaterialApp(
        theme: theme.buildActiveTheme(),
        home: Scaffold(body: FileHistoryCard(controller: h.ctrl)),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('Off. Nothing is being recorded'), findsOneWidget);

    await tester.tap(find.byType(Switch));
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      h.reqs.any((r) =>
          r.method == 'PUT' &&
          r.url.path.endsWith('/file-history/config') &&
          (jsonDecode(r.body) as Map)['enabled'] == true),
      isTrue,
    );

    // Clearing asks first; cancelling sends nothing.
    await tester.tap(find.text('Clear history'));
    await tester.pump(const Duration(milliseconds: 200));
    expect(find.text('Clear file access history?'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pump(const Duration(milliseconds: 200));
    expect(h.reqs.where((r) => r.method == 'DELETE'), isEmpty);

    await tester.tap(find.text('Clear history'));
    await tester.pump(const Duration(milliseconds: 200));
    await tester.tap(find.widgetWithText(FilledButton, 'Clear history'));
    await tester.pump(const Duration(milliseconds: 200));
    expect(h.reqs.where((r) => r.method == 'DELETE').length, 1);
  });

  testWidgets('History reloads itself while showing Now, and only then', (tester) async {
    final h = harness(enabled: true);
    await openDialogHistoryTab(tester, h.ctrl);
    int historyCalls() => h.reqs
        .where((r) => r.method == 'GET' && r.url.path.endsWith('/file-history'))
        .length;
    final first = historyCalls();
    expect(first, 1);

    await tester.pump(historyRefreshInterval + const Duration(seconds: 1));
    await tester.pump(const Duration(milliseconds: 100));
    expect(historyCalls(), first + 1, reason: 'Now refreshes on its own');
    await tester.pump(historyRefreshInterval);
    await tester.pump(const Duration(milliseconds: 100));
    expect(historyCalls(), first + 2);

    // Switch to a fixed range: no more background reloads.
    await tester.tap(find.textContaining('Now'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Last hour').last);
    await tester.pump(const Duration(milliseconds: 300));
    final settled = historyCalls();
    await tester.pump(historyRefreshInterval * 3);
    expect(historyCalls(), settled);
  });

  testWidgets('A slow History reload is not restarted by the next timer tick', (tester) async {
    var slow = false;
    final gates = <Completer<void>>[];
    var historyCalls = 0;
    final mock = MockClient((request) async {
      if (request.url.path.endsWith('/file-history/status')) {
        return http.Response(
          jsonEncode({
            'enabled': true,
            'active': true,
            'requires_elevation': false,
            'retention_days': 7,
            'row_count': 1,
          }),
          200,
        );
      }
      if (!request.url.path.endsWith('/file-history')) {
        return http.Response('{}', 200); // e.g. the Open Files tab the dialog loads first
      }
      historyCalls++;
      if (slow) {
        final gate = Completer<void>();
        gates.add(gate);
        await gate.future;
      }
      return http.Response(
        jsonEncode({
          'entries': [
            {
              'binary_id': 1,
              'process_name': 'app.exe',
              'path': 'C:\\data\\fresh_$historyCalls.txt',
              'ops': ['write'],
              'first_seen_ms': 1,
              'last_seen_ms': 2,
            },
          ],
        }),
        200,
      );
    });
    final api = OpenControlApiClient(httpClient: mock);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });
    await openDialogHistoryTab(tester, ctrl);
    expect(historyCalls, 1);

    slow = true;
    await tester.pump(historyRefreshInterval + const Duration(seconds: 1));
    expect(historyCalls, 2, reason: 'the first automatic reload starts');
    // The reload takes ~12 s (more than one timer period, less than the 15 s API timeout):
    // the next tick must not start a second request that would invalidate this one.
    await tester.pump(historyRefreshInterval + const Duration(seconds: 1));
    expect(historyCalls, 2, reason: 'ticks are skipped while a reload is in flight');

    // When it finally answers, its data is shown (it was not invalidated by newer requests).
    gates.single.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.textContaining('fresh_2.txt'), findsOneWidget);

    // And automatic reloading resumes afterwards.
    await tester.pump(historyRefreshInterval + const Duration(seconds: 1));
    expect(historyCalls, 3);
    gates.last.complete();
    await tester.pump(const Duration(milliseconds: 100));
  });

  testWidgets('History says when the list was cut off at the query limit', (tester) async {
    final mock = MockClient((request) async {
      if (request.url.path.endsWith('/file-history/status')) {
        return http.Response(
          jsonEncode({
            'enabled': true,
            'active': true,
            'requires_elevation': false,
            'retention_days': 7,
            'row_count': 5000,
          }),
          200,
        );
      }
      return http.Response(
        jsonEncode({
          'entries': [
            for (var i = 0; i < historyQueryLimit; i++)
              {
                'binary_id': 1,
                'process_name': 'app.exe',
                'path': 'C:\\data\\f$i.bin',
                'ops': ['write'],
                'first_seen_ms': 1,
                'last_seen_ms': 2,
              },
          ],
        }),
        200,
      );
    });
    final api = OpenControlApiClient(httpClient: mock);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });
    await openDialogHistoryTab(tester, ctrl);
    expect(find.textContaining('Showing the first $historyQueryLimit files'), findsOneWidget);
  });

  test('the service is recognised as the app that is never recorded', () {
    expect(isOpenControlService('opencontrol-service.exe'), isTrue);
    expect(isOpenControlService('OpenControl-Service.EXE'), isTrue);
    expect(isOpenControlService('opencontrol_ui.exe'), isFalse);
    expect(isOpenControlService('chrome.exe'), isFalse);
  });

  testWidgets('History explains why the service itself has no history', (tester) async {
    final mock = MockClient((request) async {
      if (request.url.path.endsWith('/file-history/status')) {
        return http.Response(
          jsonEncode({
            'enabled': true,
            'active': true,
            'requires_elevation': false,
            'retention_days': 7,
            'row_count': 5,
          }),
          200,
        );
      }
      return http.Response(jsonEncode({'entries': []}), 200);
    });
    final api = OpenControlApiClient(httpClient: mock);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });
    await openDialogHistoryTab(tester, ctrl, binaryName: 'opencontrol-service.exe');
    expect(find.textContaining('never recorded'), findsOneWidget);
    expect(find.text('No recorded file access in this period.'), findsNothing);
    expect(find.textContaining('grouped in $historyBucketSecs-second steps'), findsOneWidget);
  });

  testWidgets('Retention cannot be changed while a config update is pending', (
    tester,
  ) async {
    final puts = <Map<String, dynamic>>[];
    final release = Completer<void>();
    final mock = MockClient((request) async {
      if (request.method == 'PUT') {
        puts.add(jsonDecode(request.body) as Map<String, dynamic>);
        await release.future; // the first response is slow
      }
      final enabled = request.method == 'PUT'
          ? (jsonDecode(request.body) as Map)['enabled']
          : true;
      return http.Response(
        jsonEncode({
          'enabled': enabled,
          'active': false,
          'requires_elevation': false,
          'retention_days': 7,
          'row_count': 1,
        }),
        200,
      );
    });
    final api = OpenControlApiClient(httpClient: mock);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });
    final theme = ThemeController();
    addTearDown(theme.dispose);
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });
    await tester.pumpWidget(
      MaterialApp(
        theme: theme.buildActiveTheme(),
        home: Scaffold(body: FileHistoryCard(controller: ctrl)),
      ),
    );
    await tester.pump(const Duration(milliseconds: 100));

    await tester.tap(find.byType(Switch)); // turn recording off; response still pending
    await tester.pump(const Duration(milliseconds: 100));
    expect(puts.single['enabled'], isFalse);

    await tester.tap(find.byTooltip('Retention'));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('30 day(s)'));
    await tester.pump(const Duration(milliseconds: 300));
    expect(puts, hasLength(1), reason: 'no second PUT carrying the stale enabled=true');

    release.complete();
    await tester.pump(const Duration(milliseconds: 100));
  });

  test('historyWindowFor maps each scope to a query window', () {
    const now = 1700000600000;
    const moment = 1700000000000;

    final nowW = historyWindowFor(HistoryScope.now, nowMs: now);
    expect((nowW.toMs, now - nowW.fromMs), (now, 120000));

    // Activity is bucketed by event time, so the moment window is exactly the moment.
    final m = historyWindowFor(
      HistoryScope.moment,
      nowMs: now,
      momentMs: moment,
      momentWindowSecs: 10,
    );
    expect(m.fromMs, moment - 5000);
    expect(m.toMs, moment + 5000);

    expect(historyWindowFor(HistoryScope.all, nowMs: now).fromMs, 0);
    final day = historyWindowFor(HistoryScope.day, nowMs: now);
    expect(now - day.fromMs, 24 * 3600 * 1000);
  });

  testWidgets('History tab defaults to the present when live', (tester) async {
    final h = harness(enabled: true);
    await openDialogHistoryTab(tester, h.ctrl);

    expect(find.text('Now (last 2 min)'), findsOneWidget);
    final q = h.reqs
        .lastWhere((r) => r.url.path.endsWith('/file-history'))
        .url
        .queryParameters;
    final span = int.parse(q['to_ms']!) - int.parse(q['from_ms']!);
    expect(span, 120000);
    // No moment is selected, so there is no "Selected moment" choice.
    await tester.tap(find.text('Now (last 2 min)'));
    await tester.pump(const Duration(milliseconds: 200));
    expect(find.textContaining('Selected moment'), findsNothing);
    expect(find.text('All time'), findsOneWidget);
  });

  testWidgets(
    'Dialog opens on History for a selected moment and can widen to all time',
    (tester) async {
      final h = harness(enabled: true);
      const moment = 1700000000000;
      await h.ctrl.inspectMoment(moment, moment - 10000, moment + 10000);
      expect(h.ctrl.isLive, isFalse);

      tester.view.physicalSize = const Size(1200, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(() {
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
      });
      final theme = ThemeController();
      addTearDown(theme.dispose);
      await tester.pumpWidget(
        MaterialApp(
          theme: theme.buildActiveTheme(),
          home: Scaffold(
            body: ProcessFilesDialog(
              controller: h.ctrl,
              binaryId: 1,
              binaryName: 'app.exe',
            ),
          ),
        ),
      );
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }

      // Starts on History, scoped to the selected moment.
      expect(find.textContaining('Selected moment'), findsOneWidget);
      var q = h.reqs
          .lastWhere((r) => r.url.path.endsWith('/file-history'))
          .url
          .queryParameters;
      final win = h.ctrl.momentWindowSecs * 500;
      expect(int.parse(q['from_ms']!), moment - win);
      expect(int.parse(q['to_ms']!), moment + win);

      // Widen to all time.
      await tester.tap(find.textContaining('Selected moment'));
      await tester.pump(const Duration(milliseconds: 200));
      await tester.tap(find.text('All time'));
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 100));
      }
      q = h.reqs
          .lastWhere((r) => r.url.path.endsWith('/file-history'))
          .url
          .queryParameters;
      expect(q['from_ms'], '0');

      // The Open Files tab is honest that it only knows the present.
      await tester.tap(find.text('Open Files'));
      await tester.pump(const Duration(milliseconds: 200));
      expect(find.textContaining('always shows what is open right now'),
          findsOneWidget);
    },
  );
}
