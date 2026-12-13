import 'dart:io';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../utils/formatters.dart';
import 'app_action_menu.dart';
import 'app_icon.dart';
import 'oc_dropdown.dart';
import 'process_files_dialog.dart';

class AppInspectorDrawer extends StatelessWidget {
  const AppInspectorDrawer({
    super.key,
    required this.controller,
    required this.detail,
    required this.isLoading,
    required this.onClose,
  });

  final MonitorController controller;
  final BinaryDetail? detail;
  final bool isLoading;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    return Container(
      width: 390,
      decoration: BoxDecoration(
        color: isDark ? const Color(0xFF0E131D) : theme.colorScheme.surface,
        border: Border(
          left: BorderSide(
            color: theme.dividerTheme.color ?? Colors.grey.shade800,
          ),
        ),
      ),
      child: Column(
        children: [
          _DrawerHeader(detail: detail, onClose: onClose),
          const Divider(height: 1),
          Expanded(
            child: isLoading && detail == null
                ? const Center(child: CircularProgressIndicator())
                : detail == null
                    ? const Center(child: Text('Select an app to inspect'))
                    : _DetailBody(
                        controller: controller,
                        detail: detail!,
                      ),
          ),
        ],
      ),
    );
  }
}

class _DrawerHeader extends StatelessWidget {
  const _DrawerHeader({
    required this.detail,
    required this.onClose,
  });

  final BinaryDetail? detail;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final bin = detail?.binary;
    final rawDesc = bin?.description?.trim();
    final title = (rawDesc != null && rawDesc.isNotEmpty)
        ? rawDesc
        : (bin?.name ?? 'App Inspector');

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
      child: Row(
        children: [
          AppIcon(
            binaryId: bin?.id,
            size: 24,
            isSigned: bin?.isSigned ?? true,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Row(
              children: [
                Flexible(
                  child: Text(
                    title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
                if (bin != null) ...[
                  const SizedBox(width: 8),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 7,
                      vertical: 2,
                    ),
                    decoration: BoxDecoration(
                      color: (bin.isSigned
                              ? const Color(0xFF10B981)
                              : Colors.amber)
                          .withValues(alpha: 0.16),
                      borderRadius: BorderRadius.circular(5),
                    ),
                    child: Text(
                      bin.isSigned ? 'Verified' : 'Unsigned',
                      style: TextStyle(
                        color: bin.isSigned
                            ? const Color(0xFF10B981)
                            : Colors.amber,
                        fontSize: 10.5,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                ],
              ],
            ),
          ),
          IconButton(
            onPressed: onClose,
            icon: const Icon(Icons.close, size: 18),
            tooltip: 'Close inspector',
          ),
        ],
      ),
    );
  }
}

class _DetailBody extends StatefulWidget {
  const _DetailBody({
    required this.controller,
    required this.detail,
  });

  final MonitorController controller;
  final BinaryDetail detail;

  @override
  State<_DetailBody> createState() => _DetailBodyState();
}

class _DetailBodyState extends State<_DetailBody> {
  bool _showAllInstances = false;
  OpenFilesResponse? _files;
  bool _filesLoading = false;
  String? _filesError;

  @override
  void initState() {
    super.initState();
    _loadFiles();
  }

  @override
  void didUpdateWidget(covariant _DetailBody oldWidget) {
    super.didUpdateWidget(oldWidget);
    // The drawer keeps this State when another app is selected, so the files
    // of the previous app must be dropped and the new app's files fetched.
    if (oldWidget.detail.binary.id != widget.detail.binary.id) {
      _files = null;
      _showAllInstances = false;
      _loadFiles();
    }
  }

  Future<void> _loadFiles() async {
    final binaryId = widget.detail.binary.id;
    setState(() {
      _filesLoading = true;
      _filesError = null;
    });
    try {
      final res = await widget.controller.fetchOpenFiles(binaryId);
      // Ignore a late answer for an app that is no longer selected.
      if (!mounted || widget.detail.binary.id != binaryId) return;
      setState(() {
        _files = res;
        _filesLoading = false;
      });
    } catch (e) {
      if (!mounted || widget.detail.binary.id != binaryId) return;
      setState(() {
        _filesError = '$e';
        _filesLoading = false;
      });
    }
  }

  void _openFilesDialog() {
    showProcessFilesDialog(
      context,
      controller: widget.controller,
      binaryId: widget.detail.binary.id,
      binaryName: widget.detail.binary.name,
    );
  }

