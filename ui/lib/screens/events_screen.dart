import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../models/models.dart';
import '../services/api_client.dart';
import '../state/monitor_controller.dart';
import '../utils/formatters.dart';
import '../widgets/app_action_menu.dart';
import '../widgets/app_icon.dart';
import '../widgets/oc_dropdown.dart';

class EventsScreen extends StatefulWidget {
  const EventsScreen({
    super.key,
    required this.api,
    required this.controller,
  });

  final OpenControlApiClient api;
  final MonitorController controller;

  @override
  State<EventsScreen> createState() => _EventsScreenState();
}

class _EventsScreenState extends State<EventsScreen> {
  EventType? _selectedType;
  Severity? _selectedSeverity;
  String _search = '';
  List<SecurityEvent> _fetchedEvents = [];
  bool _loading = false;

  SecurityEvent? _selectedEvent;
  BinaryDetail? _selectedBinaryDetail;
  bool _loadingBinary = false;

  @override
  void initState() {
    super.initState();
    _fetchHistorical();
  }

  Future<void> _fetchHistorical() async {
    setState(() => _loading = true);
    try {
      final items = await widget.api.getEvents(
        eventType: _selectedType,
        limit: 250,
      );
      if (!mounted) return;
      setState(() {
        _fetchedEvents = items;
        _loading = false;
      });
    } catch (_) {
      if (!mounted) return;
      setState(() => _loading = false);
    }
  }

  Future<void> _selectEvent(SecurityEvent ev) async {
    setState(() {
      _selectedEvent = ev;
      _selectedBinaryDetail = null;
      _loadingBinary = ev.binaryId != null && ev.binaryId! > 0;
    });

    if (ev.binaryId != null && ev.binaryId! > 0) {
      try {
        final detail = await widget.api.getBinaryDetail(ev.binaryId!);
        if (!mounted || _selectedEvent?.id != ev.id) return;
        setState(() {
          _selectedBinaryDetail = detail;
          _loadingBinary = false;
        });
      } catch (_) {
        if (!mounted || _selectedEvent?.id != ev.id) return;
        setState(() => _loadingBinary = false);
      }
    }
  }

  List<SecurityEvent> _mergedEvents() {
    final map = <int, SecurityEvent>{};
    for (final e in _fetchedEvents) {
      map[e.id] = e;
    }
    for (final e in widget.controller.recentEvents) {
      map[e.id] = e;
    }
    final all = map.values.toList()
      ..sort((a, b) => b.tsMs.compareTo(a.tsMs));
    final filterBinaryId = widget.controller.eventsFilterBinaryId;

    return all.where((e) {
      if (filterBinaryId != null && e.binaryId != filterBinaryId) return false;
      if (_selectedType != null && e.eventType != _selectedType) return false;
      if (_selectedSeverity != null && e.severity != _selectedSeverity) {
        return false;
      }
      if (_search.isNotEmpty) {
        final q = _search.toLowerCase();
        return e.summary.toLowerCase().contains(q) ||
            e.eventType.displayName.toLowerCase().contains(q) ||
            e.detailsJson.toLowerCase().contains(q);
      }
      return true;
    }).toList();
  }

