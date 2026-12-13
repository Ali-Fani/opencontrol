import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../utils/formatters.dart';
import 'oc_dropdown.dart';

/// Opens the "Accessed Files" dialog for [binaryId], optionally pre-filtered to [initialPid].
Future<void> showProcessFilesDialog(
  BuildContext context, {
  required MonitorController controller,
  required int binaryId,
  required String binaryName,
  int? initialPid,
}) {
  return showDialog<void>(
    context: context,
    builder: (_) => ProcessFilesDialog(
      controller: controller,
      binaryId: binaryId,
      binaryName: binaryName,
      initialPid: initialPid,
    ),
  );
}

bool isWindowsSystemPath(String path) {
  final p = path.toLowerCase();
  return p.startsWith(r'c:\windows\') || p.startsWith(r'\\?\c:\windows\');
}

/// Applies the dialog's search and toggle filters. Exposed for unit tests.
List<OpenFileEntry> filterOpenFiles(
  List<OpenFileEntry> files, {
  String query = '',
  bool hideDirectories = true,
  bool hideSystem = true,
}) {
  final q = query.trim().toLowerCase();
  return files.where((f) {
    if (hideDirectories && f.isDirectory) return false;
    if (hideSystem && isWindowsSystemPath(f.path)) return false;
    if (q.isNotEmpty && !f.path.toLowerCase().contains(q)) return false;
    return true;
  }).toList();
}

class ProcessFilesDialog extends StatefulWidget {
  const ProcessFilesDialog({
    super.key,
    required this.controller,
    required this.binaryId,
    required this.binaryName,
    this.initialPid,
  });

  final MonitorController controller;
  final int binaryId;
  final String binaryName;
  final int? initialPid;

  @override
  State<ProcessFilesDialog> createState() => _ProcessFilesDialogState();
}

class _ProcessFilesDialogState extends State<ProcessFilesDialog> {
  OpenFilesResponse? _data;
  String? _error;
  bool _loading = false;
  int? _pid;
  String _query = '';
  bool _hideDirs = true;
  bool _hideSystem = true;

  @override
  void initState() {
    super.initState();
    _pid = widget.initialPid;
    _load();
  }

  Future<void> _load() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final res = await widget.controller.fetchOpenFiles(
        widget.binaryId,
        pid: _pid,
      );
      if (!mounted) return;
      setState(() {
        _data = res;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = '$e';
        _loading = false;
      });
    }
  }

  Future<void> _reveal(OpenFileEntry f) async {
    try {
      if (f.isDirectory) {
        await Process.start('explorer.exe', [f.path]);
      } else {
        await Process.start('explorer.exe', ['/select,', f.path]);
      }
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final pids = widget.controller.liveProcesses
        .where((p) => p.binaryId == widget.binaryId)
        .map((p) => p.pid)
        .toList()
      ..sort();
    final data = _data;
    final shown = data == null
        ? const <OpenFileEntry>[]
        : filterOpenFiles(
            data.files,
            query: _query,
            hideDirectories: _hideDirs,
            hideSystem: _hideSystem,
          );

    return Dialog(
      backgroundColor: scheme.surface,
      insetPadding: const EdgeInsets.all(24),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: BorderSide(color: theme.dividerTheme.color ?? scheme.outlineVariant),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 820, maxHeight: 640),
        child: Padding(
          padding: const EdgeInsets.all(18),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.folder_open_outlined, color: scheme.primary),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      'Accessed Files — ${widget.binaryName}',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                  IconButton(
                    tooltip: 'Refresh',
                    onPressed: _loading ? null : _load,
                    icon: const Icon(Icons.refresh),
                  ),
                  IconButton(
                    tooltip: 'Close',
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  SizedBox(
                    width: 260,
                    child: TextField(
                      decoration: const InputDecoration(
                        isDense: true,
                        prefixIcon: Icon(Icons.search, size: 18),
                        hintText: 'Search path',
                      ),
                      onChanged: (v) => setState(() => _query = v),
                    ),
                  ),
                  OcDropdown<int?>(
                    icon: Icons.memory_outlined,
                    label: _pid == null ? 'All processes' : 'PID $_pid',
                    tooltip: 'Filter by process',
                    items: [
                      OcMenuItem<int?>(
                        value: null,
                        label: 'All processes',
                        selected: _pid == null,
                      ),
                      ...pids.map(
                        (p) => OcMenuItem<int?>(
                          value: p,
                          label: 'PID $p',
                          selected: _pid == p,
                        ),
                      ),
                    ],
                    onSelected: (v) {
                      setState(() => _pid = v);
                      _load();
                    },
                  ),
                  FilterChip(
                    label: const Text('Hide folders'),
                    selected: _hideDirs,
                    onSelected: (v) => setState(() => _hideDirs = v),
                  ),
                  FilterChip(
                    label: const Text('Hide Windows files'),
                    selected: _hideSystem,
                    onSelected: (v) => setState(() => _hideSystem = v),
                  ),
                ],
              ),
              if (data != null && data.accessDeniedPids.isNotEmpty) ...[
                const SizedBox(height: 10),
                _Notice(
                  icon: Icons.shield_outlined,
                  text: data.isElevated
                      ? '${data.accessDeniedPids.length} protected process(es) cannot be inspected.'
                      : '${data.accessDeniedPids.length} process(es) need Administrator rights. '
                          'Run the OpenControl service elevated to inspect them.',
                ),
              ],
              if (data != null && data.truncated) ...[
                const SizedBox(height: 10),
                const _Notice(
                  icon: Icons.info_outline,
                  text: 'Result list was truncated. Use search or pick a single process.',
                ),
              ],
              const SizedBox(height: 10),
              Expanded(child: _buildBody(theme, shown)),
              const SizedBox(height: 8),
              Text(
                data == null
                    ? ''
                    : '${shown.length} of ${data.files.length} handle(s) shown · '
                        '${data.pidsInspected} process(es) inspected',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _buildBody(ThemeData theme, List<OpenFileEntry> shown) {
    final scheme = theme.colorScheme;
    if (_loading && _data == null) {
      return const Center(child: CircularProgressIndicator());
    }
    if (_error != null) {
      return Center(
        child: Text(
          'Could not load open files: $_error',
          textAlign: TextAlign.center,
          style: theme.textTheme.bodyMedium?.copyWith(color: scheme.error),
        ),
      );
    }
    if (shown.isEmpty) {
      return Center(
        child: Text(
          'No open files match the current filters.',
          style: theme.textTheme.bodyMedium?.copyWith(
            color: scheme.onSurfaceVariant,
          ),
        ),
      );
    }
    return ListView.separated(
      itemCount: shown.length,
      separatorBuilder: (_, __) => Divider(
        height: 1,
        color: theme.dividerTheme.color,
      ),
      itemBuilder: (_, i) {
        final f = shown[i];
        return Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Row(
            children: [
              Icon(
                f.isDirectory
                    ? Icons.folder_outlined
                    : Icons.insert_drive_file_outlined,
                size: 18,
                color: scheme.onSurfaceVariant,
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      f.path,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodyMedium,
                    ),
                    Text(
                      'PID ${f.pid}'
                      '${f.fileSize != null ? ' · ${Formatters.bytes(f.fileSize!)}' : ''}'
                      '${f.handleCount > 1 ? ' · ${f.handleCount} handles' : ''}',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: scheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 8),
              if (f.canRead) const _Badge('R'),
              if (f.canWrite) const _Badge('W'),
              if (f.canDelete) const _Badge('DEL'),
              IconButton(
                tooltip: 'Copy path',
                visualDensity: VisualDensity.compact,
                icon: const Icon(Icons.copy_outlined, size: 16),
                onPressed: () => Clipboard.setData(ClipboardData(text: f.path)),
              ),
              IconButton(
                tooltip: 'Open in Explorer',
                visualDensity: VisualDensity.compact,
                icon: const Icon(Icons.folder_open_outlined, size: 16),
                onPressed: () => _reveal(f),
              ),
            ],
          ),
        );
      },
    );
  }
}

class _Badge extends StatelessWidget {
  const _Badge(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Container(
      margin: const EdgeInsets.only(left: 4),
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
      decoration: BoxDecoration(
        color: scheme.primary.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(5),
      ),
      child: Text(
        text,
        style: TextStyle(
          fontSize: 10.5,
          fontWeight: FontWeight.w700,
          color: scheme.primary,
        ),
      ),
    );
  }
}

class _Notice extends StatelessWidget {
  const _Notice({required this.icon, required this.text});

  final IconData icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: theme.colorScheme.secondaryContainer.withValues(alpha: 0.5),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Row(
        children: [
          Icon(icon, size: 16, color: theme.colorScheme.onSecondaryContainer),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              text,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSecondaryContainer,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