  Future<void> _openInExplorer(String path) async {
    if (path.isEmpty) return;
    try {
      await Process.start('explorer.exe', ['/select,', path]);
    } catch (_) {}
  }

  Future<void> _openVirusTotal(String sha256) async {
    if (sha256.isEmpty) return;
    try {
      await Process.start(
        'explorer.exe',
        ['https://www.virustotal.com/gui/file/$sha256'],
      );
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final bin = widget.detail.binary;
    final ctrl = widget.controller;

    final liveProcs = ctrl.liveProcesses
        .where((p) => p.binaryId == bin.id)
        .toList();
    final latestMetric = widget.detail.recentMetrics.isNotEmpty
        ? widget.detail.recentMetrics.first
        : null;

    // Live aggregated stats when running, otherwise last recorded metric
    double cpuPct = 0;
    double? gpuPct;
    int? gpuVramBytes;
    int memBytes = 0;
    int diskReadBps = 0;
    int diskWriteBps = 0;
    if (liveProcs.isNotEmpty) {
      for (final p in liveProcs) {
        cpuPct += p.cpuPct;
        memBytes += p.memBytes;
        diskReadBps += p.diskReadBps;
        diskWriteBps += p.diskWriteBps;
        if (p.gpuPct != null) {
          gpuPct = (gpuPct ?? 0) + p.gpuPct!;
        }
        if (p.gpuVramBytes != null) {
          gpuVramBytes = (gpuVramBytes ?? 0) + p.gpuVramBytes!;
        }
      }
    } else if (latestMetric != null) {
      cpuPct = latestMetric.cpuPct;
      gpuPct = latestMetric.gpuPct;
      gpuVramBytes = latestMetric.gpuVramBytes;
      memBytes = latestMetric.memBytes;
      diskReadBps = latestMetric.diskReadBps;
      diskWriteBps = latestMetric.diskWriteBps;
    }

    final isDisabled = ctrl.isBinaryDisabled(bin.path);
    final isNetBlocked = ctrl.isBinaryNetworkBlocked(bin.path);
    final prio = ctrl.pinnedPriorityFor(bin.path);

    return ListView(
      padding: const EdgeInsets.all(14),
      children: [
        // 4-Button Action Bar (AppControl style)
        Row(
          children: [
            Expanded(
              child: _ActionTileButton(
                icon: Icons.dangerous_outlined,
                label: 'Kill',
                accentColor: Colors.redAccent,
                active: false,
                onTap: () async {
                  final res = await ctrl.killBinary(bin.id);
                  if (context.mounted) {
                    AppActionMenu.showResultSnackBar(context, res);
                  }
                },
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: _ActionTileButton(
                icon: isDisabled
                    ? Icons.check_circle_outline
                    : Icons.block_outlined,
                label: isDisabled ? 'Enable' : 'Disable',
                accentColor:
                    isDisabled ? const Color(0xFF10B981) : Colors.redAccent,
                active: isDisabled,
                onTap: () async {
                  final res = await ctrl.setBinaryDisabled(bin.id, !isDisabled);
                  if (context.mounted) {
                    AppActionMenu.showResultSnackBar(context, res);
                  }
                },
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: _ActionTileButton(
                icon: isNetBlocked ? Icons.wifi : Icons.wifi_off_outlined,
                label: isNetBlocked ? 'Allow' : 'Block',
                accentColor: Colors.amber,
                active: isNetBlocked,
                onTap: () async {
                  final res = await ctrl.setBinaryNetworkBlocked(
                    bin.id,
                    !isNetBlocked,
                  );
                  if (context.mounted) {
                    AppActionMenu.showResultSnackBar(context, res);
                  }
                },
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: OcMenuButton<String>(
                tooltip: 'More actions',
                alignRight: true,
                minMenuWidth: 205,
                onSelected: (choice) async {
                  switch (choice) {
                    case 'priority':
                      final sel = await AppActionMenu.showPriorityDialog(
                        context,
                        bin.name,
                        prio ?? 'normal',
                      );
                      if (sel != null) {
                        final res = await ctrl.setBinaryPriority(bin.id, sel);
                        if (context.mounted) {
                          AppActionMenu.showResultSnackBar(context, res);
                        }
                      }
                    case 'folder':
                      await _openInExplorer(bin.path);
                    case 'vt':
                      if (bin.sha256 != null) {
                        await _openVirusTotal(bin.sha256!);
                      }
                    case 'files':
                      _openFilesDialog();
                    case 'events':
                      ctrl.openEventsForBinary(bin.id);
                  }
                },
                items: [
                  OcMenuItem(
                    value: 'priority',
                    icon: Icons.speed_outlined,
                    label: 'CPU Priority',
                    trailing: prio != null
                        ? Text(
                            prio,
                            style: TextStyle(
                              fontSize: 10.5,
                              color: theme.colorScheme.primary,
                              fontWeight: FontWeight.w600,
                            ),
                          )
                        : null,
                  ),
                  const OcMenuItem(
                    value: 'folder',
                    icon: Icons.folder_open_outlined,
                    label: 'Open File Location',
                  ),
                  if (bin.sha256 != null)
                    const OcMenuItem(
                      value: 'vt',
                      icon: Icons.security_outlined,
                      label: 'Check on VirusTotal',
                    ),
                  const OcMenuItem(
                    value: 'files',
                    icon: Icons.folder_copy_outlined,
                    label: 'View Accessed Files',
                  ),
                  const OcMenuItem(
                    value: 'events',
                    icon: Icons.fact_check_outlined,
                    label: 'View Events',
                    dividerBefore: true,
                  ),
                ],
                builder: (_, __, ___) => _ActionTileVisual(
                  icon: Icons.more_horiz,
                  label: 'More',
                  accentColor: theme.colorScheme.primary,
                  active: prio != null,
                ),
              ),
            ),
          ],
        ),
        const SizedBox(height: 14),

        // Hardware Usage Card (6-Tile Grid)
        _SectionCard(
          title: 'Hardware Usage',
          trailing: liveProcs.isNotEmpty
              ? const Text(
                  'Live',
                  style: TextStyle(
                    color: Color(0xFF10B981),
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                  ),
                )
              : null,
          child: Column(
            children: [
              Row(
                children: [
                  Expanded(
                    child: _UsageTile(
                      value: Formatters.pct(cpuPct),
                      label: 'CPU',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _UsageTile(
                      value: gpuPct != null ? Formatters.pct(gpuPct) : '0.0%',
                      label: 'GPU',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _UsageTile(
                      value: gpuVramBytes != null
                          ? Formatters.bytes(gpuVramBytes)
                          : '—',
                      label: 'VRAM',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _UsageTile(
                      value: Formatters.bytes(memBytes),
                      label: 'Mem',
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Row(
                children: [
                  Expanded(
                    child: _UsageTile(
                      value: Formatters.bps(diskReadBps + diskWriteBps),
                      label: 'Disk',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _UsageTile(
                      value: Formatters.bps(diskReadBps),
                      label: 'Disk Read',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _UsageTile(
                      value: Formatters.bps(diskWriteBps),
                      label: 'Disk Write',
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),

        // File Info Card (Aligned 2-Column Table)
        _SectionCard(
          title: 'File Info',
          trailing: InkWell(
            onTap: () => _openInExplorer(bin.path),
            child: Text(
              'Open Folder',
              style: TextStyle(
                color: theme.colorScheme.primary,
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          child: Column(
            children: [
              _KeyValRow(label: 'Name:', value: bin.name),
              if (bin.fileVersion != null)
                _KeyValRow(label: 'Version:', value: bin.fileVersion!),
              if (bin.fileSize != null)
                _KeyValRow(
                  label: 'Size:',
                  value: Formatters.bytes(bin.fileSize!),
                ),
              _KeyValRow(
                label: 'First seen:',
                value: Formatters.dateTimeMs(bin.firstSeenMs, full: true),
              ),
              _KeyValRow(
                label: 'Last seen:',
                value: Formatters.dateTimeMs(bin.lastSeenMs, full: true),
              ),
              if (bin.company != null)
                _KeyValRow(label: 'Company:', value: bin.company!),
              const Padding(
                padding: EdgeInsets.symmetric(vertical: 6),
                child: Divider(height: 1),
              ),
              _KeyValRow(
                label: 'Publisher:',
                value: bin.isSigned
                    ? (bin.signerCn ?? 'Verified Publisher')
                    : 'Unsigned',
                valueColor:
                    bin.isSigned ? const Color(0xFF10B981) : Colors.amber,
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),

        // Path & Hash Card
        _SectionCard(
          title: 'Path & Hash',
          trailing: bin.sha256 != null
              ? InkWell(
                  onTap: () => _openVirusTotal(bin.sha256!),
                  child: Text(
                    'VirusTotal',
                    style: TextStyle(
                      color: theme.colorScheme.primary,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                )
              : null,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _CopyableBlock(
                label: 'Path:',
                value: bin.path,
                valueColor: theme.colorScheme.primary,
                onTapValue: () => _openInExplorer(bin.path),
              ),
              if (bin.sha256 != null) ...[
                const SizedBox(height: 10),
                _CopyableBlock(
                  label: 'SHA-256:',
                  value: bin.sha256!.toUpperCase(),
                  mono: true,
                ),
              ],
            ],
          ),
        ),
        const SizedBox(height: 12),

        // Running Instances Card
        _SectionCard(
          title: '${liveProcs.length} Running Process${liveProcs.length == 1 ? '' : 'es'}',
          trailing: liveProcs.length > 1
              ? InkWell(
                  onTap: () =>
                      setState(() => _showAllInstances = !_showAllInstances),
                  child: Text(
                    _showAllInstances ? 'Collapse' : 'See All',
                    style: TextStyle(
                      color: theme.colorScheme.primary,
                      fontSize: 11.5,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                )
              : null,
          child: liveProcs.isEmpty
              ? Text(
                  'Not currently running',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                )
              : Column(
                  children: (_showAllInstances
                          ? liveProcs
                          : liveProcs.take(3))
                      .map(
                        (p) => Padding(
                          padding: const EdgeInsets.symmetric(vertical: 3),
                          child: Row(
                            children: [
                              Icon(
                                Icons.person_outline,
                                size: 15,
                                color: theme.colorScheme.onSurfaceVariant,
                              ),
                              const SizedBox(width: 8),
                              Expanded(
                                child: Text(
                                  'PID ${p.pid}${p.user != null ? ' · ${p.user}' : ''}',
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: theme.textTheme.bodySmall,
                                ),
                              ),
                              Text(
                                '${Formatters.pct(p.cpuPct)} · ${Formatters.bytes(p.memBytes)}',
                                style: theme.textTheme.labelSmall?.copyWith(
                                  color: theme.colorScheme.onSurfaceVariant,
                                ),
                              ),
                            ],
                          ),
                        ),
                      )
                      .toList(),
                ),
        ),
        const SizedBox(height: 12),

        // Accessed Files Card
        _SectionCard(
          title: 'Accessed Files',
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              InkWell(
                onTap: _filesLoading ? null : _loadFiles,
                child: Text(
                  'Refresh',
                  style: TextStyle(
                    color: theme.colorScheme.primary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              const SizedBox(width: 12),
              InkWell(
                onTap: _openFilesDialog,
                child: Text(
                  'Inspect All...',
                  style: TextStyle(
                    color: theme.colorScheme.primary,
                    fontSize: 11.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
          child: Builder(
            builder: (_) {
              final muted = theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              );
              final data = _files;
              if (_filesLoading && data == null) {
                return Text('Scanning open files...', style: muted);
              }
              if (_filesError != null && data == null) {
                return Text('Could not read open files', style: muted);
              }
              if (data == null) {
                return Text('No data', style: muted);
              }
              final top = filterOpenFiles(data.files).take(5).toList();
              final total = filterOpenFiles(data.files).length;
              return Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    liveProcs.isEmpty
                        ? 'Not currently running'
                        : '$total open file${total == 1 ? '' : 's'}',
                    style: theme.textTheme.bodySmall,
                  ),
                  ...top.map(
                    (f) => Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: Text(
                        f.path,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: muted,
                      ),
                    ),
                  ),
                  if (data.accessDeniedPids.isNotEmpty)
                    Padding(
                      padding: const EdgeInsets.only(top: 6),
                      child: Text(
                        data.isElevated
                            ? '${data.accessDeniedPids.length} protected process(es) skipped'
                            : '${data.accessDeniedPids.length} process(es) need Administrator rights',
                        style: muted,
                      ),
                    ),
                ],
              );
            },
          ),
        ),
        const SizedBox(height: 12),

        // Detected Activities Card
        _SectionCard(
          title: 'Detected Activities',
          trailing: InkWell(
            onTap: () => ctrl.openEventsForBinary(bin.id),
            child: Text(
              'See All',
              style: TextStyle(
                color: theme.colorScheme.primary,
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          child: widget.detail.recentEvents.isEmpty
              ? Text(
                  'No recorded events yet',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                )
              : Column(
                  children: widget.detail.recentEvents.take(8).map((ev) {
                    return Padding(
                      padding: const EdgeInsets.symmetric(vertical: 4),
                      child: Row(
                        children: [
                          Icon(
                            ev.severity == Severity.warning ||
                                    ev.severity == Severity.critical
                                ? Icons.warning_amber_rounded
                                : Icons.circle_notifications_outlined,
                            size: 15,
                            color: ev.severity == Severity.warning ||
                                    ev.severity == Severity.critical
                                ? Colors.amber
                                : theme.colorScheme.onSurfaceVariant,
                          ),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              ev.summary,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.bodySmall,
                            ),
                          ),
                          const SizedBox(width: 8),
                          Text(
                            Formatters.timeMs(ev.tsMs),
                            style: theme.textTheme.labelSmall?.copyWith(
                              color: theme.colorScheme.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    );
                  }).toList(),
                ),
        ),
      ],
    );
  }
}

class _ActionTileButton extends StatelessWidget {
  const _ActionTileButton({
    required this.icon,
    required this.label,
    required this.accentColor,
    required this.active,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final Color accentColor;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onTap,
      child: _ActionTileVisual(
        icon: icon,
        label: label,
        accentColor: accentColor,
        active: active,
      ),
    );
  }
}

class _ActionTileVisual extends StatelessWidget {
  const _ActionTileVisual({
    required this.icon,
    required this.label,
    required this.accentColor,
    required this.active,
  });

  final IconData icon;
  final String label;
  final Color accentColor;
  final bool active;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 10),
      decoration: BoxDecoration(
        color: active
            ? accentColor.withValues(alpha: 0.16)
            : (isDark
                ? const Color(0xFF171E2E)
                : theme.colorScheme.surfaceContainerHighest),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(
          color: active
              ? accentColor.withValues(alpha: 0.6)
              : (theme.dividerTheme.color ?? Colors.white12),
        ),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(
            icon,
            size: 18,
            color: active ? accentColor : theme.colorScheme.onSurface,
          ),
          const SizedBox(height: 4),
          Text(
            label,
            style: theme.textTheme.labelSmall?.copyWith(
              fontWeight: FontWeight.w600,
              color: active ? accentColor : theme.colorScheme.onSurface,
            ),
          ),
        ],
      ),
    );
  }
}

class _SectionCard extends StatelessWidget {
  const _SectionCard({
    required this.title,
    this.trailing,
    required this.child,
  });

  final String title;
  final Widget? trailing;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: isDark
            ? const Color(0xFF141A26)
            : theme.colorScheme.surfaceContainerLow,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(
          color: theme.dividerTheme.color ?? Colors.white12,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(
                child: Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.labelLarge?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              if (trailing != null) ...[
                const SizedBox(width: 8),
                trailing!,
              ],
            ],
          ),
          const SizedBox(height: 10),
          child,
        ],
      ),
    );
  }
}

class _UsageTile extends StatelessWidget {
  const _UsageTile({required this.value, required this.label});

  final String value;
  final String label;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 10),
      decoration: BoxDecoration(
        color: isDark
            ? const Color(0xFF1B2333)
            : theme.colorScheme.surfaceContainerHighest,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Column(
        children: [
          Text(
            value,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.labelLarge?.copyWith(
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 2),
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.labelSmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
              fontSize: 10.5,
            ),
          ),
        ],
      ),
    );
  }
}

class _KeyValRow extends StatelessWidget {
  const _KeyValRow({
    required this.label,
    required this.value,
    this.valueColor,
  });

  final String label;
  final String value;
  final Color? valueColor;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 3.5),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 92,
            child: Text(
              label,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          Expanded(
            child: Text(
              value,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall?.copyWith(
                fontWeight: FontWeight.w600,
                color: valueColor,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _CopyableBlock extends StatelessWidget {
  const _CopyableBlock({
    required this.label,
    required this.value,
    this.mono = false,
    this.valueColor,
    this.onTapValue,
  });

  final String label;
  final String value;
  final bool mono;
  final Color? valueColor;
  final VoidCallback? onTapValue;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                label,
                style: theme.textTheme.labelSmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
              const SizedBox(height: 3),
              GestureDetector(
                onTap: onTapValue,
                child: SelectableText(
                  value,
                  style: theme.textTheme.bodySmall?.copyWith(
                    fontFamily: mono ? 'Consolas' : null,
                    color: valueColor,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              ),
            ],
          ),
        ),
        IconButton(
          icon: const Icon(Icons.copy_all_outlined, size: 16),
          tooltip: 'Copy',
          visualDensity: VisualDensity.compact,
          onPressed: () {
            Clipboard.setData(ClipboardData(text: value));
            ScaffoldMessenger.of(context)
              ..hideCurrentSnackBar()
              ..showSnackBar(
                const SnackBar(
                  content: Text('Copied to clipboard'),
                  behavior: SnackBarBehavior.floating,
                  duration: Duration(seconds: 2),
                ),
              );
          },
        ),
      ],
    );
  }
}
