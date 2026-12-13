import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../state/settings_controller.dart';
import '../state/theme_controller.dart';
import '../utils/formatters.dart';
import '../widgets/app_action_menu.dart';
import '../widgets/app_icon.dart';
import '../widgets/app_inspector_drawer.dart';
import '../widgets/oc_dropdown.dart';
import '../widgets/timeline_chart.dart';

enum _AppSortColumn { name, cpu, memory, disk, network, gpu, gpuVram, instances }

enum _SortMode { activeMetric, publisher, appType }

class MonitorScreen extends StatefulWidget {
  const MonitorScreen({
    super.key,
    required this.controller,
    this.settingsController,
  });

  final MonitorController controller;
  final SettingsController? settingsController;

  @override
  State<MonitorScreen> createState() => _MonitorScreenState();
}

class _MonitorScreenState extends State<MonitorScreen>
    with WidgetsBindingObserver {
  String _search = '';
  _SortMode _sortMode = _SortMode.activeMetric;
  _AppSortColumn _sortColumn = _AppSortColumn.cpu;
  bool _sortAsc = false;
  SystemSample? _hoveredSample;
  bool _windowHidden = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Not `inactive`: on Windows that only means the window lost focus.
    final hidden = state == AppLifecycleState.hidden ||
        state == AppLifecycleState.paused ||
        state == AppLifecycleState.detached;
    if (hidden != _windowHidden && mounted) {
      setState(() => _windowHidden = hidden);
    }
  }

  String _activeMetricLabel(MonitorTab tab) {
    return switch (tab) {
      MonitorTab.cpu => 'CPU Usage',
      MonitorTab.memory => 'Memory Usage',
      MonitorTab.disk => 'Disk Activity',
      MonitorTab.network => 'Network Activity',
      MonitorTab.gpu => 'GPU Activity',
    };
  }

  _AppSortColumn _columnForTab(MonitorTab tab) {
    return switch (tab) {
      MonitorTab.cpu => _AppSortColumn.cpu,
      MonitorTab.memory => _AppSortColumn.memory,
      MonitorTab.disk => _AppSortColumn.disk,
      MonitorTab.network => _AppSortColumn.network,
      MonitorTab.gpu => _AppSortColumn.gpu,
    };
  }

  void _onMetricTabSelected(MonitorTab tab) {
    widget.controller.setActiveTab(tab);
    setState(() {
      _sortMode = _SortMode.activeMetric;
      _sortColumn = _columnForTab(tab);
      _sortAsc = false;
    });
  }

  void _onSort(_AppSortColumn col) {
    setState(() {
      if (col == _AppSortColumn.name) {
        _sortMode = _SortMode.appType;
      } else {
        _sortMode = _SortMode.activeMetric;
      }
      if (_sortColumn == col) {
        _sortAsc = !_sortAsc;
      } else {
        _sortColumn = col;
        _sortAsc = col == _AppSortColumn.name;
      }
    });
  }

  Future<void> _showPinDialog(BuildContext context) async {
    final labelController = TextEditingController();
    final noteController = TextEditingController();
    final targetTs = _hoveredSample?.tsMs ??
        widget.controller.latestSample?.tsMs ??
        DateTime.now().millisecondsSinceEpoch;

    final confirmed = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Pin Timeline Moment'),
        content: SizedBox(
          width: 360,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                'Timestamp: ${Formatters.dateTimeMs(targetTs, full: true)}',
                style: Theme.of(ctx).textTheme.bodySmall,
              ),
              const SizedBox(height: 12),
              TextField(
                controller: labelController,
                autofocus: true,
                decoration: const InputDecoration(
                  labelText: 'Label',
                  hintText: 'e.g. Build spike or suspicious launch',
                ),
              ),
              const SizedBox(height: 10),
              TextField(
                controller: noteController,
                maxLines: 2,
                decoration: const InputDecoration(
                  labelText: 'Note (optional)',
                ),
              ),
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Save Pin'),
          ),
        ],
      ),
    );

    if (confirmed == true && labelController.text.trim().isNotEmpty) {
      await widget.controller.addPin(
        tsMs: targetTs,
        label: labelController.text.trim(),
        note: noteController.text.trim(),
      );
    }
    labelController.dispose();
    noteController.dispose();
  }

  String _displayDiskLabel(MonitorController ctrl, String id) {
    final alias = widget.settingsController?.deviceAlias('disk:$id');
    if (alias != null && alias.isNotEmpty) return alias;
    return ctrl.diskLabelFor(id);
  }

  String _displayIfLabel(MonitorController ctrl, String id) {
    final alias = widget.settingsController?.deviceAlias('net:$id');
    if (alias != null && alias.isNotEmpty) return alias;
    return ctrl.ifLabelFor(id);
  }

  Future<void> _showRenameDeviceDialog(
    BuildContext context, {
    required String aliasKey,
    required String hardwareLabel,
  }) async {
    final settings = widget.settingsController;
    if (settings == null) return;
    final currentAlias = settings.deviceAlias(aliasKey);

    final result = await showDialog<(String, String?)>(
      context: context,
      builder: (_) => _RenameDeviceDialog(
        hardwareLabel: hardwareLabel,
        initialAlias: currentAlias,
      ),
    );

    if (result == null) return;
    final (action, value) = result;
    bool ok = true;
    if (action == 'save') {
      ok = await settings.setDeviceAlias(aliasKey, value);
    } else if (action == 'reset') {
      ok = await settings.setDeviceAlias(aliasKey, null);
    }
    if (!ok && context.mounted) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            'Failed to save device alias: ${settings.lastSaveError ?? 'write error'}',
          ),
          action: SnackBarAction(
            label: 'Retry',
            onPressed: () {
              settings.setDeviceAlias(
                aliasKey,
                action == 'reset' ? null : value,
              );
            },
          ),
        ),
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final listenable = widget.settingsController != null
        ? Listenable.merge([widget.controller, widget.settingsController!])
        : widget.controller;
    return ListenableBuilder(
      listenable: listenable,
      builder: (context, _) {
        final ctrl = widget.controller;
        final accent = Theme.of(context).colorScheme.primary;
        final chartSamples = ctrl.chartSamples;
        SystemSample? selectedSample;
        if (ctrl.selectedTimestampMs != null && chartSamples.isNotEmpty) {
          var bestDist = 1 << 60;
          for (final s in chartSamples) {
            final d = (s.tsMs - ctrl.selectedTimestampMs!).abs();
            if (d < bestDist) {
              bestDist = d;
              selectedSample = s;
            }
          }
        }
        final hasSelectedDisk = ctrl.perDeviceMetricsEnabled &&
            ctrl.activeTab == MonitorTab.disk &&
            ctrl.selectedDiskId != null;
        final hasSelectedIf = ctrl.perDeviceMetricsEnabled &&
            ctrl.activeTab == MonitorTab.network &&
            ctrl.selectedIfId != null;
        final hasSelectedGpu =
            ctrl.activeTab == MonitorTab.gpu && ctrl.selectedGpuId != null;
        final chartLatest = chartSamples.isNotEmpty
            ? chartSamples.last
            : ((hasSelectedDisk || hasSelectedIf || hasSelectedGpu)
                ? null
                : ctrl.latestSample);
        final latest = _hoveredSample ?? selectedSample ?? chartLatest;
        final sysLatest = _hoveredSample ?? selectedSample ?? ctrl.latestSample;
        final isInspectingPoint =
            _hoveredSample != null || selectedSample != null;
        final activeLiveGpu = ctrl.selectedGpu ??
            (ctrl.liveGpus.isNotEmpty ? ctrl.liveGpus.first : null);
        final gpuSample = hasSelectedGpu ? latest : sysLatest;
        final gpuFallback = isInspectingPoint ? null : activeLiveGpu;
        final gpuUtilPct = isInspectingPoint
            ? (gpuSample?.gpuPct ?? gpuFallback?.utilizationPct)
            : (ctrl.selectedGpu?.utilizationPct ??
                gpuSample?.gpuPct ??
                gpuFallback?.utilizationPct);
        final gpuTempC = gpuSample?.tempGpuC ?? gpuFallback?.tempC;
        final gpuVramUsed =
            gpuSample?.gpuVramUsedBytes ?? gpuFallback?.vramUsedBytes;
        final gpuVramTotal =
            gpuSample?.gpuVramTotalBytes ?? gpuFallback?.vramTotalBytes;

        int? selectedDiskRead;
        int? selectedDiskWrite;
        if (hasSelectedDisk) {
          if (latest != null) {
            selectedDiskRead = latest.diskReadBps;
            selectedDiskWrite = latest.diskWriteBps;
          } else {
            for (final d in ctrl.liveDisks) {
              if (d.diskId == ctrl.selectedDiskId) {
                selectedDiskRead = d.readBps;
                selectedDiskWrite = d.writeBps;
                break;
              }
            }
          }
        }

        int? selectedNetRx;
        int? selectedNetTx;
        if (hasSelectedIf) {
          if (latest != null) {
            selectedNetRx = latest.netRxBps;
            selectedNetTx = latest.netTxBps;
          } else {
            for (final n in ctrl.liveInterfaces) {
              if (n.ifId == ctrl.selectedIfId) {
                selectedNetRx = n.rxBps;
                selectedNetTx = n.txBps;
                break;
              }
            }
          }
        }
        final showDiskBreakdown = ctrl.perDeviceMetricsEnabled &&
            ctrl.activeTab == MonitorTab.disk &&
            ctrl.liveDisks.isNotEmpty;
        final showNetBreakdown = ctrl.perDeviceMetricsEnabled &&
            ctrl.activeTab == MonitorTab.network &&
            ctrl.liveInterfaces.isNotEmpty;
        final showGpuBreakdown =
            ctrl.activeTab == MonitorTab.gpu && ctrl.liveGpus.isNotEmpty;

        final isNarrow = MediaQuery.sizeOf(context).width < 1150;
        final hasDrawer = ctrl.selectedBinaryId != null;

        final mainContent = LayoutBuilder(
          builder: (context, constraints) {
            final isCompactHeight = constraints.maxHeight < 680;
            final useCompactGpuStrip = constraints.maxHeight < 860;
            final outerPad = isCompactHeight ? 12.0 : 20.0;
            final gap = isCompactHeight ? 8.0 : 14.0;
            final chartRatio = showGpuBreakdown
                ? 0.14
                : ((showDiskBreakdown || showNetBreakdown) ? 0.18 : 0.23);
            final chartHeight = isCompactHeight
                ? (constraints.maxHeight * chartRatio).clamp(72.0, 240.0)
                : (showGpuBreakdown
                    ? (constraints.maxHeight - 540.0).clamp(110.0, 220.0)
                    : 240.0);
            return Padding(
              padding: EdgeInsets.all(outerPad),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  RepaintBoundary(
                    child: _MetricSelectorRow(
                      latest: sysLatest,
                      overrideDiskRead:
                          hasSelectedDisk ? selectedDiskRead : null,
                      overrideDiskWrite:
                          hasSelectedDisk ? selectedDiskWrite : null,
                      hasSelectedDisk: hasSelectedDisk,
                      overrideNetRx: hasSelectedIf ? selectedNetRx : null,
                      overrideNetTx: hasSelectedIf ? selectedNetTx : null,
                      hasSelectedIf: hasSelectedIf,
                      gpuUtilPct: gpuUtilPct,
                      gpuTempC: gpuTempC,
                      gpuVramUsedBytes: gpuVramUsed,
                      gpuVramTotalBytes: gpuVramTotal,
                      activeTab: ctrl.activeTab,
                      onSelect: _onMetricTabSelected,
                    ),
                  ),
                  SizedBox(height: gap),
                  Card(
                    child: Padding(
                      padding: isCompactHeight
                          ? const EdgeInsets.fromLTRB(12, 10, 12, 8)
                          : const EdgeInsets.fromLTRB(16, 14, 16, 12),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _TimeControlBar(
                            controller: ctrl,
                            resolveDiskLabel: (id) =>
                                _displayDiskLabel(ctrl, id),
                            resolveIfLabel: (id) => _displayIfLabel(ctrl, id),
                            onRenameSelectedDevice:
                                widget.settingsController == null
                                    ? null
                                    : () {
                                        if (ctrl.activeTab == MonitorTab.disk &&
                                            ctrl.selectedDiskId != null) {
                                          final id = ctrl.selectedDiskId!;
                                          _showRenameDeviceDialog(
                                            context,
                                            aliasKey: 'disk:$id',
                                            hardwareLabel:
                                                ctrl.diskLabelFor(id),
                                          );
                                        } else if (ctrl.activeTab ==
                                                MonitorTab.network &&
                                            ctrl.selectedIfId != null) {
                                          final id = ctrl.selectedIfId!;
                                          _showRenameDeviceDialog(
                                            context,
                                            aliasKey: 'net:$id',
                                            hardwareLabel: ctrl.ifLabelFor(id),
                                          );
                                        }
                                      },
                            onPinPressed: () => _showPinDialog(context),
                          ),
                          const SizedBox(height: 10),
                          TimelineChart(
                            samples: chartSamples,
                            rangeStartMs: ctrl.rangeStartMs,
                            rangeEndMs: ctrl.rangeEndMs,
                            viewStartMs: ctrl.activeViewportMs.$1,
                            viewEndMs: ctrl.activeViewportMs.$2,
                            isLive: ctrl.isLive,
                            liveReferenceTsMs: ctrl.latestSample?.tsMs,
                            selectedTimestampMs: ctrl.selectedTimestampMs,
                            activeTab: ctrl.activeTab,
                            isDeviceFiltered: hasSelectedDisk || hasSelectedIf,
                            etwActive: ctrl.etwActive,
                            hoverWindowSecs: ctrl.momentWindowSecs,
                            pins: ctrl.pins,
                            accentColor: accent,
                            height: chartHeight,
                            refreshMode:
                                widget.settingsController?.chartRefreshMode ??
                                    ChartRefreshMode.balanced,
                            onRangeSelected: ctrl.setCustomZoomWindow,
                            onViewportChanged: ctrl.setViewportWindow,
                            onMomentTapped: ctrl.inspectMoment,
                            loadHoverApps: ctrl.getAppsAtMoment,
                            onSampleHovered: (sample) {
                              if (_hoveredSample?.tsMs != sample?.tsMs) {
                                setState(() => _hoveredSample = sample);
                              }
                            },
                          ),
                          if (ctrl.activeDeviceHistoryError != null) ...[
                            const SizedBox(height: 8),
                            Row(
                              children: [
                                Icon(
                                  Icons.error_outline_rounded,
                                  size: 14,
                                  color: Theme.of(context).colorScheme.error,
                                ),
                                const SizedBox(width: 6),
                                Expanded(
                                  child: Text(
                                    'Failed to load device history: ${ctrl.activeDeviceHistoryError}',
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: Theme.of(context)
                                        .textTheme
                                        .labelSmall
                                        ?.copyWith(
                                          color: Theme.of(context)
                                              .colorScheme
                                              .error,
                                        ),
                                  ),
                                ),
                                TextButton(
                                  onPressed: ctrl.retrySelectedDeviceHistory,
                                  child: const Text('Retry'),
                                ),
                              ],
                            ),
                          ],
                          if (showDiskBreakdown) ...[
                            const SizedBox(height: 10),
                            _PerDeviceBreakdownBar.disks(
                              disks: ctrl.liveDisks,
                              selectedId: ctrl.selectedDiskId,
                              resolveLabel: (id) => _displayDiskLabel(ctrl, id),
                              onSelect: (id) => ctrl.setSelectedDiskId(
                                ctrl.selectedDiskId == id ? null : id,
                              ),
                              onRename: widget.settingsController == null
                                  ? null
                                  : (id) => _showRenameDeviceDialog(
                                        context,
                                        aliasKey: 'disk:$id',
                                        hardwareLabel: ctrl.diskLabelFor(id),
                                      ),
                            ),
                          ] else if (showNetBreakdown) ...[
                            const SizedBox(height: 10),
                            _PerDeviceBreakdownBar.interfaces(
                              interfaces: ctrl.liveInterfaces,
                              selectedId: ctrl.selectedIfId,
                              resolveLabel: (id) => _displayIfLabel(ctrl, id),
                              onSelect: (id) => ctrl.setSelectedIfId(
                                ctrl.selectedIfId == id ? null : id,
                              ),
                              onRename: widget.settingsController == null
                                  ? null
                                  : (id) => _showRenameDeviceDialog(
                                        context,
                                        aliasKey: 'net:$id',
                                        hardwareLabel: ctrl.ifLabelFor(id),
                                      ),
                            ),
                          ] else if (showGpuBreakdown) ...[
                            SizedBox(height: isCompactHeight ? 6 : 10),
                            _GpuSelectorBar(
                              gpus: ctrl.liveGpus,
                              selectedGpuId: ctrl.selectedGpuId,
                              systemGpuPct: sysLatest?.gpuPct,
                              onSelect: ctrl.setSelectedGpuId,
                            ),
                            SizedBox(height: isCompactHeight ? 6 : 8),
                            _GpuTelemetryStrip(
                              gpu: ctrl.selectedGpu ?? ctrl.liveGpus.first,
                              compact: useCompactGpuStrip,
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                  SizedBox(height: gap),
                  Expanded(
                    child: RepaintBoundary(
                      child: Card(
                        child: _windowHidden
                            ? const SizedBox.shrink()
                            : Column(
                                crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          Padding(
                            padding: EdgeInsets.symmetric(
                              horizontal: 16,
                              vertical: isCompactHeight ? 6 : 10,
                            ),
                            child: LayoutBuilder(
                              builder: (context, constraints) {
                                final searchWidth = math.min(
                                  210.0,
                                  math.max(120.0, constraints.maxWidth * 0.28),
                                );
                                return Row(
                                  children: [
                                    Expanded(
                                      child: Text(
                                        ctrl.isLive
                                            ? 'Live Processes (${ctrl.liveProcesses.length})'
                                            : (ctrl.selectedTimestampMs != null
                                                ? 'Apps at ${Formatters.timeMs(ctrl.selectedTimestampMs!)} (${ctrl.historicalApps.length})'
                                                : 'Window App Breakdown (${ctrl.historicalApps.length})'),
                                        maxLines: 1,
                                        overflow: TextOverflow.ellipsis,
                                        style: Theme.of(context)
                                            .textTheme
                                            .titleSmall
                                            ?.copyWith(
                                                fontWeight: FontWeight.w600),
                                      ),
                                    ),
                                    const SizedBox(width: 12),
                                    _SortByDropdown(
                                      sortMode: _sortMode,
                                      activeMetricLabel:
                                          _activeMetricLabel(ctrl.activeTab),
                                      onChanged: (mode) {
                                        setState(() {
                                          _sortMode = mode;
                                          if (mode == _SortMode.appType ||
                                              mode == _SortMode.publisher) {
                                            _sortColumn = _AppSortColumn.name;
                                            _sortAsc = true;
                                          } else {
                                            _sortColumn =
                                                _columnForTab(ctrl.activeTab);
                                            _sortAsc = false;
                                          }
                                        });
                                      },
                                    ),
                                    const SizedBox(width: 10),
                                    SizedBox(
                                      width: searchWidth,
                                      child: TextField(
                                        decoration: const InputDecoration(
                                          hintText: 'Filter apps or paths...',
                                          prefixIcon:
                                              Icon(Icons.search, size: 18),
                                        ),
                                        onChanged: (v) =>
                                            setState(() => _search = v.trim()),
                                      ),
                                    ),
                                  ],
                                );
                              },
                            ),
                          ),
                          const Divider(height: 1),
                          Expanded(
                            child: ctrl.isLive && ctrl.liveProcesses.isNotEmpty
                                ? _LiveProcessTable(
                                    controller: ctrl,
                                    processes: ctrl.liveProcesses,
                                    search: _search,
                                    sortMode: _sortMode,
                                    activeTab: ctrl.activeTab,
                                    sortColumn: _sortColumn,
                                    sortAsc: _sortAsc,
                                    selectedBinaryId: ctrl.selectedBinaryId,
                                    onSort: _onSort,
                                    onSelectBinary: ctrl.selectBinary,
                                  )
                                : _HistoricalAppsTable(
                                    apps: ctrl.historicalApps,
                                    search: _search,
                                    sortMode: _sortMode,
                                    activeTab: ctrl.activeTab,
                                    sortColumn: _sortColumn,
                                    sortAsc: _sortAsc,
                                    selectedBinaryId: ctrl.selectedBinaryId,
                                    momentWindowSecs:
                                        ctrl.selectedTimestampMs != null
                                            ? ctrl.momentWindowSecs
                                            : null,
                                    onSort: _onSort,
                                    onSelectBinary: ctrl.selectBinary,
                                  ),
                          ),
                        ],
                      ),
                    ),
                    ),
                  ),
                ],
              ),
            );
          },
        );

        if (isNarrow) {
          return Stack(
            children: [
              mainContent,
              if (hasDrawer) ...[
                Positioned.fill(
                  child: GestureDetector(
                    onTap: ctrl.clearSelectedBinary,
                    child: Container(
                      color: Colors.black.withValues(alpha: 0.35),
                    ),
                  ),
                ),
                Positioned(
                  top: 0,
                  bottom: 0,
                  right: 0,
                  child: Material(
                    elevation: 16,
                    color: Colors.transparent,
                    child: AppInspectorDrawer(
                      controller: ctrl,
                      detail: ctrl.selectedBinaryDetail,
                      isLoading: ctrl.loadingDetail,
                      onClose: ctrl.clearSelectedBinary,
                    ),
                  ),
                ),
              ],
            ],
          );
        }

        return Row(
          children: [
            Expanded(child: mainContent),
            if (hasDrawer)
              AppInspectorDrawer(
                controller: ctrl,
                detail: ctrl.selectedBinaryDetail,
                isLoading: ctrl.loadingDetail,
                onClose: ctrl.clearSelectedBinary,
              ),
          ],
        );
      },
    );
  }
}