  Color _severityColor(Severity severity) {
    return switch (severity) {
      Severity.info => const Color(0xFF64748B),
      Severity.notice => const Color(0xFF06B6D4),
      Severity.warning => const Color(0xFFF59E0B),
      Severity.critical => const Color(0xFFF43F5E),
    };
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final theme = Theme.of(context);
        final accent = theme.colorScheme.primary;
        final events = _mergedEvents();
        final filterBinaryId = widget.controller.eventsFilterBinaryId;

        return Padding(
          padding: const EdgeInsets.all(20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'Security & System Events',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.headlineSmall?.copyWith(
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                  ),
                  const SizedBox(width: 12),
                  if (_loading)
                    const Padding(
                      padding: EdgeInsets.only(right: 12),
                      child: SizedBox(
                        width: 16,
                        height: 16,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      ),
                    ),
                  IconButton(
                    onPressed: _fetchHistorical,
                    icon: const Icon(Icons.refresh),
                    tooltip: 'Refresh events',
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  SizedBox(
                    width: 260,
                    child: TextField(
                      decoration: const InputDecoration(
                        hintText: 'Search events...',
                        prefixIcon: Icon(Icons.search, size: 18),
                      ),
                      onChanged: (v) => setState(() => _search = v.trim()),
                    ),
                  ),
                  OcDropdown<EventType?>(
                    icon: Icons.category_outlined,
                    label: _selectedType?.displayName ?? 'All types',
                    tooltip: 'Filter by event type',
                    minMenuWidth: 215,
                    items: [
                      OcMenuItem<EventType?>(
                        value: null,
                        label: 'All types',
                        selected: _selectedType == null,
                      ),
                      ...EventType.values.map(
                        (t) => OcMenuItem<EventType?>(
                          value: t,
                          label: t.displayName,
                          selected: _selectedType == t,
                        ),
                      ),
                    ],
                    onSelected: (v) {
                      setState(() => _selectedType = v);
                      _fetchHistorical();
                    },
                  ),
                  OcDropdown<Severity?>(
                    icon: Icons.flag_outlined,
                    label: _selectedSeverity?.displayName ?? 'All severities',
                    tooltip: 'Filter by severity',
                    minMenuWidth: 170,
                    items: [
                      OcMenuItem<Severity?>(
                        value: null,
                        label: 'All severities',
                        selected: _selectedSeverity == null,
                      ),
                      ...Severity.values.map(
                        (s) => OcMenuItem<Severity?>(
                          value: s,
                          label: s.displayName,
                          icon: Icons.circle,
                          iconColor: _severityColor(s),
                          selected: _selectedSeverity == s,
                        ),
                      ),
                    ],
                    onSelected: (v) => setState(() => _selectedSeverity = v),
                  ),
                  if (filterBinaryId != null)
                    InputChip(
                      label: Text('Filtered by app (#$filterBinaryId)'),
                      onDeleted: widget.controller.clearEventsFilter,
                      visualDensity: VisualDensity.compact,
                    ),
                ],
              ),
              const SizedBox(height: 14),
              Expanded(
                child: LayoutBuilder(
                  builder: (context, constraints) {
                    final isNarrow = MediaQuery.sizeOf(context).width < 1050;
                    final listCard = Card(
                      child: events.isEmpty
                          ? const Center(
                              child: Text('No events match the current filters'),
                            )
                          : ListView.separated(
                              itemCount: events.length,
                              separatorBuilder: (_, __) =>
                                  const Divider(height: 1),
                              itemBuilder: (context, index) {
                                final ev = events[index];
                                final sevColor = _severityColor(ev.severity);
                                final isSelected = _selectedEvent?.id == ev.id;
                                return LayoutBuilder(
                                  builder: (context, constraints) {
                                    if (constraints.maxWidth < 140) {
                                      return const SizedBox.shrink();
                                    }
                                    return InkWell(
                                      onTap: () => _selectEvent(ev),
                                      child: Container(
                                        color: isSelected
                                            ? accent.withValues(alpha: 0.10)
                                            : null,
                                        padding: const EdgeInsets.symmetric(
                                          horizontal: 14,
                                          vertical: 10,
                                        ),
                                        child: Row(
                                          children: [
                                            Container(
                                              width: 76,
                                              padding:
                                                  const EdgeInsets.symmetric(
                                                horizontal: 8,
                                                vertical: 4,
                                              ),
                                              decoration: BoxDecoration(
                                                color: Formatters
                                                    .withOpacityCompat(
                                                  sevColor,
                                                  0.15,
                                                ),
                                                borderRadius:
                                                    BorderRadius.circular(6),
                                                border: Border.all(
                                                  color: Formatters
                                                      .withOpacityCompat(
                                                    sevColor,
                                                    0.5,
                                                  ),
                                                ),
                                              ),
                                              child: Text(
                                                ev.severity.displayName
                                                    .toUpperCase(),
                                                textAlign: TextAlign.center,
                                                maxLines: 1,
                                                overflow: TextOverflow.ellipsis,
                                                style: TextStyle(
                                                  color: sevColor,
                                                  fontSize: 10,
                                                  fontWeight: FontWeight.w700,
                                                ),
                                              ),
                                            ),
                                            const SizedBox(width: 14),
                                            Expanded(
                                              child: Column(
                                                crossAxisAlignment:
                                                    CrossAxisAlignment.start,
                                                mainAxisSize: MainAxisSize.min,
                                                children: [
                                                  Text(
                                                    ev.summary,
                                                    maxLines: 1,
                                                    overflow:
                                                        TextOverflow.ellipsis,
                                                    style: theme
                                                        .textTheme.bodyMedium
                                                        ?.copyWith(
                                                      fontWeight:
                                                          FontWeight.w600,
                                                    ),
                                                  ),
                                                  const SizedBox(height: 2),
                                                  Text(
                                                    '${ev.eventType.displayName}'
                                                    '${ev.pid != null ? ' · PID ${ev.pid}' : ''}'
                                                    '${ev.parentPid != null ? ' (PPID ${ev.parentPid})' : ''}',
                                                    maxLines: 1,
                                                    overflow:
                                                        TextOverflow.ellipsis,
                                                    style: theme
                                                        .textTheme.bodySmall
                                                        ?.copyWith(
                                                      color: theme.colorScheme
                                                          .onSurfaceVariant,
                                                    ),
                                                  ),
                                                ],
                                              ),
                                            ),
                                            const SizedBox(width: 12),
                                            Text(
                                              Formatters.dateTimeMs(
                                                ev.tsMs,
                                                full: true,
                                              ),
                                              style: theme.textTheme.labelSmall
                                                  ?.copyWith(
                                                color: theme.colorScheme
                                                    .onSurfaceVariant,
                                              ),
                                            ),
                                          ],
                                        ),
                                      ),
                                    );
                                  },
                                );
                              },
                            ),
                    );

                    Widget? detailPanel;
                    if (_selectedEvent != null) {
                      detailPanel = _EventDetailPanel(
                        event: _selectedEvent!,
                        severityColor:
                            _severityColor(_selectedEvent!.severity),
                        binaryDetail: _selectedBinaryDetail,
                        loadingBinary: _loadingBinary,
                        controller: widget.controller,
                        onClose: () => setState(() {
                          _selectedEvent = null;
                          _selectedBinaryDetail = null;
                        }),
                      );
                    }

                    if (isNarrow) {
                      final panelWidth =
                          math.min(390.0, math.max(260.0, constraints.maxWidth - 24));
                      return Stack(
                        children: [
                          Positioned.fill(child: listCard),
                          if (detailPanel != null) ...[
                            Positioned.fill(
                              child: GestureDetector(
                                onTap: () => setState(() {
                                  _selectedEvent = null;
                                  _selectedBinaryDetail = null;
                                }),
                                child: Container(
                                  color: Colors.black.withValues(alpha: 0.35),
                                ),
                              ),
                            ),
                            Positioned(
                              top: 0,
                              bottom: 0,
                              right: 0,
                              width: panelWidth,
                              child: Material(
                                elevation: 16,
                                color: Colors.transparent,
                                child: detailPanel,
                              ),
                            ),
                          ],
                        ],
                      );
                    }

                    return Row(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Expanded(child: listCard),
                        if (detailPanel != null) ...[
                          const SizedBox(width: 14),
                          SizedBox(width: 390, child: detailPanel),
                        ],
                      ],
                    );
                  },
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}

class _EventDetailPanel extends StatelessWidget {
  const _EventDetailPanel({
    required this.event,
    required this.severityColor,
    required this.binaryDetail,
    required this.loadingBinary,
    required this.controller,
    required this.onClose,
  });

  final SecurityEvent event;
  final Color severityColor;
  final BinaryDetail? binaryDetail;
  final bool loadingBinary;
  final MonitorController controller;
  final VoidCallback onClose;

  IconData _iconForEvent(EventType type) {
    return switch (type) {
      EventType.cameraAccess => Icons.videocam_outlined,
      EventType.micAccess => Icons.mic_none_rounded,
      EventType.locationAccess => Icons.location_on_outlined,
      EventType.hostsFileChanged => Icons.dns_outlined,
      EventType.newStartupApp => Icons.power_settings_new_rounded,
      EventType.newBrowserExtension => Icons.extension_outlined,
      EventType.unsignedLaunch => Icons.gpp_maybe_outlined,
      EventType.hashChanged => Icons.update_rounded,
      EventType.binaryFirstSeen => Icons.rocket_launch_outlined,
      EventType.timelinePin => Icons.push_pin_outlined,
      EventType.appKilled => Icons.dangerous_outlined,
      EventType.appDisabled => Icons.block_outlined,
      EventType.networkBlocked => Icons.wifi_off_outlined,
      EventType.priorityChanged => Icons.speed_outlined,
      _ => Icons.notifications_active_outlined,
    };
  }

  Future<void> _openInExplorer(String path) async {
    if (!Platform.isWindows || path.trim().isEmpty) return;
    try {
      await Process.start('explorer.exe', ['/select,$path']);
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final details = event.parsedDetails ?? const <String, dynamic>{};
    final bin = binaryDetail?.binary;
    final path = bin?.path ?? details['path']?.toString() ?? '';
    final isRunning = event.binaryId != null &&
        controller.liveProcesses.any((p) => p.binaryId == event.binaryId);

    String prettyJson = '';
    if (details.isNotEmpty) {
      prettyJson = const JsonEncoder.withIndent('  ').convert(details);
    }

    return Card(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Header
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 14, 10, 12),
            child: Row(
              children: [
                Container(
                  width: 32,
                  height: 32,
                  decoration: BoxDecoration(
                    color: severityColor.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  alignment: Alignment.center,
                  child: Icon(
                    _iconForEvent(event.eventType),
                    size: 18,
                    color: severityColor,
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Row(
                        children: [
                          Flexible(
                            child: Text(
                              event.eventType.displayName,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.titleSmall?.copyWith(
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                          const SizedBox(width: 6),
                          Container(
                            padding: const EdgeInsets.symmetric(
                              horizontal: 6,
                              vertical: 1.5,
                            ),
                            decoration: BoxDecoration(
                              color: severityColor.withValues(alpha: 0.14),
                              borderRadius: BorderRadius.circular(5),
                            ),
                            child: Text(
                              event.severity.displayName,
                              style: TextStyle(
                                color: severityColor,
                                fontSize: 10,
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                          ),
                        ],
                      ),
                      const SizedBox(height: 2),
                      Text(
                        Formatters.dateTimeMs(event.tsMs, full: true),
                        style: theme.textTheme.labelSmall?.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ),
                ),
                IconButton(
                  onPressed: onClose,
                  icon: const Icon(Icons.close, size: 18),
                  tooltip: 'Close details',
                ),
              ],
            ),
          ),
          const Divider(height: 1),
          Expanded(
            child: ListView(
              padding: const EdgeInsets.all(16),
              children: [
                Text(
                  'Summary',
                  style: theme.textTheme.labelMedium?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 4),
                SelectableText(
                  event.summary,
                  style: theme.textTheme.bodyMedium?.copyWith(
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 14),
                _DetailSection(
                  title: 'Event Metadata',
                  children: [
                    _DetailKv('Event ID', '#${event.id}'),
                    _DetailKv('Type Key', event.eventType.wireName),
                    if (event.pid != null) _DetailKv('PID', '${event.pid}'),
                    if (event.parentPid != null)
                      _DetailKv('Parent PID', '${event.parentPid}'),
                  ],
                ),
                if (event.binaryId != null && event.binaryId! > 0) ...[
                  const SizedBox(height: 14),
                  _DetailSection(
                    title: 'Associated Application',
                    children: [
                      if (loadingBinary)
                        const Padding(
                          padding: EdgeInsets.symmetric(vertical: 8),
                          child: Center(
                            child: SizedBox(
                              width: 18,
                              height: 18,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            ),
                          ),
                        )
                      else if (bin != null) ...[
                        Row(
                          children: [
                            AppIcon(
                              binaryId: bin.id,
                              size: 24,
                              isSigned: bin.isSigned,
                            ),
                            const SizedBox(width: 10),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    bin.name,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: theme.textTheme.bodyMedium?.copyWith(
                                      fontWeight: FontWeight.w700,
                                    ),
                                  ),
                                  Text(
                                    bin.publisherLabel,
                                    maxLines: 1,
                                    overflow: TextOverflow.ellipsis,
                                    style: theme.textTheme.bodySmall?.copyWith(
                                      color: bin.isSigned
                                          ? theme.colorScheme.onSurfaceVariant
                                          : Colors.amber,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 10),
                        _DetailKv('Path', bin.path, copyable: true),
                        if (bin.sha256 != null)
                          _DetailKv('SHA-256', bin.sha256!, copyable: true),
                        if (bin.fileVersion != null &&
                            bin.fileVersion!.isNotEmpty)
                          _DetailKv('Version', bin.fileVersion!),
                        const SizedBox(height: 10),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: [
                            OutlinedButton.icon(
                              onPressed: () => _openInExplorer(bin.path),
                              icon: const Icon(Icons.folder_open_outlined,
                                  size: 15),
                              label: const Text('Open Folder'),
                            ),
                            OutlinedButton.icon(
                              onPressed: () =>
                                  controller.addAlertExclusion(bin.path),
                              icon: const Icon(Icons.notifications_off_outlined,
                                  size: 15),
                              label: const Text('Exclude Alerts'),
                            ),
                            if (isRunning)
                              OutlinedButton.icon(
                                onPressed: () async {
                                  final res =
                                      await controller.killBinary(bin.id);
                                  if (context.mounted) {
                                    AppActionMenu.showResultSnackBar(
                                      context,
                                      res,
                                    );
                                  }
                                },
                                icon: const Icon(
                                  Icons.dangerous_outlined,
                                  size: 15,
                                  color: Colors.redAccent,
                                ),
                                label: const Text(
                                  'Kill',
                                  style: TextStyle(color: Colors.redAccent),
                                ),
                              ),
                          ],
                        ),
                      ] else
                        Text(
                          'Binary #${event.binaryId}',
                          style: theme.textTheme.bodySmall,
                        ),
                    ],
                  ),
                ],
                if (details.isNotEmpty) ...[
                  const SizedBox(height: 14),
                  _DetailSection(
                    title: 'Parsed Details',
                    children: [
                      for (final entry in details.entries)
                        _DetailKv(
                          entry.key,
                          entry.value?.toString() ?? '—',
                          copyable: (entry.value?.toString().length ?? 0) > 20,
                        ),
                    ],
                  ),
                  const SizedBox(height: 14),
                  Row(
                    children: [
                      Text(
                        'Raw Payload',
                        style: theme.textTheme.labelMedium?.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const Spacer(),
                      IconButton(
                        tooltip: 'Copy JSON',
                        icon: const Icon(Icons.copy_rounded, size: 15),
                        onPressed: () {
                          Clipboard.setData(ClipboardData(text: prettyJson));
                        },
                      ),
                    ],
                  ),
                  Container(
                    width: double.infinity,
                    padding: const EdgeInsets.all(10),
                    decoration: BoxDecoration(
                      color:
                          theme.scaffoldBackgroundColor.withValues(alpha: 0.6),
                      borderRadius: BorderRadius.circular(8),
                      border: Border.all(
                        color: theme.dividerTheme.color ?? Colors.white12,
                      ),
                    ),
                    child: SelectableText(
                      prettyJson,
                      style: const TextStyle(
                        fontFamily: 'Consolas',
                        fontSize: 11,
                      ),
                    ),
                  ),
                ] else if (path.isEmpty) ...[
                  const SizedBox(height: 14),
                  Text(
                    'No additional payload fields recorded for this event.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _DetailSection extends StatelessWidget {
  const _DetailSection({
    required this.title,
    required this.children,
  });

  final String title;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Container(
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: theme.scaffoldBackgroundColor.withValues(alpha: 0.45),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(
          color: theme.dividerTheme.color ?? Colors.white12,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            title,
            style: theme.textTheme.labelMedium?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 8),
          ...children,
        ],
      ),
    );
  }
}

class _DetailKv extends StatelessWidget {
  const _DetailKv(this.label, this.value, {this.copyable = false});

  final String label;
  final String value;
  final bool copyable;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 3),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 96,
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.labelSmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          Expanded(
            child: SelectableText(
              value,
              style: theme.textTheme.bodySmall?.copyWith(
                fontFamily: copyable ? 'Consolas' : null,
                fontSize: copyable ? 11 : null,
              ),
            ),
          ),
          if (copyable)
            InkWell(
              borderRadius: BorderRadius.circular(4),
              onTap: () => Clipboard.setData(ClipboardData(text: value)),
              child: Padding(
                padding: const EdgeInsets.all(2),
                child: Icon(
                  Icons.copy_rounded,
                  size: 13,
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
        ],
      ),
    );
  }
}
