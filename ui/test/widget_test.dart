import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:opencontrol_ui/models/models.dart';
import 'package:opencontrol_ui/services/error_reporting_service.dart';
import 'package:opencontrol_ui/services/update_service.dart';
import 'package:opencontrol_ui/state/monitor_controller.dart';
import 'package:opencontrol_ui/utils/formatters.dart';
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
  });
}