class _MetricSelectorRow extends StatelessWidget {
  const _MetricSelectorRow({
    required this.latest,
    required this.activeTab,
    required this.onSelect,
    this.overrideDiskRead,
    this.overrideDiskWrite,
    this.hasSelectedDisk = false,
    this.overrideNetRx,
    this.overrideNetTx,
    this.hasSelectedIf = false,
    this.gpuUtilPct,
    this.gpuTempC,
    this.gpuVramUsedBytes,
    this.gpuVramTotalBytes,
  });

  final SystemSample? latest;
  final MonitorTab activeTab;
  final ValueChanged<MonitorTab> onSelect;
  final int? overrideDiskRead;
  final int? overrideDiskWrite;
  final bool hasSelectedDisk;
  final int? overrideNetRx;
  final int? overrideNetTx;
  final bool hasSelectedIf;
  final double? gpuUtilPct;
  final double? gpuTempC;
  final int? gpuVramUsedBytes;
  final int? gpuVramTotalBytes;

  String _gpuSubtitle() {
    final parts = <String>[];
    if (gpuTempC != null) {
      parts.add('${gpuTempC!.round()}°C');
    }
    if (gpuVramTotalBytes != null && gpuVramTotalBytes! > 0) {
      parts.add(
        '${Formatters.bytes(gpuVramUsedBytes ?? 0)} / ${Formatters.bytes(gpuVramTotalBytes!)}',
      );
    } else if (gpuVramUsedBytes != null && gpuVramUsedBytes! > 0) {
      parts.add(Formatters.bytes(gpuVramUsedBytes!));
    }
    return parts.isEmpty ? 'GPU utilization' : parts.join(' · ');
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final compact = constraints.maxWidth < 980;
        final cpuCard = _MetricCard(
          tab: MonitorTab.cpu,
          selected: activeTab == MonitorTab.cpu,
          primaryValue: latest != null ? Formatters.pct(latest!.cpuPct) : '—',
          subtitle: '${latest?.processCount ?? 0} procs',
          icon: Icons.memory,
          compact: compact,
          onTap: () => onSelect(MonitorTab.cpu),
        );
        final memCard = _MetricCard(
          tab: MonitorTab.memory,
          selected: activeTab == MonitorTab.memory,
          primaryValue: latest != null ? Formatters.pct(latest!.memPct) : '—',
          subtitle: latest != null
              ? '${Formatters.bytes(latest!.memUsedBytes)} / ${Formatters.bytes(latest!.memTotalBytes)}'
              : '—',
          icon: Icons.sd_storage_outlined,
          compact: compact,
          onTap: () => onSelect(MonitorTab.memory),
        );
        final diskCard = _MetricCard(
          tab: MonitorTab.disk,
          selected: activeTab == MonitorTab.disk,
          primaryValue: hasSelectedDisk
              ? (overrideDiskRead != null && overrideDiskWrite != null
                  ? Formatters.bps(overrideDiskRead! + overrideDiskWrite!)
                  : '—')
              : (latest != null ? Formatters.bps(latest!.totalDiskBps) : '—'),
          subtitle: hasSelectedDisk
              ? (overrideDiskRead != null && overrideDiskWrite != null
                  ? 'R ${Formatters.bps(overrideDiskRead!)} · W ${Formatters.bps(overrideDiskWrite!)}'
                  : 'No device sample')
              : (latest != null
                  ? 'R ${Formatters.bps(latest!.diskReadBps)} · W ${Formatters.bps(latest!.diskWriteBps)}'
                  : '—'),
          icon: Icons.disc_full_outlined,
          compact: compact,
          onTap: () => onSelect(MonitorTab.disk),
        );
        final netCard = _MetricCard(
          tab: MonitorTab.network,
          selected: activeTab == MonitorTab.network,
          primaryValue: hasSelectedIf
              ? (overrideNetRx != null && overrideNetTx != null
                  ? Formatters.bps(overrideNetRx! + overrideNetTx!)
                  : '—')
              : (latest != null ? Formatters.bps(latest!.totalNetBps) : '—'),
          subtitle: hasSelectedIf
              ? (overrideNetRx != null && overrideNetTx != null
                  ? '↓ ${Formatters.bps(overrideNetRx!)} · ↑ ${Formatters.bps(overrideNetTx!)}'
                  : 'No device sample')
              : (latest != null
                  ? '↓ ${Formatters.bps(latest!.netRxBps)} · ↑ ${Formatters.bps(latest!.netTxBps)}'
                  : '—'),
          icon: Icons.wifi_tethering,
          compact: compact,
          onTap: () => onSelect(MonitorTab.network),
        );
        final gpuCard = _MetricCard(
          tab: MonitorTab.gpu,
          selected: activeTab == MonitorTab.gpu,
          primaryValue: gpuUtilPct != null ? Formatters.pct(gpuUtilPct!) : 'N/A',
          subtitle: _gpuSubtitle(),
          icon: Icons.developer_board,
          compact: compact,
          onTap: () => onSelect(MonitorTab.gpu),
        );

        if (compact) {
          return Column(
            children: [
              Row(
                children: [
                  Expanded(child: cpuCard),
                  const SizedBox(width: 10),
                  Expanded(child: memCard),
                  const SizedBox(width: 10),
                  Expanded(child: diskCard),
                ],
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Expanded(child: netCard),
                  const SizedBox(width: 10),
                  Expanded(child: gpuCard),
                ],
              ),
            ],
          );
        }

