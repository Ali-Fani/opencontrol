import 'dart:async';
import 'dart:convert';

import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:opencontrol_ui/models/models.dart';
import 'package:opencontrol_ui/screens/monitor_screen.dart';
import 'package:opencontrol_ui/services/api_client.dart';
import 'package:opencontrol_ui/services/error_reporting_service.dart';
import 'package:opencontrol_ui/services/update_service.dart';
import 'package:opencontrol_ui/state/monitor_controller.dart';
import 'package:opencontrol_ui/state/settings_controller.dart';
import 'package:opencontrol_ui/state/theme_controller.dart';
import 'package:opencontrol_ui/utils/formatters.dart';
import 'package:opencontrol_ui/widgets/app_inspector_drawer.dart';
import 'package:opencontrol_ui/widgets/timeline_chart.dart';

void main() {
  test('Formatters.bytes formats human readable sizes', () {
    expect(Formatters.bytes(512), '512 B');
    expect(Formatters.bytes(1024), '1.0 KB');
  });

  test('UpdateService.isNewerVersion compares semver tags', () {
    expect(UpdateService.isNewerVersion('v0.2.0', '0.1.0'), isTrue);
    expect(UpdateService.isNewerVersion('v0.1.1', '0.1.0+1'), isTrue);
    expect(UpdateService.isNewerVersion('v0.1.0', '0.1.0'), isFalse);
    expect(UpdateService.isNewerVersion('0.0.9', '0.1.0'), isFalse);
    expect(UpdateService.isNewerVersion('v1.0.0-rc1', '0.9.9'), isTrue);
  });

  test('ErrorReportingService.scrubPii redacts Windows user paths', () {
    const raw =
        r'SqliteFailure at C:\Users\Alice\AppData\Local\OpenControl\metrics.db and d:\users\Bob.Smith\temp.txt';
    final scrubbed = ErrorReportingService.scrubPii(raw);
    expect(scrubbed, isNot(contains('Alice')));
    expect(scrubbed, isNot(contains('Bob.Smith')));
    expect(
      scrubbed,
      contains(r'C:\Users\<redacted>\AppData\Local\OpenControl\metrics.db'),
    );
    expect(scrubbed, contains(r'C:\Users\<redacted>\temp.txt'));
  });

  test('DiskSample.fromJson parses fields and computes totalBps', () {
    final sample = DiskSample.fromJson({
      'ts_ms': 1700000000000,
      'disk_id': 'C:',
      'label': 'Local Disk (C:)',
      'read_bps': 102400,
      'write_bps': 51200,
    });
    expect(sample.tsMs, 1700000000000);
    expect(sample.diskId, 'C:');
    expect(sample.label, 'Local Disk (C:)');
    expect(sample.readBps, 102400);
    expect(sample.writeBps, 51200);
    expect(sample.totalBps, 153600);
  });

  test('NetIfSample.fromJson parses fields and computes totalBps', () {
    final sample = NetIfSample.fromJson({
      'ts_ms': 1700000001000,
      'if_id': 'eth0',
      'label': 'Ethernet',
      'rx_bps': 4096,
      'tx_bps': 2048,
    });
    expect(sample.tsMs, 1700000001000);
    expect(sample.ifId, 'eth0');
    expect(sample.label, 'Ethernet');
    expect(sample.rxBps, 4096);
    expect(sample.txBps, 2048);
    expect(sample.totalBps, 6144);
  });

  test('LiveSnapshot.fromJson parses with and without disks/interfaces', () {
    final sysJson = {
      'ts_ms': 1700000002000,
      'cpu_pct': 12.5,
      'mem_used_bytes': 8000000000,
      'mem_total_bytes': 16000000000,
      'disk_read_bps': 1000,
      'disk_write_bps': 2000,
      'net_rx_bps': 3000,
      'net_tx_bps': 4000,
      'gpu_pct': 5.0,
      'temp_cpu_c': null,
      'temp_gpu_c': null,
      'process_count': 42,
    };

    final withoutDevices = LiveSnapshot.fromJson({
      'system': sysJson,
      'processes': <dynamic>[],
    });
    expect(withoutDevices.disks, isEmpty);
    expect(withoutDevices.interfaces, isEmpty);

    final withDevices = LiveSnapshot.fromJson({
      'system': sysJson,
      'processes': <dynamic>[],
      'disks': [
        {
          'ts_ms': 1700000002000,
          'disk_id': '0 C:',
          'label': 'C:',
          'read_bps': 1000,
          'write_bps': 2000,
        },
      ],
      'interfaces': [
        {
          'ts_ms': 1700000002000,
          'if_id': 'Wi-Fi',
          'label': 'Wi-Fi',
          'rx_bps': 3000,
          'tx_bps': 4000,
        },
      ],
    });
    expect(withDevices.disks.length, 1);
    expect(withDevices.disks.first.diskId, '0 C:');
    expect(withDevices.disks.first.totalBps, 3000);
    expect(withDevices.interfaces.length, 1);
    expect(withDevices.interfaces.first.ifId, 'Wi-Fi');
    expect(withDevices.interfaces.first.totalBps, 7000);

    final raidDisk = DiskSample.fromJson({
      'ts_ms': 1700000003000,
      'disk_id': 'raid:0+2',
      'label': 'RAID (Disk 0 + Disk 2)',
      'read_bps': 5000,
      'write_bps': 1000,
      'raid_group': 'RAID (Disk 0 + Disk 2)',
      'is_raid_virtual': true,
    });
    expect(raidDisk.raidGroup, 'RAID (Disk 0 + Disk 2)');
    expect(raidDisk.isRaidVirtual, isTrue);

    final plainDisk = DiskSample.fromJson({
      'ts_ms': 1700000003000,
      'disk_id': 'Disk 3',
      'label': 'Disk 3 · Lexar SSD',
      'read_bps': 100,
      'write_bps': 200,
    });
    expect(plainDisk.raidGroup, isNull);
    expect(plainDisk.isRaidVirtual, isFalse);
  });

  test('PerDeviceConfig.fromJson and toJson handle exclusions safely', () {
    final empty = PerDeviceConfig.fromJson(const {});
    expect(empty.enabled, isFalse);
    expect(empty.excludedDisks, isEmpty);
    expect(empty.excludedInterfaces, isEmpty);

    final parsed = PerDeviceConfig.fromJson({
      'enabled': true,
      'excluded_disks': ['Disk 0', 'Disk 2'],
      'excluded_interfaces': ['Ethernet-Npcap Packet Driver (NPCAP)-0000'],
    });
    expect(parsed.enabled, isTrue);
    expect(parsed.excludedDisks, ['Disk 0', 'Disk 2']);
    expect(parsed.excludedInterfaces, ['Ethernet-Npcap Packet Driver (NPCAP)-0000']);
    expect(parsed.toJson()['excluded_disks'], ['Disk 0', 'Disk 2']);
  });

  test('NetIfSample.fromJson parses parent_if_id, if_kind, and description', () {
    final child = NetIfSample.fromJson({
      'ts_ms': 1700000004000,
      'if_id': 'vEthernet (WSL (Hyper-V firewall))',
      'label': 'vEthernet (WSL (Hyper-V firewall))',
      'rx_bps': 100,
      'tx_bps': 200,
      'parent_if_id': 'Ethernet',
      'if_kind': 'virtual',
      'description': 'Hyper-V Virtual Ethernet Adapter #2',
    });
    expect(child.parentIfId, 'Ethernet');
    expect(child.ifKind, 'virtual');
    expect(child.description, 'Hyper-V Virtual Ethernet Adapter #2');

    final legacy = NetIfSample.fromJson({
      'ts_ms': 1700000004000,
      'if_id': 'Ethernet',
      'label': 'Ethernet',
      'rx_bps': 100,
      'tx_bps': 200,
    });
    expect(legacy.parentIfId, isNull);
    expect(legacy.ifKind, isNull);
    expect(legacy.description, isNull);
  });

  group('TimelineChart hover tooltip', () {
    const startMs = 1700000000000;
    const endMs = 1700000060000;
    final samples = [
      const SystemSample(
        tsMs: startMs + 30000,
        cpuPct: 10.0,
        memUsedBytes: 4096,
        memTotalBytes: 8192,
        diskReadBps: 2048,
        diskWriteBps: 1024,
        netRxBps: 512,
        netTxBps: 256,
        gpuPct: null,
        tempCpuC: null,
        tempGpuC: null,
        processCount: 10,
      ),
    ];

    testWidgets(
      'hides system-wide processes and shows Read/Write when isDeviceFiltered is true',
      (tester) async {
        var loadHoverCalled = false;
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: SizedBox(
                width: 600,
                height: 320,
                child: TimelineChart(
                  samples: samples,
                  rangeStartMs: startMs,
                  rangeEndMs: endMs,
                  viewStartMs: startMs,
                  viewEndMs: endMs,
                  isLive: false,
                  activeTab: MonitorTab.disk,
                  isDeviceFiltered: true,
                  pins: const [],
                  accentColor: Colors.blue,
                  loadHoverApps: (_) async {
                    loadHoverCalled = true;
                    return const [];
                  },
                ),
              ),
            ),
          ),
        );

        final gesture =
            await tester.createGesture(kind: PointerDeviceKind.mouse);
        await gesture.addPointer(location: Offset.zero);
        addTearDown(gesture.removePointer);

        final chartBox = tester.getRect(find.byType(TimelineChart));
        await gesture.moveTo(Offset(chartBox.center.dx, chartBox.top + 80));
        await tester.pump(const Duration(milliseconds: 150));

        expect(loadHoverCalled, isFalse);
        expect(find.text('Read'), findsOneWidget);
        expect(find.text('2.0 KB/s'), findsOneWidget);
        expect(find.text('Write'), findsOneWidget);
        expect(find.text('1.0 KB/s'), findsOneWidget);
        expect(
          find.text('Enable Admin ETW in Settings for per-app I/O'),
          findsOneWidget,
        );
      },
    );

    testWidgets(
      'shows sorted per-device processes when isDeviceFiltered and etwActive are true',
      (tester) async {
        var loadHoverCalled = false;
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: SizedBox(
                width: 600,
                height: 360,
                child: TimelineChart(
                  samples: samples,
                  rangeStartMs: startMs,
                  rangeEndMs: endMs,
                  viewStartMs: startMs,
                  viewEndMs: endMs,
                  isLive: false,
                  activeTab: MonitorTab.disk,
                  isDeviceFiltered: true,
                  etwActive: true,
                  pins: const [],
                  accentColor: Colors.blue,
                  loadHoverApps: (_) async {
                    loadHoverCalled = true;
                    return const [
                      AppAggregate(
                        binaryId: 1,
                        name: 'low_io.exe',
                        path: r'C:\low_io.exe',
                        company: null,
                        signerCn: null,
                        isSigned: true,
                        avgCpuPct: 1.0,
                        maxCpuPct: 2.0,
                        avgMemBytes: 1024,
                        maxMemBytes: 2048,
                        totalDiskReadBytes: 4096,
                        totalDiskWriteBytes: 0,
                        totalNetRxBytes: 0,
                        totalNetTxBytes: 0,
                        maxInstanceCount: 1,
                      ),
                      AppAggregate(
                        binaryId: 2,
                        name: 'high_io.exe',
                        path: r'C:\high_io.exe',
                        company: null,
                        signerCn: null,
                        isSigned: true,
                        avgCpuPct: 1.0,
                        maxCpuPct: 2.0,
                        avgMemBytes: 1024,
                        maxMemBytes: 2048,
                        totalDiskReadBytes: 40960,
                        totalDiskWriteBytes: 0,
                        totalNetRxBytes: 0,
                        totalNetTxBytes: 0,
                        maxInstanceCount: 1,
                      ),
                    ];
                  },
                ),
              ),
            ),
          ),
        );

        final gesture =
            await tester.createGesture(kind: PointerDeviceKind.mouse);
        await gesture.addPointer(location: Offset.zero);
        addTearDown(gesture.removePointer);

        final chartBox = tester.getRect(find.byType(TimelineChart));
        await gesture.moveTo(Offset(chartBox.center.dx, chartBox.top + 80));
        await tester.pump(const Duration(milliseconds: 150));

        expect(loadHoverCalled, isTrue);
        expect(find.text('Read'), findsOneWidget);
        expect(find.text('Write'), findsOneWidget);
        expect(find.text('high_io.exe'), findsOneWidget);
        expect(find.text('low_io.exe'), findsOneWidget);
        expect(
          tester.getTopLeft(find.text('high_io.exe')).dy,
          lessThan(tester.getTopLeft(find.text('low_io.exe')).dy),
        );
      },
    );

    testWidgets(
      'calls loadHoverApps and divides 4s disk total by 4 when isDeviceFiltered is false',
      (tester) async {
        var loadHoverCalled = false;
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: SizedBox(
                width: 600,
                height: 320,
                child: TimelineChart(
                  samples: samples,
                  rangeStartMs: startMs,
                  rangeEndMs: endMs,
                  viewStartMs: startMs,
                  viewEndMs: endMs,
                  isLive: false,
                  activeTab: MonitorTab.disk,
                  isDeviceFiltered: false,
                  hoverWindowSecs: 4,
                  pins: const [],
                  accentColor: Colors.blue,
                  loadHoverApps: (_) async {
                    loadHoverCalled = true;
                    return const [
                      AppAggregate(
                        binaryId: 1,
                        name: 'backup_tool.exe',
                        path: r'C:\backup_tool.exe',
                        company: null,
                        signerCn: null,
                        isSigned: true,
                        avgCpuPct: 1.0,
                        maxCpuPct: 2.0,
                        avgMemBytes: 1024,
                        maxMemBytes: 2048,
                        totalDiskReadBytes: 4096,
                        totalDiskWriteBytes: 0,
                        totalNetRxBytes: 0,
                        totalNetTxBytes: 0,
                        maxInstanceCount: 1,
                      ),
                    ];
                  },
                ),
              ),
            ),
          ),
        );

        final gesture =
            await tester.createGesture(kind: PointerDeviceKind.mouse);
        await gesture.addPointer(location: Offset.zero);
        addTearDown(gesture.removePointer);

        final chartBox = tester.getRect(find.byType(TimelineChart));
        await gesture.moveTo(Offset(chartBox.center.dx, chartBox.top + 80));
        await tester.pump(const Duration(milliseconds: 150));

        expect(loadHoverCalled, isTrue);
        expect(find.text('Read'), findsOneWidget);
        expect(find.text('2.0 KB/s'), findsOneWidget);
        expect(find.text('Write'), findsOneWidget);
        expect(find.text('backup_tool.exe'), findsOneWidget);
        expect(find.text('1.0 KB/s'), findsNWidgets(2));
        expect(find.text('4.0 KB/s'), findsNothing);
      },
    );

    testWidgets(
      'displays GPU temp/VRAM/power and sorts apps by avgGpuPct on MonitorTab.gpu',
      (tester) async {
        final gpuSamples = [
          const SystemSample(
            tsMs: startMs + 30000,
            cpuPct: 12.0,
            memUsedBytes: 4096,
            memTotalBytes: 8192,
            diskReadBps: 0,
            diskWriteBps: 0,
            netRxBps: 0,
            netTxBps: 0,
            gpuPct: 64.5,
            tempCpuC: 55.0,
            tempGpuC: 72.0,
            gpuVramUsedBytes: 4 * 1024 * 1024 * 1024,
            gpuVramTotalBytes: 12 * 1024 * 1024 * 1024,
            gpuPowerW: 185.0,
            processCount: 10,
          ),
        ];

        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: SizedBox(
                width: 600,
                height: 360,
                child: TimelineChart(
                  samples: gpuSamples,
                  rangeStartMs: startMs,
                  rangeEndMs: endMs,
                  viewStartMs: startMs,
                  viewEndMs: endMs,
                  isLive: false,
                  activeTab: MonitorTab.gpu,
                  pins: const [],
                  accentColor: Colors.blue,
                  loadHoverApps: (_) async {
                    return const [
                      AppAggregate(
                        binaryId: 1,
                        name: 'cpu_heavy.exe',
                        path: r'C:\cpu_heavy.exe',
                        company: null,
                        signerCn: null,
                        isSigned: true,
                        avgCpuPct: 80.0,
                        maxCpuPct: 90.0,
                        avgMemBytes: 1024,
                        maxMemBytes: 2048,
                        totalDiskReadBytes: 0,
                        totalDiskWriteBytes: 0,
                        totalNetRxBytes: 0,
                        totalNetTxBytes: 0,
                        avgGpuPct: 5.0,
                        avgGpuVramBytes: 0,
                        maxInstanceCount: 1,
                      ),
                      AppAggregate(
                        binaryId: 2,
                        name: 'gpu_renderer.exe',
                        path: r'C:\gpu_renderer.exe',
                        company: null,
                        signerCn: null,
                        isSigned: true,
                        avgCpuPct: 10.0,
                        maxCpuPct: 15.0,
                        avgMemBytes: 1024,
                        maxMemBytes: 2048,
                        totalDiskReadBytes: 0,
                        totalDiskWriteBytes: 0,
                        totalNetRxBytes: 0,
                        totalNetTxBytes: 0,
                        avgGpuPct: 58.0,
                        avgGpuVramBytes: 2 * 1024 * 1024 * 1024,
                        maxInstanceCount: 1,
                      ),
                    ];
                  },
                ),
              ),
            ),
          ),
        );

        final gesture =
            await tester.createGesture(kind: PointerDeviceKind.mouse);
        await gesture.addPointer(location: Offset.zero);
        addTearDown(gesture.removePointer);

        final chartBox = tester.getRect(find.byType(TimelineChart));
        await gesture.moveTo(Offset(chartBox.center.dx, chartBox.top + 80));
        await tester.pump(const Duration(milliseconds: 150));

        expect(find.text('GPU Temp'), findsOneWidget);
        expect(find.text('72°C'), findsOneWidget);
        expect(find.text('VRAM'), findsOneWidget);
        expect(find.text('4.0 GB / 12.0 GB'), findsOneWidget);
        expect(find.text('Power'), findsOneWidget);
        expect(find.text('185 W'), findsOneWidget);

        expect(find.text('gpu_renderer.exe'), findsOneWidget);
        expect(find.text('cpu_heavy.exe'), findsOneWidget);
        expect(find.text('58.0% · 2.0 GB'), findsOneWidget);
        expect(find.text('5.0%'), findsOneWidget);
        expect(
          tester.getTopLeft(find.text('gpu_renderer.exe')).dy,
          lessThan(tester.getTopLeft(find.text('cpu_heavy.exe')).dy),
        );
      },
    );
  });

  test('GPU telemetry models parse new and legacy JSON payloads safely', () {
    final gpu = GpuDeviceSample.fromJson({
      'ts_ms': 1700000005000,
      'gpu_id': 'gpu:0',
      'name': 'NVIDIA GeForce RTX 4070',
      'vendor': 'nvidia',
      'utilization_pct': 42.5,
      'engine_3d_pct': 40.0,
      'engine_copy_pct': 2.0,
      'engine_video_decode_pct': 10.0,
      'engine_video_encode_pct': 0.0,
      'engine_compute_pct': 5.5,
      'vram_used_bytes': 3221225472,
      'vram_total_bytes': 12884901888,
      'shared_mem_used_bytes': 268435456,
      'shared_mem_total_bytes': 8589934592,
      'temp_c': 58.0,
      'temp_hotspot_c': 69.0,
      'power_w': 142.0,
      'power_limit_w': 200.0,
      'clock_core_mhz': 2475,
      'clock_mem_mhz': 10501,
      'fan_speed_pct': 45.0,
      'fan_rpm': 1450,
    });
    expect(gpu.gpuId, 'gpu:0');
    expect(gpu.name, 'NVIDIA GeForce RTX 4070');
    expect(gpu.engine3dPct, 40.0);
    expect(gpu.tempHotspotC, 69.0);
    expect(gpu.clockCoreMhz, 2475);
    expect(gpu.fanRpm, 1450);

    final gpuMinimal = GpuDeviceSample.fromJson(const {});
    expect(gpuMinimal.gpuId, '');
    expect(gpuMinimal.utilizationPct, 0.0);
    expect(gpuMinimal.vramUsedBytes, 0);

    final sysLegacy = SystemSample.fromJson({
      'ts_ms': 1,
      'cpu_pct': 1.0,
      'mem_used_bytes': 10,
      'mem_total_bytes': 20,
      'disk_read_bps': 0,
      'disk_write_bps': 0,
      'net_rx_bps': 0,
      'net_tx_bps': 0,
      'process_count': 1,
    });
    expect(sysLegacy.gpuVramUsedBytes, isNull);
    expect(sysLegacy.gpuVramTotalBytes, isNull);
    expect(sysLegacy.gpuPowerW, isNull);

    final aggLegacy = AppAggregate.fromJson({
      'binary_id': 1,
      'name': 'a.exe',
      'path': r'C:\a.exe',
      'is_signed': false,
      'avg_cpu_pct': 1.0,
      'max_cpu_pct': 2.0,
      'avg_mem_bytes': 100,
      'max_mem_bytes': 200,
      'total_disk_read_bytes': 0,
      'total_disk_write_bytes': 0,
      'total_net_rx_bytes': 0,
      'total_net_tx_bytes': 0,
      'max_instance_count': 1,
    });
    expect(aggLegacy.avgGpuPct, 0.0);
    expect(aggLegacy.avgGpuVramBytes, 0);

    final proc = RunningProcess.fromJson({
      'pid': 123,
      'binary_id': 7,
      'name': 'blender.exe',
      'path': r'C:\blender.exe',
      'start_time_ms': 100,
      'cpu_pct': 5.0,
      'mem_bytes': 1024,
      'disk_read_bps': 0,
      'disk_write_bps': 0,
      'gpu_pct': 55.0,
      'gpu_vram_bytes': 1073741824,
      'gpu_shared_bytes': 134217728,
      'is_signed': true,
    });
    expect(proc.gpuVramBytes, 1073741824);
    expect(proc.gpuSharedBytes, 134217728);
  });

  test('MonitorController selects GPU, fetches history, and projects chartSamples',
      () async {
    final mockHttp = MockClient((request) async {
      if (request.url.path.endsWith('/history/gpus')) {
        expect(request.url.queryParameters['gpu_id'], 'gpu:0');
        return http.Response(
          jsonEncode([
            {
              'ts_ms': 1700000010000,
              'gpu_id': 'gpu:0',
              'name': 'RTX 4070',
              'vendor': 'nvidia',
              'utilization_pct': 77.0,
              'vram_used_bytes': 4000000000,
              'vram_total_bytes': 12000000000,
              'temp_c': 66.0,
              'power_w': 160.0,
            },
          ]),
          200,
        );
      }
      if (request.url.path.endsWith('/live')) {
        return http.Response(
          jsonEncode({
            'system': {
              'ts_ms': 1700000010000,
              'cpu_pct': 10.0,
              'mem_used_bytes': 4000,
              'mem_total_bytes': 8000,
              'disk_read_bps': 0,
              'disk_write_bps': 0,
              'net_rx_bps': 0,
              'net_tx_bps': 0,
              'gpu_pct': 77.0,
              'temp_gpu_c': 66.0,
              'process_count': 1,
            },
            'processes': <dynamic>[],
            'gpus': [
              {
                'ts_ms': 1700000010000,
                'gpu_id': 'gpu:0',
                'name': 'RTX 4070',
                'vendor': 'nvidia',
                'utilization_pct': 77.0,
                'vram_used_bytes': 4000000000,
                'vram_total_bytes': 12000000000,
                'temp_c': 66.0,
                'power_w': 160.0,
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
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });

    await ctrl.initialize();
    expect(ctrl.liveGpus.length, 1);
    expect(ctrl.knownGpuIds, ['gpu:0']);
    expect(ctrl.gpuLabelFor('gpu:0'), 'RTX 4070');

    ctrl.setActiveTab(MonitorTab.gpu);
    await ctrl.setSelectedGpuId('gpu:0');

    expect(ctrl.selectedGpuId, 'gpu:0');
    expect(ctrl.selectedGpu?.name, 'RTX 4070');
    expect(ctrl.chartSamples.length, 1);
    expect(ctrl.chartSamples.first.gpuPct, 77.0);
    expect(ctrl.chartSamples.first.tempGpuC, 66.0);
    expect(ctrl.chartSamples.first.gpuVramUsedBytes, 4000000000);
    expect(ctrl.chartSamples.first.gpuVramTotalBytes, 12000000000);
    expect(ctrl.chartSamples.first.gpuPowerW, 160.0);
  });

  testWidgets(
    'MonitorScreen GPU tab and AppInspectorDrawer render GPU telemetry & VRAM cleanly',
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
                'process_count': 2,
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
                {
                  'pid': 102,
                  'binary_id': 11,
                  'name': 'blender.exe',
                  'path': r'C:\Program Files\Blender\blender.exe',
                  'start_time_ms': 1000,
                  'cpu_pct': 3.0,
                  'mem_bytes': 256 * 1024 * 1024,
                  'disk_read_bps': 0,
                  'disk_write_bps': 0,
                  'gpu_pct': 7.0,
                  'gpu_vram_bytes': 1024 * 1024 * 1024,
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
                {
                  'ts_ms': 1700000020000,
                  'gpu_id': 'gpu:1',
                  'name': 'AMD Radeon Graphics',
                  'vendor': 'amd',
                  'utilization_pct': 4.0,
                  'vram_used_bytes': 268435456,
                  'vram_total_bytes': 536870912,
                  'temp_c': 44.0,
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
      final ctrl = MonitorController(api);
      final themeCtrl = ThemeController()
        ..setThemePreset(AppThemePreset.daylightClean);
      addTearDown(() {
        ctrl.dispose();
        themeCtrl.dispose();
        api.dispose();
      });

      await ctrl.initialize();
      ctrl.setActiveTab(MonitorTab.gpu);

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

      expect(find.text('All GPUs'), findsAtLeastNWidgets(1));
      expect(find.text('NVIDIA GeForce RTX 4070'), findsOneWidget);
      expect(find.text('AMD Radeon Graphics'), findsOneWidget);
      expect(find.text('3D 58%'), findsOneWidget);
      expect(find.text('Vid Dec 12%'), findsOneWidget);
      expect(find.text('blender'), findsOneWidget);
      // Aggregated GPU % (55 + 7 = 62.0%) and VRAM (2GB + 1GB = 3.0 GB)
      expect(find.text('3.0 GB'), findsOneWidget);

      // Verify AppInspectorDrawer aggregates gpuVramBytes alongside GPU %
      const detail = BinaryDetail(
        binary: BinaryInfo(
          id: 11,
          path: r'C:\Program Files\Blender\blender.exe',
          name: 'blender.exe',
          sha256: null,
          fileSize: 1024,
          company: 'Blender Foundation',
          description: 'Blender',
          fileVersion: '4.0',
          signerCn: 'Blender Foundation',
          isSigned: true,
          firstSeenMs: 1000,
          lastSeenMs: 2000,
        ),
        recentEvents: [],
        recentMetrics: [],
      );

      await tester.pumpWidget(
        MaterialApp(
          theme: themeCtrl.buildActiveTheme(),
          home: Scaffold(
            body: AppInspectorDrawer(
              controller: ctrl,
              detail: detail,
              isLoading: false,
              onClose: () {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 50));

      expect(find.text('GPU'), findsOneWidget);
      expect(find.text('62.0%'), findsOneWidget);
      expect(find.text('VRAM'), findsOneWidget);
      expect(find.text('3.0 GB'), findsOneWidget);
    },
  );

  test('OpenControlApiClient retries 401 after token reload and succeeds',
      () async {
    var calls = 0;
    final mockHttp = MockClient((request) async {
      calls++;
      if (calls == 1) {
        return http.Response('Unauthorized', 401);
      }
      return http.Response(
        jsonEncode({
          'version': '0.4.2',
          'uptime_secs': 5,
          'data_dir': r'C:\Data',
          'sys_1s_rows': 10,
          'app_1s_rows': 20,
          'binary_count': 2,
          'event_count': 1,
          'active_modules': ['cpu'],
        }),
        200,
      );
    });

    final api = OpenControlApiClient(httpClient: mockHttp);
    addTearDown(api.dispose);

    final health = await api.getHealth();
    expect(calls, 2);
    expect(health.version, '0.4.2');
  });

  test('MonitorController.inspectMoment retries once on TimeoutException',
      () async {
    var appsCalls = 0;
    final mockHttp = MockClient((request) async {
      if (request.url.path.endsWith('/history/apps')) {
        appsCalls++;
        if (appsCalls == 1) {
          throw TimeoutException('simulated timeout');
        }
        return http.Response(
          jsonEncode([
            {
              'binary_id': 7,
              'name': 'app.exe',
              'path': r'C:\Program Files\App\app.exe',
              'is_signed': true,
              'avg_cpu_pct': 14.5,
              'max_cpu_pct': 22.0,
              'avg_mem_bytes': 1024 * 1024,
              'max_mem_bytes': 2 * 1024 * 1024,
              'total_disk_read_bytes': 0,
              'total_disk_write_bytes': 0,
              'total_net_rx_bytes': 0,
              'total_net_tx_bytes': 0,
              'max_instance_count': 1,
            }
          ]),
          200,
        );
      }
      return http.Response('[]', 200);
    });

    final api = OpenControlApiClient(httpClient: mockHttp);
    final ctrl = MonitorController(api);
    addTearDown(() {
      ctrl.dispose();
      api.dispose();
    });

    await ctrl.inspectMoment(1700000010000, 1700000000000, 1700000020000);
    expect(appsCalls, 2);
    expect(ctrl.lastError, isNull);
    expect(ctrl.historicalApps.length, 1);
    expect(ctrl.historicalApps.first.name, 'app.exe');
  });

  test('SettingsController exposes ChartRefreshMode and Gaming Mode defaults',
      () async {
    final settings = SettingsController();
    addTearDown(settings.dispose);

    expect(settings.chartRefreshMode, ChartRefreshMode.balanced);
    expect(settings.disableHardwareAcceleration, isFalse);
    expect(settings.hardwareAccelerationRestartRequired, isFalse);

    await settings.setChartRefreshMode(ChartRefreshMode.powerSaver);
    expect(settings.chartRefreshMode, ChartRefreshMode.powerSaver);

    await settings.setDisableHardwareAcceleration(true);
    expect(settings.disableHardwareAcceleration, isTrue);
    expect(settings.hardwareAccelerationRestartRequired, isTrue);

    await settings.setDisableHardwareAcceleration(false);
    expect(settings.hardwareAccelerationRestartRequired, isFalse);
  });

  testWidgets('TimelineChart renders cleanly in powerSaver and balanced modes',
      (tester) async {
    final samples = [
      const SystemSample(
        tsMs: 1700000000000,
        cpuPct: 12.0,
        memUsedBytes: 4000,
        memTotalBytes: 8000,
        diskReadBps: 0,
        diskWriteBps: 0,
        netRxBps: 0,
        netTxBps: 0,
        gpuPct: 8.0,
        tempCpuC: null,
        tempGpuC: null,
        processCount: 10,
      ),
      const SystemSample(
        tsMs: 1700000001000,
        cpuPct: 24.0,
        memUsedBytes: 4000,
        memTotalBytes: 8000,
        diskReadBps: 0,
        diskWriteBps: 0,
        netRxBps: 0,
        netTxBps: 0,
        gpuPct: 14.0,
        tempCpuC: null,
        tempGpuC: null,
        processCount: 10,
      ),
    ];

    for (final mode in [
      ChartRefreshMode.powerSaver,
      ChartRefreshMode.balanced,
    ]) {
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SizedBox(
              width: 720,
              height: 300,
              child: TimelineChart(
                samples: samples,
                rangeStartMs: 1700000000000,
                rangeEndMs: 1700000060000,
                viewStartMs: 1700000000000,
                viewEndMs: 1700000060000,
                isLive: true,
                activeTab: MonitorTab.cpu,
                pins: const [],
                accentColor: Colors.indigo,
                refreshMode: mode,
              ),
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byType(TimelineChart), findsOneWidget);
    }
  });

  test('decimateChartPoints compacts dense points while preserving spikes', () {
    final points = <Offset>[];
    for (var i = 0; i < 1200; i++) {
      // 1,200 points squeezed into 300px (0.25px apart), with a sharp spike at i == 500
      final x = i * 0.25;
      final y = i == 500 ? 5.0 : 100.0;
      points.add(Offset(x, y));
    }

    final decimated = decimateChartPoints(points, minDx: 1.0);
    expect(decimated.length, lessThan(450));
    // Verify the spike (dy == 5.0) was preserved
    expect(decimated.any((p) => p.dy == 5.0), isTrue);
  });

  test('SettingsController defaults liteHardwareAcceleration to false', () {
    final controller = SettingsController();
    expect(controller.liteHardwareAcceleration, isFalse);
    expect(controller.hasLiteUiBinary, isFalse);
  });
}