        return Row(
          children: [
            Expanded(child: cpuCard),
            const SizedBox(width: 10),
            Expanded(child: memCard),
            const SizedBox(width: 10),
            Expanded(child: diskCard),
            const SizedBox(width: 10),
            Expanded(child: netCard),
            const SizedBox(width: 10),
            Expanded(child: gpuCard),
          ],
        );
      },
    );
  }
}

class _MetricCard extends StatelessWidget {
  const _MetricCard({
    required this.tab,
    required this.selected,
    required this.primaryValue,
    required this.subtitle,
    required this.icon,
    required this.onTap,
    this.compact = false,
  });

  final MonitorTab tab;
  final bool selected;
  final String primaryValue;
  final String subtitle;
  final IconData icon;
  final VoidCallback onTap;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = theme.colorScheme.primary;
    return InkWell(
      borderRadius: BorderRadius.circular(12),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 160),
        padding: EdgeInsets.symmetric(
          horizontal: compact ? 10 : 14,
          vertical: compact ? 7 : 12,
        ),
        decoration: BoxDecoration(
          color: selected
              ? Formatters.withOpacityCompat(accent, 0.11)
              : theme.cardTheme.color,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: selected
                ? accent
                : (theme.dividerTheme.color ?? Colors.grey.shade800),
            width: selected ? 1.5 : 1,
          ),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(
                  icon,
                  size: 16,
                  color:
                      selected ? accent : theme.colorScheme.onSurfaceVariant,
                ),
                const SizedBox(width: 6),
                Flexible(
                  child: Text(
                    tab.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.labelMedium?.copyWith(
                      color: selected
                          ? accent
                          : theme.colorScheme.onSurfaceVariant,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
            SizedBox(height: compact ? 2 : 6),
            Text(
              primaryValue,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: (compact
                      ? theme.textTheme.titleMedium
                      : theme.textTheme.titleLarge)
                  ?.copyWith(fontWeight: FontWeight.w700),
            ),
            const SizedBox(height: 2),
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelSmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TimeControlBar extends StatelessWidget {
  const _TimeControlBar({
    required this.controller,
    required this.resolveDiskLabel,
    required this.resolveIfLabel,
    this.onRenameSelectedDevice,
    required this.onPinPressed,
  });

  final MonitorController controller;
  final String Function(String id) resolveDiskLabel;
  final String Function(String id) resolveIfLabel;
  final VoidCallback? onRenameSelectedDevice;
  final VoidCallback onPinPressed;

  List<OcMenuItem<String?>> _buildDiskMenuItems() {
    final liveById = {for (final d in controller.liveDisks) d.diskId: d};
    final standalone = <String>[];
    final raidGroups = <String, List<String>>{};

    for (final id in controller.knownDiskIds) {
      final group = liveById[id]?.raidGroup;
      if (group == null) {
        standalone.add(id);
      } else {
        raidGroups.putIfAbsent(group, () => []).add(id);
      }
    }

    final items = <OcMenuItem<String?>>[
      OcMenuItem<String?>(
        value: null,
        label: 'All Disks',
        selected: controller.selectedDiskId == null,
      ),
      for (final id in standalone)
        OcMenuItem<String?>(
          value: id,
          label: resolveDiskLabel(id),
          selected: controller.selectedDiskId == id,
        ),
    ];

    var firstGroup = true;
    for (final entry in raidGroups.entries) {
      final members = List<String>.from(entry.value)
        ..sort((a, b) {
          final av = liveById[a]?.isRaidVirtual ?? false;
          final bv = liveById[b]?.isRaidVirtual ?? false;
          if (av == bv) return 0;
          return av ? -1 : 1;
        });
      for (var i = 0; i < members.length; i++) {
        final id = members[i];
        final isVirtual = liveById[id]?.isRaidVirtual ?? false;
        items.add(
          OcMenuItem<String?>(
            value: id,
            label: resolveDiskLabel(id),
            icon: isVirtual ? Icons.layers_outlined : Icons.disc_full_outlined,
            dividerBefore: i == 0 && (firstGroup || standalone.isNotEmpty),
            selected: controller.selectedDiskId == id,
          ),
        );
      }
      firstGroup = false;
    }

    return items;
  }

  List<OcMenuItem<String?>> _buildNetMenuItems() {
    final liveById = {for (final n in controller.liveInterfaces) n.ifId: n};
    final visibleSet = controller.knownIfIds.toSet();
    final childrenByParent = <String, List<String>>{};
    final roots = <String>[];

    for (final id in controller.knownIfIds) {
      final parent = liveById[id]?.parentIfId;
      if (parent != null && visibleSet.contains(parent)) {
        childrenByParent.putIfAbsent(parent, () => []).add(id);
      } else {
        roots.add(id);
      }
    }

    IconData iconFor(String id) {
      final kind = liveById[id]?.ifKind;
      if (kind == 'filter') return Icons.filter_alt_outlined;
      if (kind == 'virtual') return Icons.hub_outlined;
      final lower = id.toLowerCase();
      if (lower.contains('wi-fi') || lower.contains('wifi')) {
        return Icons.wifi;
      }
      return Icons.settings_ethernet;
    }

    final items = <OcMenuItem<String?>>[
      OcMenuItem<String?>(
        value: null,
        label: 'All Interfaces',
        selected: controller.selectedIfId == null,
      ),
    ];

    for (var rIdx = 0; rIdx < roots.length; rIdx++) {
      final rootId = roots[rIdx];
      final children = childrenByParent[rootId] ?? const [];
      items.add(
        OcMenuItem<String?>(
          value: rootId,
          label: resolveIfLabel(rootId),
          icon: iconFor(rootId),
          dividerBefore: rIdx > 0 && children.isNotEmpty,
          selected: controller.selectedIfId == rootId,
        ),
      );
      for (final childId in children) {
        items.add(
          OcMenuItem<String?>(
            value: childId,
            label: resolveIfLabel(childId),
            icon: iconFor(childId),
            selected: controller.selectedIfId == childId,
          ),
        );
      }
    }

    return items;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final showRename = onRenameSelectedDevice != null &&
        controller.perDeviceMetricsEnabled &&
        ((controller.activeTab == MonitorTab.disk &&
                controller.selectedDiskId != null) ||
            (controller.activeTab == MonitorTab.network &&
                controller.selectedIfId != null));
    return Row(
      children: [
        OcDropdown<TimeRangePreset>(
          icon: Icons.schedule_rounded,
          label: controller.timeRange.longLabel,
          tooltip: 'Timeline range',
          minMenuWidth: 165,
          items: [
            for (final p in TimeRangePreset.values)
              OcMenuItem<TimeRangePreset>(
                value: p,
                label: p.longLabel,
                selected: p == controller.timeRange,
              ),
          ],
          onSelected: controller.setTimeRange,
        ),
        if (controller.perDeviceMetricsEnabled &&
            controller.activeTab == MonitorTab.disk) ...[
          const SizedBox(width: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 230),
            child: OcDropdown<String?>(
              icon: Icons.disc_full_outlined,
              label: controller.selectedDiskId == null
                  ? 'All Disks'
                  : resolveDiskLabel(controller.selectedDiskId!),
              tooltip: 'Filter by disk',
              minMenuWidth: 220,
              items: _buildDiskMenuItems(),
              onSelected: controller.setSelectedDiskId,
            ),
          ),
        ] else if (controller.perDeviceMetricsEnabled &&
            controller.activeTab == MonitorTab.network) ...[
          const SizedBox(width: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 230),
            child: OcDropdown<String?>(
              icon: Icons.wifi_tethering,
              label: controller.selectedIfId == null
                  ? 'All Interfaces'
                  : resolveIfLabel(controller.selectedIfId!),
              tooltip: 'Filter by network interface',
              minMenuWidth: 220,
              items: _buildNetMenuItems(),
              onSelected: controller.setSelectedIfId,
            ),
          ),
        ] else if (controller.activeTab == MonitorTab.gpu &&
            controller.knownGpuIds.isNotEmpty) ...[
          const SizedBox(width: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 230),
            child: OcDropdown<String?>(
              icon: Icons.developer_board,
              label: controller.selectedGpuId == null
                  ? 'All GPUs'
                  : controller.gpuLabelFor(controller.selectedGpuId!),
              tooltip: 'Filter by GPU',
              minMenuWidth: 220,
              items: [
                OcMenuItem<String?>(
                  value: null,
                  label: 'All GPUs',
                  selected: controller.selectedGpuId == null,
                ),
                for (final id in controller.knownGpuIds)
                  OcMenuItem<String?>(
                    value: id,
                    label: controller.gpuLabelFor(id),
                    icon: Icons.developer_board,
                    selected: controller.selectedGpuId == id,
                  ),
              ],
              onSelected: controller.setSelectedGpuId,
            ),
          ),
        ],
        if (showRename) ...[
          const SizedBox(width: 4),
          IconButton(
            onPressed: onRenameSelectedDevice,
            tooltip: 'Rename selected device',
            icon: const Icon(Icons.edit_outlined, size: 16),
            visualDensity: VisualDensity.compact,
            padding: const EdgeInsets.all(6),
            constraints: const BoxConstraints(minWidth: 28, minHeight: 28),
          ),
        ],
        const SizedBox(width: 8),
        if (controller.loadingHistory)
          const SizedBox(
            width: 14,
            height: 14,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
        const Spacer(),
        if (!controller.isLive) ...[
          FilledButton.tonalIcon(
            onPressed: controller.returnToLive,
            icon: const Icon(Icons.play_arrow_rounded, size: 18),
            label: const Text('Return to Live'),
            style: FilledButton.styleFrom(
              visualDensity: VisualDensity.compact,
            ),
          ),
          const SizedBox(width: 8),
        ],
        OutlinedButton.icon(
          onPressed: onPinPressed,
          icon: const Icon(Icons.push_pin_outlined, size: 16),
          label: const Text('Pin Moment'),
          style: OutlinedButton.styleFrom(
            visualDensity: VisualDensity.compact,
          ),
        ),
        const SizedBox(width: 8),
        Flexible(
          child: Text(
            'Click, scrub, or drag chart',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.labelSmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ),
      ],
    );
  }
}

class _DevicePillData {
  const _DevicePillData({
    required this.id,
    required this.label,
    required this.tooltipBase,
    required this.rateText,
    required this.totalBps,
    required this.icon,
    this.groupKey,
    this.isGroupPrimary = false,
    this.badgeText,
  });

  final String id;
  final String label;
  final String tooltipBase;
  final String rateText;
  final int totalBps;
  final IconData icon;
  final String? groupKey;
  final bool isGroupPrimary;
  final String? badgeText;
}

class _PerDeviceBreakdownBar extends StatelessWidget {
  const _PerDeviceBreakdownBar._({
    required this.items,
    required this.selectedId,
    required this.onSelect,
    this.onRename,
  });

  factory _PerDeviceBreakdownBar.disks({
    required List<DiskSample> disks,
    required String? selectedId,
    required String Function(String id) resolveLabel,
    required ValueChanged<String> onSelect,
    ValueChanged<String>? onRename,
  }) {
    return _PerDeviceBreakdownBar._(
      items: [
        for (final d in disks)
          () {
            final hw = d.label.isNotEmpty ? d.label : d.diskId;
            final tooltipBase = d.isRaidVirtual
                ? '$hw — Combined array throughput'
                : (d.raidGroup != null
                    ? '$hw\nMember of ${d.raidGroup}'
                    : hw);
            return _DevicePillData(
              id: d.diskId,
              label: resolveLabel(d.diskId),
              tooltipBase: tooltipBase,
              rateText:
                  'R ${Formatters.bps(d.readBps)} · W ${Formatters.bps(d.writeBps)}',
              totalBps: d.totalBps,
              icon: d.isRaidVirtual
                  ? Icons.layers_outlined
                  : Icons.disc_full_outlined,
              groupKey: d.raidGroup,
              isGroupPrimary: d.isRaidVirtual,
              badgeText: d.raidGroup != null ? 'RAID' : null,
            );
          }(),
      ],
      selectedId: selectedId,
      onSelect: onSelect,
      onRename: onRename,
    );
  }

  factory _PerDeviceBreakdownBar.interfaces({
    required List<NetIfSample> interfaces,
    required String? selectedId,
    required String Function(String id) resolveLabel,
    required ValueChanged<String> onSelect,
    ValueChanged<String>? onRename,
  }) {
    final visibleIds = {for (final n in interfaces) n.ifId};
    final parentsWithChildren = <String>{
      for (final n in interfaces)
        if (n.parentIfId != null && visibleIds.contains(n.parentIfId))
          n.parentIfId!,
    };

    return _PerDeviceBreakdownBar._(
      items: [
        for (final n in interfaces)
          () {
            final hw = n.label.isNotEmpty ? n.label : n.ifId;
            final desc = n.description;
            final hasParent =
                n.parentIfId != null && visibleIds.contains(n.parentIfId);
            final isParentGroup = parentsWithChildren.contains(n.ifId);
            final groupKey =
                isParentGroup ? n.ifId : (hasParent ? n.parentIfId : null);

            final kind = n.ifKind;
            final IconData icon;
            if (kind == 'filter') {
              icon = Icons.filter_alt_outlined;
            } else if (kind == 'virtual') {
              icon = Icons.hub_outlined;
            } else if (n.ifId.toLowerCase().contains('wi-fi') ||
                n.ifId.toLowerCase().contains('wifi')) {
              icon = Icons.wifi;
            } else {
              icon = Icons.settings_ethernet;
            }

            final String? badge = kind == 'filter'
                ? 'FILTER'
                : (kind == 'virtual' ? 'VIRT' : null);

            final titleWithDesc =
                (desc != null && desc.isNotEmpty && desc != hw)
                    ? '$hw — $desc'
                    : hw;
            final tooltipBase = hasParent
                ? '$titleWithDesc\nVia ${n.parentIfId}'
                : titleWithDesc;

            return _DevicePillData(
              id: n.ifId,
              label: resolveLabel(n.ifId),
              tooltipBase: tooltipBase,
              rateText:
                  '↓ ${Formatters.bps(n.rxBps)} · ↑ ${Formatters.bps(n.txBps)}',
              totalBps: n.totalBps,
              icon: icon,
              groupKey: groupKey,
              isGroupPrimary: isParentGroup,
              badgeText: badge,
            );
          }(),
      ],
      selectedId: selectedId,
      onSelect: onSelect,
      onRename: onRename,
    );
  }

  final List<_DevicePillData> items;
  final String? selectedId;
  final ValueChanged<String> onSelect;
  final ValueChanged<String>? onRename;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final ocColors = theme.extension<OpenControlColors>();
    final accent = ocColors?.chartAccent ?? theme.colorScheme.primary;
    final borderBase =
        theme.dividerTheme.color ?? theme.colorScheme.outlineVariant;
    final trackColor = theme.colorScheme.onSurface.withValues(alpha: 0.10);
    final maxBps = items.fold<int>(
      0,
      (prev, item) => math.max(prev, item.totalBps),
    );

    final standalone = <_DevicePillData>[];
    final groups = <String, List<_DevicePillData>>{};
    for (final item in items) {
      if (item.groupKey == null) {
        standalone.add(item);
      } else {
        groups.putIfAbsent(item.groupKey!, () => []).add(item);
      }
    }

    Widget pillFor(_DevicePillData item, {bool showBadge = true}) => _buildPill(
          context: context,
          theme: theme,
          accent: accent,
          borderBase: borderBase,
          trackColor: trackColor,
          item: item,
          selected: item.id == selectedId,
          showBadge: showBadge,
          fraction:
              maxBps > 0 ? (item.totalBps / maxBps).clamp(0.0, 1.0) : 0.0,
        );

    final children = <Widget>[];
    for (final item in standalone) {
      if (children.isNotEmpty) children.add(const SizedBox(width: 8));
      children.add(pillFor(item));
    }

    for (final entry in groups.entries) {
      if (children.isNotEmpty) children.add(const SizedBox(width: 10));
      final primaries = entry.value.where((e) => e.isGroupPrimary).toList();
      final members = entry.value.where((e) => !e.isGroupPrimary).toList();
      final groupWidgets = <Widget>[];

      for (final p in primaries) {
        if (groupWidgets.isNotEmpty) groupWidgets.add(const SizedBox(width: 6));
        groupWidgets.add(pillFor(p, showBadge: true));
      }
      if (primaries.isNotEmpty && members.isNotEmpty) {
        groupWidgets.add(
          Container(
            width: 1,
            height: 36,
            margin: const EdgeInsets.symmetric(horizontal: 6),
            color: accent.withValues(alpha: 0.24),
          ),
        );
      }
      for (var i = 0; i < members.length; i++) {
        if (i > 0) groupWidgets.add(const SizedBox(width: 6));
        // For RAID groups, member disks omit the redundant RAID badge; for
        // network groups, virtual/filter children keep their VIRT/FILTER badge.
        final showMemberBadge = members[i].badgeText != 'RAID';
        groupWidgets.add(pillFor(members[i], showBadge: showMemberBadge));
      }

      children.add(
        Container(
          padding: const EdgeInsets.all(5),
          decoration: BoxDecoration(
            color: accent.withValues(alpha: 0.05),
            borderRadius: BorderRadius.circular(11),
            border: Border.all(
              color: accent.withValues(alpha: 0.28),
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: groupWidgets,
          ),
        ),
      );
    }

    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(children: children),
    );
  }

  Widget _buildPill({
    required BuildContext context,
    required ThemeData theme,
    required Color accent,
    required Color borderBase,
    required Color trackColor,
    required _DevicePillData item,
    required bool selected,
    required double fraction,
    bool showBadge = true,
  }) {
    final tooltipMsg = onRename != null
        ? '${item.tooltipBase}\nRight-click to rename'
        : item.tooltipBase;
    return Tooltip(
      message: tooltipMsg,
      child: InkWell(
        borderRadius: BorderRadius.circular(9),
        onTap: () => onSelect(item.id),
        onSecondaryTap: onRename != null ? () => onRename!(item.id) : null,
        child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        constraints: const BoxConstraints(minWidth: 152, maxWidth: 224),
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
        decoration: BoxDecoration(
          color: selected
              ? accent.withValues(alpha: 0.12)
              : theme.scaffoldBackgroundColor.withValues(alpha: 0.55),
          borderRadius: BorderRadius.circular(9),
          border: Border.all(
            color: selected ? accent : borderBase,
            width: selected ? 1.4 : 1,
          ),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  item.icon,
                  size: 13,
                  color:
                      selected ? accent : theme.colorScheme.onSurfaceVariant,
                ),
                const SizedBox(width: 5),
                Flexible(
                  child: Text(
                    item.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.labelSmall?.copyWith(
                      fontWeight: FontWeight.w600,
                      color: selected
                          ? accent
                          : theme.colorScheme.onSurface,
                    ),
                  ),
                ),
                if (showBadge && item.badgeText != null) ...[
                  const SizedBox(width: 5),
                  Container(
                    padding:
                        const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                    decoration: BoxDecoration(
                      color: accent.withValues(alpha: 0.16),
                      borderRadius: BorderRadius.circular(4),
                    ),
                    child: Text(
                      item.badgeText!,
                      style: TextStyle(
                        fontSize: 9,
                        fontWeight: FontWeight.w700,
                        color: accent,
                      ),
                    ),
                  ),
                ],
              ],
            ),
            const SizedBox(height: 3),
            Text(
              item.rateText,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelSmall?.copyWith(
                fontSize: 10.5,
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 5),
            ClipRRect(
              borderRadius: BorderRadius.circular(2),
              child: Container(
                height: 3,
                width: double.infinity,
                color: trackColor,
                alignment: Alignment.centerLeft,
                child: FractionallySizedBox(
                  widthFactor: fraction,
                  child: Container(
                    height: 3,
                    color: selected
                        ? accent
                        : accent.withValues(alpha: 0.65),
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    ),
    );
  }
}

class _GpuSelectorBar extends StatelessWidget {
  const _GpuSelectorBar({
    required this.gpus,
    required this.selectedGpuId,
    required this.onSelect,
    this.systemGpuPct,
  });

  final List<GpuDeviceSample> gpus;
  final String? selectedGpuId;
  final ValueChanged<String?> onSelect;
  final double? systemGpuPct;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final ocColors = theme.extension<OpenControlColors>();
    final accent = ocColors?.chartAccent ?? theme.colorScheme.primary;
    final borderBase =
        theme.dividerTheme.color ?? theme.colorScheme.outlineVariant;
    final trackColor = theme.colorScheme.onSurface.withValues(alpha: 0.10);

    var totalVramUsed = 0;
    var totalVramCap = 0;
    var maxUtil = 0.0;
    for (final g in gpus) {
      totalVramUsed += g.vramUsedBytes;
      totalVramCap += g.vramTotalBytes;
      if (g.utilizationPct > maxUtil) maxUtil = g.utilizationPct;
    }
    final allUtil = systemGpuPct ?? maxUtil;
    final allSubParts = <String>[
      Formatters.pct(allUtil),
      if (totalVramCap > 0)
        '${Formatters.bytes(totalVramUsed)} / ${Formatters.bytes(totalVramCap)}'
      else if (totalVramUsed > 0)
        Formatters.bytes(totalVramUsed),
    ];

    Widget buildGpuPill({
      required String title,
      required String subtitle,
      required String tooltip,
      required bool selected,
      required double fraction,
      required VoidCallback onTap,
      String? badge,
    }) {
      return Tooltip(
        message: tooltip,
        child: InkWell(
          borderRadius: BorderRadius.circular(9),
          onTap: onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 140),
            constraints: const BoxConstraints(minWidth: 158, maxWidth: 248),
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 7),
            decoration: BoxDecoration(
              color: selected
                  ? accent.withValues(alpha: 0.12)
                  : theme.scaffoldBackgroundColor.withValues(alpha: 0.55),
              borderRadius: BorderRadius.circular(9),
              border: Border.all(
                color: selected ? accent : borderBase,
                width: selected ? 1.4 : 1,
              ),
            ),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      Icons.developer_board,
                      size: 13,
                      color: selected
                          ? accent
                          : theme.colorScheme.onSurfaceVariant,
                    ),
                    const SizedBox(width: 5),
                    Flexible(
                      child: Text(
                        title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.labelSmall?.copyWith(
                          fontWeight: FontWeight.w600,
                          color: selected
                              ? accent
                              : theme.colorScheme.onSurface,
                        ),
                      ),
                    ),
                    if (badge != null && badge.isNotEmpty) ...[
                      const SizedBox(width: 5),
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 5,
                          vertical: 1,
                        ),
                        decoration: BoxDecoration(
                          color: accent.withValues(alpha: 0.16),
                          borderRadius: BorderRadius.circular(4),
                        ),
                        child: Text(
                          badge,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 9,
                            fontWeight: FontWeight.w700,
                            color: accent,
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 3),
                Text(
                  subtitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.labelSmall?.copyWith(
                    fontSize: 10.5,
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 5),
                ClipRRect(
                  borderRadius: BorderRadius.circular(2),
                  child: Container(
                    height: 3,
                    width: double.infinity,
                    color: trackColor,
                    alignment: Alignment.centerLeft,
                    child: FractionallySizedBox(
                      widthFactor: fraction.clamp(0.0, 1.0),
                      child: Container(
                        height: 3,
                        color:
                            selected ? accent : accent.withValues(alpha: 0.65),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    }

    return SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(
        children: [
          buildGpuPill(
            title: 'All GPUs',
            badge: gpus.length > 1 ? '${gpus.length}' : null,
            subtitle: allSubParts.join(' · '),
            tooltip: 'Combined view across ${gpus.length} GPU(s)',
            selected: selectedGpuId == null,
            fraction: allUtil / 100.0,
            onTap: () => onSelect(null),
          ),
          for (final g in gpus) ...[
            const SizedBox(width: 8),
            () {
              final title = g.name.isNotEmpty ? g.name : g.gpuId;
              final parts = <String>[
                Formatters.pct(g.utilizationPct),
                if (g.tempC != null) '${g.tempC!.round()}°C',
                if (g.vramTotalBytes > 0)
                  '${Formatters.bytes(g.vramUsedBytes)} / ${Formatters.bytes(g.vramTotalBytes)}'
                else if (g.vramUsedBytes > 0)
                  Formatters.bytes(g.vramUsedBytes),
              ];
              final tooltipLines = <String>[
                if (g.vendor.isNotEmpty) '$title (${g.vendor})' else title,
                'Utilization: ${Formatters.pct(g.utilizationPct)}',
                if (g.tempC != null) 'Temp: ${g.tempC!.round()}°C',
                if (g.vramTotalBytes > 0)
                  'VRAM: ${Formatters.bytes(g.vramUsedBytes)} / ${Formatters.bytes(g.vramTotalBytes)}',
              ];
              return buildGpuPill(
                title: title,
                badge: g.vendor.isNotEmpty ? g.vendor.toUpperCase() : null,
                subtitle: parts.join(' · '),
                tooltip: tooltipLines.join('\n'),
                selected: selectedGpuId == g.gpuId,
                fraction: g.utilizationPct / 100.0,
                onTap: () => onSelect(selectedGpuId == g.gpuId ? null : g.gpuId),
              );
            }(),
          ],
        ],
      ),
    );
  }
}

class _GpuTelemetryStrip extends StatelessWidget {
  const _GpuTelemetryStrip({required this.gpu, this.compact = false});

  final GpuDeviceSample gpu;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final ocColors = theme.extension<OpenControlColors>();
    final accent = ocColors?.chartAccent ?? theme.colorScheme.primary;
    final midHeat = ocColors?.chartMidHeat ?? const Color(0xFFF59E0B);
    final peakHeat = ocColors?.chartPeakHeat ?? theme.colorScheme.error;
    final borderBase =
        theme.dividerTheme.color ?? theme.colorScheme.outlineVariant;
    final trackColor = theme.colorScheme.onSurface.withValues(alpha: 0.10);

    final engines = <(String, double)>[
      if (gpu.engine3dPct != null) ('3D', gpu.engine3dPct!),
      if (gpu.engineVideoDecodePct != null)
        ('Vid Dec', gpu.engineVideoDecodePct!),
      if (gpu.engineVideoEncodePct != null)
        ('Vid Enc', gpu.engineVideoEncodePct!),
      if (gpu.engineCopyPct != null) ('Copy', gpu.engineCopyPct!),
      if (gpu.engineComputePct != null) ('Compute', gpu.engineComputePct!),
    ];

    final maxTemp = math.max(gpu.tempC ?? 0.0, gpu.tempHotspotC ?? 0.0);
    final isHot = maxTemp >= 80.0;
    final isWarm = !isHot && maxTemp >= 70.0;
    final tempColor = isHot
        ? peakHeat
        : (isWarm ? midHeat : theme.colorScheme.onSurface);

    final vramFrac = gpu.vramTotalBytes > 0
        ? (gpu.vramUsedBytes / gpu.vramTotalBytes).clamp(0.0, 1.0)
        : 0.0;
    final vramBarColor =
        vramFrac >= 0.9 ? peakHeat : (vramFrac >= 0.75 ? midHeat : accent);

    final clockParts = <String>[
      if (gpu.clockCoreMhz != null) 'Core ${gpu.clockCoreMhz} MHz',
      if (gpu.clockMemMhz != null) 'Mem ${gpu.clockMemMhz} MHz',
    ];
    final fanParts = <String>[
      if (gpu.fanSpeedPct != null)
        Formatters.pct(gpu.fanSpeedPct!, decimals: 0),
      if (gpu.fanRpm != null) '${gpu.fanRpm} RPM',
    ];

    Widget statBlock({
      required IconData icon,
      required String label,
      required String value,
      Color? tint,
      bool highlightBg = false,
      Widget? extra,
    }) {
      final fg = tint ?? theme.colorScheme.onSurface;
      return Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        decoration: highlightBg
            ? BoxDecoration(
                color: fg.withValues(alpha: 0.12),
                borderRadius: BorderRadius.circular(6),
                border: Border.all(color: fg.withValues(alpha: 0.35)),
              )
            : null,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 13,
              color: tint ?? theme.colorScheme.onSurfaceVariant,
            ),
            const SizedBox(width: 5),
            Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Text(
                      '$label ',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelSmall?.copyWith(
                        fontSize: 10.5,
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                    Text(
                      value,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelSmall?.copyWith(
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                        color: fg,
                      ),
                    ),
                  ],
                ),
                if (extra != null) ...[
                  const SizedBox(height: 3),
                  extra,
                ],
              ],
            ),
          ],
        ),
      );
    }

    final stripChildren = <Widget>[
          if (gpu.vramTotalBytes > 0 ||
              gpu.vramUsedBytes > 0 ||
              gpu.sharedMemTotalBytes > 0 ||
              gpu.sharedMemUsedBytes > 0)
            statBlock(
              icon: Icons.memory_outlined,
              label: 'VRAM',
              value: gpu.vramTotalBytes > 0
                  ? '${Formatters.bytes(gpu.vramUsedBytes)} / ${Formatters.bytes(gpu.vramTotalBytes)}'
                  : Formatters.bytes(gpu.vramUsedBytes),
              extra: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (gpu.vramTotalBytes > 0)
                    ClipRRect(
                      borderRadius: BorderRadius.circular(2),
                      child: Container(
                        width: 112,
                        height: 3.5,
                        color: trackColor,
                        alignment: Alignment.centerLeft,
                        child: FractionallySizedBox(
                          widthFactor: vramFrac,
                          child: Container(height: 3.5, color: vramBarColor),
                        ),
                      ),
                    ),
                  if (gpu.sharedMemTotalBytes > 0 ||
                      gpu.sharedMemUsedBytes > 0) ...[
                    const SizedBox(height: 2),
                    Text(
                      gpu.sharedMemTotalBytes > 0
                          ? 'Shared ${Formatters.bytes(gpu.sharedMemUsedBytes)} / ${Formatters.bytes(gpu.sharedMemTotalBytes)}'
                          : 'Shared ${Formatters.bytes(gpu.sharedMemUsedBytes)}',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelSmall?.copyWith(
                        fontSize: 9.5,
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ],
              ),
            ),
          if (gpu.tempC != null || gpu.tempHotspotC != null)
            statBlock(
              icon: Icons.thermostat_outlined,
              label: 'Temp',
              value: [
                if (gpu.tempC != null) '${gpu.tempC!.round()}°C',
                if (gpu.tempHotspotC != null)
                  'Hotspot ${gpu.tempHotspotC!.round()}°C',
              ].join(' · '),
              tint: isHot || isWarm ? tempColor : null,
              highlightBg: isHot,
            ),
          if (gpu.powerW != null)
            statBlock(
              icon: Icons.bolt_outlined,
              label: 'Power',
              value: (gpu.powerLimitW != null && gpu.powerLimitW! > 0)
                  ? '${gpu.powerW!.toStringAsFixed(0)} W / ${gpu.powerLimitW!.toStringAsFixed(0)} W'
                  : '${gpu.powerW!.toStringAsFixed(0)} W',
            ),
          if (clockParts.isNotEmpty)
            statBlock(
              icon: Icons.speed_outlined,
              label: 'Clocks',
              value: clockParts.join(' · '),
            ),
          if (fanParts.isNotEmpty)
            statBlock(
              icon: Icons.air_outlined,
              label: 'Fan',
              value: fanParts.join(' · '),
            ),
          for (final (engLabel, engVal) in engines)
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
              decoration: BoxDecoration(
                color: engVal > 1.0
                    ? accent.withValues(alpha: 0.11)
                    : theme.colorScheme.onSurface.withValues(alpha: 0.05),
                borderRadius: BorderRadius.circular(6),
                border: Border.all(
                  color: engVal > 1.0
                      ? accent.withValues(alpha: 0.35)
                      : borderBase,
                ),
              ),
              child: Text(
                '$engLabel ${Formatters.pct(engVal, decimals: 0)}',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.labelSmall?.copyWith(
                  fontSize: 10.5,
                  fontWeight: FontWeight.w600,
                  color: engVal > 1.0
                      ? accent
                      : theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
        ];

    return Container(
      padding: EdgeInsets.symmetric(
        horizontal: 10,
        vertical: compact ? 5 : 7,
      ),
      decoration: BoxDecoration(
        color: theme.scaffoldBackgroundColor.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(9),
        border: Border.all(color: borderBase),
      ),
      child: compact
          ? SingleChildScrollView(
              scrollDirection: Axis.horizontal,
              child: Row(
                children: [
                  for (var i = 0; i < stripChildren.length; i++) ...[
                    if (i > 0) const SizedBox(width: 8),
                    stripChildren[i],
                  ],
                ],
              ),
            )
          : Wrap(
              spacing: 8,
              runSpacing: 6,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: stripChildren,
            ),
    );
  }
}

class _ProcessGroup {
  _ProcessGroup({
    required this.key,
    required this.binaryId,
    required this.label,
    required this.name,
    required this.path,
    required this.sigPending,
    required this.isSigned,
    required this.signerCn,
    required this.isApp,
    required this.cpuPct,
    required this.memBytes,
    required this.totalDiskBps,
    required this.totalNetBps,
    required this.gpuPct,
    required this.gpuVramBytes,
    required this.instances,
  });

  final String key;
  final int binaryId;
  final String label;
  final String name;
  final String path;
  bool sigPending;
  bool isSigned;
  String? signerCn;
  bool isApp;
  double cpuPct;
  int memBytes;
  int totalDiskBps;
  int totalNetBps;
  double? gpuPct;
  int? gpuVramBytes;
  final List<RunningProcess> instances;

  int get count => instances.length;
}

enum _LiveRowKind { header, section, group, child }

class _LiveRow {
  const _LiveRow.header()
      : kind = _LiveRowKind.header,
        sectionTitle = null,
        sectionCount = 0,
        group = null,
        child = null;

  const _LiveRow.section(this.sectionTitle, this.sectionCount)
      : kind = _LiveRowKind.section,
        group = null,
        child = null;

  const _LiveRow.group(this.group)
      : kind = _LiveRowKind.group,
        sectionTitle = null,
        sectionCount = 0,
        child = null;

  const _LiveRow.child(this.group, this.child)
      : kind = _LiveRowKind.child,
        sectionTitle = null,
        sectionCount = 0;

  final _LiveRowKind kind;
  final String? sectionTitle;
  final int sectionCount;
  final _ProcessGroup? group;
  final RunningProcess? child;
}

class _LiveProcessTable extends StatefulWidget {
  const _LiveProcessTable({
    required this.controller,
    required this.processes,
    required this.search,
    required this.sortMode,
    required this.activeTab,
    required this.sortColumn,
    required this.sortAsc,
    required this.selectedBinaryId,
    required this.onSort,
    required this.onSelectBinary,
  });

  final MonitorController controller;
  final List<RunningProcess> processes;
  final String search;
  final _SortMode sortMode;
  final MonitorTab activeTab;
  final _AppSortColumn sortColumn;
  final bool sortAsc;
  final int? selectedBinaryId;
  final ValueChanged<_AppSortColumn> onSort;
  final ValueChanged<int> onSelectBinary;

  @override
  State<_LiveProcessTable> createState() => _LiveProcessTableState();
}

class _LiveProcessTableState extends State<_LiveProcessTable> {
  final Set<String> _expandedKeys = <String>{};
  bool _isHovering = false;
  List<String> _frozenOrderKeys = const [];

  @override
  void didUpdateWidget(covariant _LiveProcessTable oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.sortMode != widget.sortMode ||
        oldWidget.activeTab != widget.activeTab ||
        oldWidget.sortColumn != widget.sortColumn ||
        oldWidget.sortAsc != widget.sortAsc ||
        oldWidget.search != widget.search) {
      _frozenOrderKeys = const [];
    }
  }

  List<_ProcessGroup> _buildGroups() {
    final map = <String, _ProcessGroup>{};
    for (final p in widget.processes) {
      final key = p.binaryId > 0
          ? 'bin:${p.binaryId}'
          : 'name:${p.name.toLowerCase()}';
      final existing = map[key];
      if (existing == null) {
        final rawDesc = p.displayName?.trim();
        final fallbackName = p.name.toLowerCase().endsWith('.exe')
            ? p.name.substring(0, p.name.length - 4)
            : p.name;
        final label = (rawDesc != null && rawDesc.isNotEmpty)
            ? rawDesc
            : fallbackName;
        map[key] = _ProcessGroup(
          key: key,
          binaryId: p.binaryId,
          label: label,
          name: p.name,
          path: p.path,
          sigPending: p.sigPending,
          isSigned: p.isSigned,
          signerCn: p.signerCn,
          isApp: p.isApp,
          cpuPct: p.cpuPct,
          memBytes: p.memBytes,
          totalDiskBps: p.totalDiskBps,
          totalNetBps: p.totalNetBps,
          gpuPct: p.gpuPct,
          gpuVramBytes: p.gpuVramBytes,
          instances: [p],
        );
      } else {
        existing.isApp = existing.isApp || p.isApp;
        existing.sigPending = existing.sigPending && p.sigPending;
        if (p.isSigned) {
          existing.isSigned = true;
          existing.signerCn ??= p.signerCn;
        }
        existing.cpuPct += p.cpuPct;
        existing.memBytes += p.memBytes;
        existing.totalDiskBps += p.totalDiskBps;
        existing.totalNetBps += p.totalNetBps;
        if (p.gpuPct != null) {
          existing.gpuPct = (existing.gpuPct ?? 0.0) + p.gpuPct!;
        }
        if (p.gpuVramBytes != null) {
          existing.gpuVramBytes =
              (existing.gpuVramBytes ?? 0) + p.gpuVramBytes!;
        }
        existing.instances.add(p);
      }
    }

    final q = widget.search.toLowerCase();
    final groups = map.values.where((g) {
      if (q.isEmpty) return true;
      return g.label.toLowerCase().contains(q) ||
          g.name.toLowerCase().contains(q) ||
          g.path.toLowerCase().contains(q) ||
          (g.signerCn?.toLowerCase().contains(q) ?? false);
    }).toList();

    int compareGroups(_ProcessGroup a, _ProcessGroup b) {
      if (widget.sortMode == _SortMode.publisher) {
        final pa = (a.signerCn ?? (a.isSigned ? 'Signed' : 'Unsigned'))
            .toLowerCase();
        final pb = (b.signerCn ?? (b.isSigned ? 'Signed' : 'Unsigned'))
            .toLowerCase();
        final pubCmp = pa.compareTo(pb);
        if (pubCmp != 0) return pubCmp;
        return a.label.toLowerCase().compareTo(b.label.toLowerCase());
      }
      if (widget.sortMode == _SortMode.appType) {
        return a.label.toLowerCase().compareTo(b.label.toLowerCase());
      }
      if (widget.sortColumn == _AppSortColumn.gpu) {
        final ga = a.gpuPct ?? 0.0;
        final gb = b.gpuPct ?? 0.0;
        final cmp = ga.compareTo(gb);
        if (cmp != 0) return widget.sortAsc ? cmp : -cmp;
        final va = a.gpuVramBytes ?? 0;
        final vb = b.gpuVramBytes ?? 0;
        final vCmp = va.compareTo(vb);
        return widget.sortAsc ? vCmp : -vCmp;
      }
      if (widget.sortColumn == _AppSortColumn.gpuVram) {
        final va = a.gpuVramBytes ?? 0;
        final vb = b.gpuVramBytes ?? 0;
        final cmp = va.compareTo(vb);
        if (cmp != 0) return widget.sortAsc ? cmp : -cmp;
        final ga = a.gpuPct ?? 0.0;
        final gb = b.gpuPct ?? 0.0;
        final gCmp = ga.compareTo(gb);
        return widget.sortAsc ? gCmp : -gCmp;
      }
      final cmp = switch (widget.sortColumn) {
        _AppSortColumn.name =>
          a.label.toLowerCase().compareTo(b.label.toLowerCase()),
        _AppSortColumn.cpu => a.cpuPct.compareTo(b.cpuPct),
        _AppSortColumn.memory => a.memBytes.compareTo(b.memBytes),
        _AppSortColumn.disk => a.totalDiskBps.compareTo(b.totalDiskBps),
        _AppSortColumn.network => a.totalNetBps.compareTo(b.totalNetBps),
        _AppSortColumn.gpu || _AppSortColumn.gpuVram => 0,
        _AppSortColumn.instances => a.count.compareTo(b.count),
      };
      return widget.sortAsc ? cmp : -cmp;
    }

    groups.sort(compareGroups);

    // Freeze row order while hovering over a live-metric sort so rows never jump under the cursor
    if (_isHovering &&
        widget.sortMode == _SortMode.activeMetric &&
        _frozenOrderKeys.isNotEmpty) {
      final orderMap = <String, int>{};
      for (var i = 0; i < _frozenOrderKeys.length; i++) {
        orderMap[_frozenOrderKeys[i]] = i;
      }
      groups.sort((a, b) {
        final ia = orderMap[a.key] ?? 999999;
        final ib = orderMap[b.key] ?? 999999;
        if (ia != ib) return ia.compareTo(ib);
        return compareGroups(a, b);
      });
    } else {
      _frozenOrderKeys = groups.map((g) => g.key).toList();
    }

    return groups;
  }

  @override
  Widget build(BuildContext context) {
    final allGroups = _buildGroups();
    final orderPaused =
        _isHovering && widget.sortMode == _SortMode.activeMetric;

    final rows = <_LiveRow>[const _LiveRow.header()];
    if (widget.sortMode == _SortMode.appType) {
      final apps = allGroups.where((g) => g.isApp).toList();
      final background = allGroups.where((g) => !g.isApp).toList();
      if (apps.isNotEmpty) {
        rows.add(_LiveRow.section('Apps', apps.length));
        for (final g in apps) {
          rows.add(_LiveRow.group(g));
          if (g.count > 1 && _expandedKeys.contains(g.key)) {
            for (final child in g.instances) {
              rows.add(_LiveRow.child(g, child));
            }
          }
        }
      }
      if (background.isNotEmpty) {
        rows.add(_LiveRow.section('Background Processes', background.length));
        for (final g in background) {
          rows.add(_LiveRow.group(g));
          if (g.count > 1 && _expandedKeys.contains(g.key)) {
            for (final child in g.instances) {
              rows.add(_LiveRow.child(g, child));
            }
          }
        }
      }
    } else {
      for (final g in allGroups) {
        rows.add(_LiveRow.group(g));
        if (g.count > 1 && _expandedKeys.contains(g.key)) {
          for (final child in g.instances) {
            rows.add(_LiveRow.child(g, child));
          }
        }
      }
    }

    return MouseRegion(
      onEnter: (_) {
        if (!_isHovering) {
          setState(() => _isHovering = true);
        }
      },
      onExit: (_) {
        if (_isHovering) {
          setState(() => _isHovering = false);
        }
      },
      child: ListView.separated(
        itemCount: rows.length,
        separatorBuilder: (_, __) => const Divider(height: 1),
        itemBuilder: (context, index) {
          final row = rows[index];
          switch (row.kind) {
            case _LiveRowKind.header:
              return _TableHeaderRow(
                sortColumn: widget.sortColumn,
                sortAsc: widget.sortAsc,
                activeTab: widget.activeTab,
                fourthLabel: 'Instances',
                orderPaused: orderPaused,
                onSort: widget.onSort,
              );
          case _LiveRowKind.section:
            final theme = Theme.of(context);
            return Container(
              color: theme.colorScheme.surfaceContainerHighest
                  .withValues(alpha: 0.35),
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 7),
              child: Text(
                '${row.sectionTitle} (${row.sectionCount})',
                style: theme.textTheme.labelMedium?.copyWith(
                  fontWeight: FontWeight.w700,
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            );
          case _LiveRowKind.group:
            final group = row.group!;
            final isSelected = group.binaryId == widget.selectedBinaryId;
            final isExpanded = _expandedKeys.contains(group.key);
            return InkWell(
              onTap: () => widget.onSelectBinary(group.binaryId),
              child: Container(
                color: isSelected
                    ? Formatters.withOpacityCompat(
                        Theme.of(context).colorScheme.primary,
                        0.09,
                      )
                    : null,
                padding:
                    const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
                child: Row(
                  children: [
                    SizedBox(
                      width: 24,
                      child: group.count > 1
                          ? IconButton(
                              padding: EdgeInsets.zero,
                              constraints: const BoxConstraints(),
                              iconSize: 18,
                              icon: Icon(
                                isExpanded
                                    ? Icons.expand_more
                                    : Icons.chevron_right,
                              ),
                              onPressed: () {
                                setState(() {
                                  if (isExpanded) {
                                    _expandedKeys.remove(group.key);
                                  } else {
                                    _expandedKeys.add(group.key);
                                  }
                                });
                              },
                            )
                          : null,
                    ),
                    Expanded(
                      flex: 4,
                      child: Row(
                        children: [
                          AppActionMenu(
                            binaryId: group.binaryId,
                            appLabel: group.label,
                            binaryPath: group.path,
                            controller: widget.controller,
                            instanceCount: group.count,
                          ),
                          const SizedBox(width: 8),
                          AppIcon(
                            binaryId: group.binaryId,
                            size: 20,
                            isSigned: group.isSigned || group.sigPending,
                          ),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Row(
                              children: [
                                Flexible(
                                  child: Text(
                                    group.label,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: const TextStyle(
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                ),
                                if (group.count > 1) ...[
                                  const SizedBox(width: 6),
                                  Text(
                                    '×${group.count}',
                                    style: Theme.of(context)
                                        .textTheme
                                        .labelSmall
                                        ?.copyWith(
                                          color: Theme.of(context)
                                              .colorScheme
                                              .onSurfaceVariant,
                                          fontWeight: FontWeight.w600,
                                        ),
                                  ),
                                ],
                                const SizedBox(width: 8),
                                if (group.isSigned)
                                  Flexible(
                                    child: Text(
                                      group.signerCn ?? 'Signed',
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: Theme.of(context)
                                          .textTheme
                                          .labelSmall
                                          ?.copyWith(
                                            color: Theme.of(context)
                                                .colorScheme
                                                .onSurfaceVariant,
                                          ),
                                    ),
                                  )
                                else if (!group.sigPending)
                                  Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 6,
                                      vertical: 1.5,
                                    ),
                                    decoration: BoxDecoration(
                                      color: Colors.amber.withValues(alpha: 0.18),
                                      borderRadius: BorderRadius.circular(4),
                                    ),
                                    child: const Text(
                                      'Unsigned',
                                      style: TextStyle(
                                        color: Colors.amber,
                                        fontSize: 10,
                                        fontWeight: FontWeight.w600,
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (widget.activeTab == MonitorTab.gpu) ...[
                      Expanded(
                        child: Text(
                          group.gpuPct != null
                              ? Formatters.pct(group.gpuPct!)
                              : '—',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.right,
                        ),
                      ),
                      Expanded(
                        child: Text(
                          (group.gpuVramBytes != null &&
                                  group.gpuVramBytes! > 0)
                              ? Formatters.bytes(group.gpuVramBytes!)
                              : '—',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.right,
                        ),
                      ),
                      Expanded(
                        child: Text(
                          Formatters.pct(group.cpuPct),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.right,
                        ),
                      ),
                      Expanded(
                        child: Text(
                          Formatters.bytes(group.memBytes),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          textAlign: TextAlign.right,
                        ),
                      ),
                    ] else ...[
                      Expanded(
                        child: Text(
                          Formatters.pct(group.cpuPct),
                          textAlign: TextAlign.right,
                        ),
                      ),
                      Expanded(
                        child: Text(
                          Formatters.bytes(group.memBytes),
                          textAlign: TextAlign.right,
                        ),
                      ),
                      Expanded(
                        child: Text(
                          widget.activeTab == MonitorTab.network
                              ? Formatters.bps(group.totalNetBps)
                              : Formatters.bps(group.totalDiskBps),
                          textAlign: TextAlign.right,
                        ),
                      ),
                    ],
                    Expanded(
                      child: Text(
                        group.count > 1
                            ? '×${group.count}'
                            : '${group.instances.first.pid}',
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                  ],
                ),
              ),
            );
          case _LiveRowKind.child:
            final child = row.child!;
            return Padding(
              padding: const EdgeInsets.fromLTRB(48, 6, 12, 6),
              child: Row(
                children: [
                  Expanded(
                    flex: 4,
                    child: Text(
                      '${child.name}  (PID ${child.pid})',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context).textTheme.bodySmall?.copyWith(
                            color: Theme.of(context)
                                .colorScheme
                                .onSurfaceVariant,
                          ),
                    ),
                  ),
                  if (widget.activeTab == MonitorTab.gpu) ...[
                    Expanded(
                      child: Text(
                        child.gpuPct != null
                            ? Formatters.pct(child.gpuPct!)
                            : '—',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                    Expanded(
                      child: Text(
                        (child.gpuVramBytes != null && child.gpuVramBytes! > 0)
                            ? Formatters.bytes(child.gpuVramBytes!)
                            : '—',
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                    Expanded(
                      child: Text(
                        Formatters.pct(child.cpuPct),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                    Expanded(
                      child: Text(
                        Formatters.bytes(child.memBytes),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                  ] else ...[
                    Expanded(
                      child: Text(
                        Formatters.pct(child.cpuPct),
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                    Expanded(
                      child: Text(
                        Formatters.bytes(child.memBytes),
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                    Expanded(
                      child: Text(
                        widget.activeTab == MonitorTab.network
                            ? Formatters.bps(child.totalNetBps)
                            : Formatters.bps(child.totalDiskBps),
                        textAlign: TextAlign.right,
                        style: Theme.of(context).textTheme.bodySmall,
                      ),
                    ),
                  ],
                  Expanded(
                    child: Text(
                      'PID ${child.pid}',
                      textAlign: TextAlign.right,
                      style: Theme.of(context).textTheme.labelSmall,
                    ),
                  ),
                ],
              ),
            );
        }
        },
      ),
    );
  }
}

class _SortByDropdown extends StatelessWidget {
  const _SortByDropdown({
    required this.sortMode,
    required this.activeMetricLabel,
    required this.onChanged,
  });

  final _SortMode sortMode;
  final String activeMetricLabel;
  final ValueChanged<_SortMode> onChanged;

  String _labelFor(_SortMode mode) {
    return switch (mode) {
      _SortMode.activeMetric => activeMetricLabel,
      _SortMode.publisher => 'Publisher',
      _SortMode.appType => 'App Type',
    };
  }

  @override
  Widget build(BuildContext context) {
    return OcDropdown<_SortMode>(
      icon: Icons.sort_rounded,
      prefix: 'Sort by: ',
      label: _labelFor(sortMode),
      tooltip: 'Sort applications',
      compact: true,
      alignRight: true,
      minMenuWidth: 175,
      items: [
        for (final mode in _SortMode.values)
          OcMenuItem<_SortMode>(
            value: mode,
            label: _labelFor(mode),
            selected: sortMode == mode,
          ),
      ],
      onSelected: onChanged,
    );
  }
}

class _HistoricalAppsTable extends StatelessWidget {
  const _HistoricalAppsTable({
    required this.apps,
    required this.search,
    required this.sortMode,
    required this.activeTab,
    required this.sortColumn,
    required this.sortAsc,
    required this.selectedBinaryId,
    this.momentWindowSecs,
    required this.onSort,
    required this.onSelectBinary,
  });

  final List<AppAggregate> apps;
  final String search;
  final _SortMode sortMode;
  final MonitorTab activeTab;
  final _AppSortColumn sortColumn;
  final bool sortAsc;
  final int? selectedBinaryId;
  final int? momentWindowSecs;
  final ValueChanged<_AppSortColumn> onSort;
  final ValueChanged<int> onSelectBinary;

  @override
  Widget build(BuildContext context) {
    final q = search.toLowerCase();
    final filtered = apps.where((a) {
      if (q.isEmpty) return true;
      return a.name.toLowerCase().contains(q) ||
          a.path.toLowerCase().contains(q) ||
          (a.signerCn?.toLowerCase().contains(q) ?? false);
    }).toList();

    filtered.sort((a, b) {
      if (sortMode == _SortMode.publisher) {
        final pa = (a.signerCn ?? (a.isSigned ? 'Signed' : 'Unsigned'))
            .toLowerCase();
        final pb = (b.signerCn ?? (b.isSigned ? 'Signed' : 'Unsigned'))
            .toLowerCase();
        final pubCmp = pa.compareTo(pb);
        if (pubCmp != 0) return pubCmp;
        return a.name.toLowerCase().compareTo(b.name.toLowerCase());
      }
      if (sortMode == _SortMode.appType) {
        return a.name.toLowerCase().compareTo(b.name.toLowerCase());
      }
      if (sortColumn == _AppSortColumn.gpu) {
        final cmp = a.avgGpuPct.compareTo(b.avgGpuPct);
        if (cmp != 0) return sortAsc ? cmp : -cmp;
        final vCmp = a.avgGpuVramBytes.compareTo(b.avgGpuVramBytes);
        return sortAsc ? vCmp : -vCmp;
      }
      if (sortColumn == _AppSortColumn.gpuVram) {
        final cmp = a.avgGpuVramBytes.compareTo(b.avgGpuVramBytes);
        if (cmp != 0) return sortAsc ? cmp : -cmp;
        final gCmp = a.avgGpuPct.compareTo(b.avgGpuPct);
        return sortAsc ? gCmp : -gCmp;
      }
      final cmp = switch (sortColumn) {
        _AppSortColumn.name => a.name.toLowerCase().compareTo(b.name.toLowerCase()),
        _AppSortColumn.cpu => a.avgCpuPct.compareTo(b.avgCpuPct),
        _AppSortColumn.memory => a.avgMemBytes.compareTo(b.avgMemBytes),
        _AppSortColumn.disk => a.totalDiskBytes.compareTo(b.totalDiskBytes),
        _AppSortColumn.network => a.totalNetBytes.compareTo(b.totalNetBytes),
        _AppSortColumn.gpu || _AppSortColumn.gpuVram => 0,
        _AppSortColumn.instances =>
          a.maxInstanceCount.compareTo(b.maxInstanceCount),
      };
      return sortAsc ? cmp : -cmp;
    });

    if (filtered.isEmpty) {
      return Center(
        child: Text(
          'No app telemetry for this window',
          style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
        ),
      );
    }

    return ListView.separated(
      itemCount: filtered.length + 1,
      separatorBuilder: (_, __) => const Divider(height: 1),
      itemBuilder: (context, index) {
        if (index == 0) {
          return _TableHeaderRow(
            sortColumn: sortColumn,
            sortAsc: sortAsc,
            activeTab: activeTab,
            fourthLabel: 'Max Procs',
            onSort: onSort,
          );
        }
        final app = filtered[index - 1];
        final isSelected = app.binaryId == selectedBinaryId;
        return InkWell(
          onTap: () => onSelectBinary(app.binaryId),
          child: Container(
            color: isSelected
                ? Formatters.withOpacityCompat(
                    Theme.of(context).colorScheme.primary,
                    0.09,
                  )
                : null,
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
            child: Row(
              children: [
                Expanded(
                  flex: 4,
                  child: Row(
                    children: [
                      AppIcon(
                        binaryId: app.binaryId,
                        size: 20,
                        isSigned: app.isSigned,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              app.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(fontWeight: FontWeight.w600),
                            ),
                            Text(
                              app.signerCn ??
                                  app.company ??
                                  (app.isSigned ? 'Signed' : 'Unsigned'),
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: Theme.of(context).textTheme.labelSmall,
                            ),
                          ],
                        ),
                      ),
                    ],
                  ),
                ),
                if (activeTab == MonitorTab.gpu) ...[
                  Expanded(
                    child: Text(
                      Formatters.pct(app.avgGpuPct),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      textAlign: TextAlign.right,
                    ),
                  ),
                  Expanded(
                    child: Text(
                      app.avgGpuVramBytes > 0
                          ? Formatters.bytes(app.avgGpuVramBytes)
                          : '—',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      textAlign: TextAlign.right,
                    ),
                  ),
                  Expanded(
                    child: Text(
                      Formatters.pct(app.avgCpuPct),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      textAlign: TextAlign.right,
                    ),
                  ),
                  Expanded(
                    child: Text(
                      Formatters.bytes(app.avgMemBytes),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      textAlign: TextAlign.right,
                    ),
                  ),
                ] else ...[
                  Expanded(
                    child: Text(
                      Formatters.pct(app.avgCpuPct),
                      textAlign: TextAlign.right,
                    ),
                  ),
                  Expanded(
                    child: Text(
                      Formatters.bytes(app.avgMemBytes),
                      textAlign: TextAlign.right,
                    ),
                  ),
                  Expanded(
                    child: Text(
                      () {
                        final bytes = activeTab == MonitorTab.network
                            ? app.totalNetBytes
                            : app.totalDiskBytes;
                        if (momentWindowSecs != null) {
                          return Formatters.bps(
                            (bytes / math.max(1, momentWindowSecs!)).round(),
                          );
                        }
                        return Formatters.bytes(bytes);
                      }(),
                      textAlign: TextAlign.right,
                    ),
                  ),
                ],
                Expanded(
                  child: Text(
                    '${app.maxInstanceCount}',
                    textAlign: TextAlign.right,
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _TableHeaderRow extends StatelessWidget {
  const _TableHeaderRow({
    required this.sortColumn,
    required this.sortAsc,
    required this.activeTab,
    required this.fourthLabel,
    this.orderPaused = false,
    required this.onSort,
  });

  final _AppSortColumn sortColumn;
  final bool sortAsc;
  final MonitorTab activeTab;
  final String fourthLabel;
  final bool orderPaused;
  final ValueChanged<_AppSortColumn> onSort;

  Widget _headerCell(
    BuildContext context,
    String label,
    _AppSortColumn col, {
    int flex = 1,
    bool alignRight = true,
  }) {
    final active = sortColumn == col;
    return Expanded(
      flex: flex,
      child: InkWell(
        onTap: () => onSort(col),
        child: Row(
          mainAxisSize: MainAxisSize.max,
          mainAxisAlignment:
              alignRight ? MainAxisAlignment.end : MainAxisAlignment.start,
          children: [
            Flexible(
              child: Text(
                label,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.labelMedium?.copyWith(
                      fontWeight: FontWeight.w600,
                      color: active
                          ? Theme.of(context).colorScheme.primary
                          : Theme.of(context).colorScheme.onSurfaceVariant,
                    ),
              ),
            ),
            if (!alignRight && orderPaused) ...[
              const SizedBox(width: 6),
              Flexible(
                child: Text(
                  'Paused',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: Theme.of(context).textTheme.labelSmall?.copyWith(
                        color: Theme.of(context).colorScheme.primary,
                        fontSize: 10,
                      ),
                ),
              ),
            ],
            if (active)
              Icon(
                sortAsc ? Icons.arrow_drop_up : Icons.arrow_drop_down,
                size: 16,
                color: Theme.of(context).colorScheme.primary,
              ),
          ],
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
      child: Row(
        children: [
          _headerCell(
            context,
            'Application',
            _AppSortColumn.name,
            flex: 4,
            alignRight: false,
          ),
          if (activeTab == MonitorTab.gpu) ...[
            _headerCell(context, 'GPU', _AppSortColumn.gpu),
            _headerCell(context, 'VRAM', _AppSortColumn.gpuVram),
            _headerCell(context, 'CPU', _AppSortColumn.cpu),
            _headerCell(context, 'Memory', _AppSortColumn.memory),
          ] else ...[
            _headerCell(context, 'CPU', _AppSortColumn.cpu),
            _headerCell(context, 'Memory', _AppSortColumn.memory),
            activeTab == MonitorTab.network
                ? _headerCell(context, 'Network', _AppSortColumn.network)
                : _headerCell(context, 'Disk', _AppSortColumn.disk),
          ],
          _headerCell(context, fourthLabel, _AppSortColumn.instances),
        ],
      ),
    );
  }
}

class _RenameDeviceDialog extends StatefulWidget {
  const _RenameDeviceDialog({
    required this.hardwareLabel,
    required this.initialAlias,
  });

  final String hardwareLabel;
  final String? initialAlias;

  @override
  State<_RenameDeviceDialog> createState() => _RenameDeviceDialogState();
}

class _RenameDeviceDialogState extends State<_RenameDeviceDialog> {
  late final TextEditingController _ctrl;

  @override
  void initState() {
    super.initState();
    _ctrl = TextEditingController(text: widget.initialAlias ?? '');
  }

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final hasExisting =
        widget.initialAlias != null && widget.initialAlias!.isNotEmpty;
    return AlertDialog(
      title: const Text('Rename Device'),
      content: SizedBox(
        width: 380,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              widget.hardwareLabel,
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                    color: Theme.of(context).colorScheme.onSurfaceVariant,
                  ),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _ctrl,
              autofocus: true,
              decoration: const InputDecoration(
                labelText: 'Custom alias',
                hintText: 'e.g. OS NVMe, Games HDD, Home Wi-Fi',
              ),
              onSubmitted: (_) =>
                  Navigator.of(context).pop(('save', _ctrl.text)),
            ),
          ],
        ),
      ),
      actions: [
        if (hasExisting)
          TextButton(
            onPressed: () => Navigator.of(context).pop(('reset', null)),
            child: const Text('Reset'),
          ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(('save', _ctrl.text)),
          child: const Text('Save'),
        ),
      ],
    );
  }
}
