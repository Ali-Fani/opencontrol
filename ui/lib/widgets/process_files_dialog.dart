import 'dart:async';
import 'dart:io';

import 'package:material_ui/material_ui.dart';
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

/// Which slice of the recorded file history the History tab shows.
enum HistoryScope { now, moment, hour, day, week, all }

/// The history is recorded in event-time buckets this long (matches the service).
const historyBucketSecs = 1;

/// The service excludes itself from recording, so its history is always empty.
bool isOpenControlService(String processName) =>
    processName.toLowerCase() == 'opencontrol-service.exe';

/// How often the "Now" scope reloads by itself (the service saves every ~10 s).
const historyRefreshInterval = Duration(seconds: 10);

/// Most files one History query asks for; a result this long was probably cut off.
const historyQueryLimit = 1000;

/// How far back the "Now" scope looks. The recorder saves what it captured every ~10 s,
/// so the very latest seconds appear after the next save.
const historyNowWindowMs = 2 * 60 * 1000;

/// `[fromMs, toMs]` to query for [scope].
///
/// [momentMs] is the timeline moment the user selected (`null` while live) and
/// [momentWindowSecs] the width the app uses around it. The service records activity in
/// event-time buckets and returns every bucket overlapping the window, so the window is exactly
/// the selected moment (no allowance for when rows were saved).
({int fromMs, int toMs}) historyWindowFor(
  HistoryScope scope, {
  required int nowMs,
  int? momentMs,
  int momentWindowSecs = 10,
}) {
  const hour = 60 * 60 * 1000;
  switch (scope) {
    case HistoryScope.now:
      return (fromMs: nowMs - historyNowWindowMs, toMs: nowMs);
    case HistoryScope.moment:
      final at = momentMs ?? nowMs;
      final half = momentWindowSecs * 500;
      return (fromMs: at - half, toMs: at + half);
    case HistoryScope.hour:
      return (fromMs: nowMs - hour, toMs: nowMs);
    case HistoryScope.day:
      return (fromMs: nowMs - 24 * hour, toMs: nowMs);
    case HistoryScope.week:
      return (fromMs: nowMs - 7 * 24 * hour, toMs: nowMs);
    case HistoryScope.all:
      return (fromMs: 0, toMs: nowMs);
  }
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
  int _tab = 0;

  @override
  void initState() {
    super.initState();
    _pid = widget.initialPid;
    // Open handles only exist "now"; for a selected past moment the recorded history is the
    // only source that can answer, so start there.
    if (_momentSelected) _tab = 2;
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

  bool get _momentSelected =>
      !widget.controller.isLive && widget.controller.selectedTimestampMs != null;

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
              SegmentedButton<int>(
                showSelectedIcon: false,
                segments: const [
                  ButtonSegment<int>(
                    value: 0,
                    icon: Icon(Icons.folder_open_outlined, size: 16),
                    label: Text('Open Files'),
                  ),
                  ButtonSegment<int>(
                    value: 1,
                    icon: Icon(Icons.bolt_outlined, size: 16),
                    label: Text('Live Activity'),
                  ),
                  ButtonSegment<int>(
                    value: 2,
                    icon: Icon(Icons.history, size: 16),
                    label: Text('History'),
                  ),
                ],
                selected: {_tab},
                onSelectionChanged: (s) => setState(() => _tab = s.first),
              ),
              const SizedBox(height: 10),
              if (_tab == 2)
                Expanded(
                  child: _HistoryPane(
                    key: ValueKey('history-${widget.binaryId}'),
                    controller: widget.controller,
                    binaryId: widget.binaryId,
                    processName: widget.binaryName,
                  ),
                )
              else if (_tab == 1)
                Expanded(
                  child: _LiveActivityPane(
                    key: ValueKey('live-${widget.binaryId}-$_pid'),
                    controller: widget.controller,
                    binaryId: widget.binaryId,
                    pid: _pid,
                  ),
                )
              else ...[
              if (_momentSelected) ...[
                const _Notice(
                  icon: Icons.info_outline,
                  text: 'Open Files always shows what is open right now. '
                      'Use the History tab for the selected moment.',
                ),
                const SizedBox(height: 10),
              ],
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

String _fmtBytes(int v) => v <= 0 ? '—' : Formatters.bytes(v);

/// Live ETW file activity. Capture runs only while this pane is open: it is stopped on dispose.
class _LiveActivityPane extends StatefulWidget {
  const _LiveActivityPane({
    super.key,
    required this.controller,
    required this.binaryId,
    required this.pid,
  });

  final MonitorController controller;
  final int binaryId;
  final int? pid;

  @override
  State<_LiveActivityPane> createState() => _LiveActivityPaneState();
}

class _LiveActivityPaneState extends State<_LiveActivityPane> {
  FileTraceSnapshot? _snap;
  String? _error;
  bool _busy = false;
  Timer? _timer;

  bool get _running => _snap?.active ?? false;

  Future<void> _start() async {
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final s = await widget.controller.startFileTrace(
        widget.binaryId,
        pid: widget.pid,
      );
      if (!mounted) return;
      setState(() {
        _snap = s;
        _busy = false;
      });
      _timer?.cancel();
      if (s.active) {
        _timer = Timer.periodic(const Duration(seconds: 1), (_) => _poll());
      }
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = '$e';
        _busy = false;
      });
    }
  }

  Future<void> _poll() async {
    try {
      final s = await widget.controller.pollFileTrace();
      if (!mounted) return;
      setState(() => _snap = s);
      if (!s.active) _timer?.cancel();
    } catch (_) {}
  }

  Future<void> _stop() async {
    _timer?.cancel();
    try {
      await widget.controller.stopFileTrace();
    } catch (_) {}
    if (!mounted) return;
    setState(() => _snap = const FileTraceSnapshot());
  }

  @override
  void dispose() {
    _timer?.cancel();
    if (_running) {
      // Fire and forget: the service also auto-stops an unpolled trace after 60 s.
      widget.controller.stopFileTrace().catchError((_) => const FileTraceSnapshot());
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final snap = _snap;
    final entries = snap?.entries ?? const <FileActivityEntry>[];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            FilledButton.icon(
              onPressed: _busy ? null : (_running ? _stop : _start),
              icon: Icon(_running ? Icons.stop : Icons.play_arrow, size: 18),
              label: Text(_running ? 'Stop Live Capture' : 'Start Live Capture'),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Text(
                _running
                    ? 'Capturing ${snap!.targetPids.length} process(es) · ${entries.length} file(s)'
                    : 'Captures create/read/write/delete/rename while open.',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
              ),
            ),
          ],
        ),
        if (snap != null && snap.requiresElevation) ...[
          const SizedBox(height: 10),
          const _Notice(
            icon: Icons.shield_outlined,
            text: 'Live capture needs the OpenControl service to run as Administrator.',
          ),
        ],
        if (_error != null) ...[
          const SizedBox(height: 10),
          _Notice(icon: Icons.error_outline, text: 'Capture failed: $_error'),
        ],
        if (snap != null && (snap.droppedEvents > 0 || snap.unresolvedEvents > 0)) ...[
          const SizedBox(height: 10),
          _Notice(
            icon: Icons.info_outline,
            text: '${snap.droppedEvents} dropped (entry cap) · '
                '${snap.unresolvedEvents} on files opened before capture began',
          ),
        ],
        const SizedBox(height: 10),
        Expanded(
          child: entries.isEmpty
              ? Center(
                  child: Text(
                    _running ? 'Waiting for file activity…' : 'Capture is stopped.',
                    style: theme.textTheme.bodyMedium?.copyWith(
                      color: scheme.onSurfaceVariant,
                    ),
                  ),
                )
              : ListView.separated(
                  itemCount: entries.length,
                  separatorBuilder: (_, __) =>
                      Divider(height: 1, color: theme.dividerTheme.color),
                  itemBuilder: (_, i) {
                    final e = entries[i];
                    return Padding(
                      padding: const EdgeInsets.symmetric(vertical: 6),
                      child: Row(
                        children: [
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  e.path,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: theme.textTheme.bodyMedium,
                                ),
                                Text(
                                  'PID ${e.pid} · read ${_fmtBytes(e.readBytes)} · '
                                  'wrote ${_fmtBytes(e.writeBytes)} · ${e.eventCount} events',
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
                          ...e.ops.map((o) => _Badge(o.toUpperCase())),
                        ],
                      ),
                    );
                  },
                ),
        ),
      ],
    );
  }
}

/// Persisted file access of one app (opt-in recording; see Settings → Rules & Data).
class _HistoryPane extends StatefulWidget {
  const _HistoryPane({
    super.key,
    required this.controller,
    required this.binaryId,
    required this.processName,
  });

  final MonitorController controller;
  final int binaryId;
  final String processName;

  @override
  State<_HistoryPane> createState() => _HistoryPaneState();
}

class _HistoryPaneState extends State<_HistoryPane> {
  FileHistoryStatus? _status;
  List<FileHistoryEntry> _entries = const [];
  String? _error;
  bool _loading = true;
  late HistoryScope _scope;
  String _query = '';
  Timer? _debounce;
  Timer? _refresh;
  int _requestId = 0;
  /// Loads that have started and not finished, whether or not they show a spinner.
  int _pending = 0;

  bool get _momentSelected =>
      !widget.controller.isLive && widget.controller.selectedTimestampMs != null;

  /// The scopes on offer; "Selected moment" only exists while one is selected.
  List<HistoryScope> get _scopes => [
        HistoryScope.now,
        if (_momentSelected) HistoryScope.moment,
        HistoryScope.hour,
        HistoryScope.day,
        HistoryScope.week,
        HistoryScope.all,
      ];

  String _scopeLabel(HistoryScope s) {
    switch (s) {
      case HistoryScope.now:
        return 'Now (last 2 min)';
      case HistoryScope.moment:
        final ts = widget.controller.selectedTimestampMs;
        return ts == null
            ? 'Selected moment'
            : 'Selected moment (${Formatters.timeMs(ts)})';
      case HistoryScope.hour:
        return 'Last hour';
      case HistoryScope.day:
        return 'Last 24 hours';
      case HistoryScope.week:
        return 'Last 7 days';
      case HistoryScope.all:
        return 'All time';
    }
  }

  @override
  void initState() {
    super.initState();
    // Follow the app: the selected timeline moment if there is one, otherwise the present.
    _scope = _momentSelected ? HistoryScope.moment : HistoryScope.now;
    _load();
    // The present keeps moving: reload quietly while the "Now" scope is showing.
    _refresh = Timer.periodic(historyRefreshInterval, (_) {
      if (_scope == HistoryScope.now && _pending == 0) _load(silent: true);
    });
  }

  @override
  void dispose() {
    _debounce?.cancel();
    _refresh?.cancel();
    super.dispose();
  }

  Future<void> _load({bool silent = false}) async {
    final request = ++_requestId;
    _pending++;
    if (!silent) {
      setState(() {
        _loading = true;
        _error = null;
      });
    }
    try {
      final window = historyWindowFor(
        _scope,
        nowMs: DateTime.now().millisecondsSinceEpoch,
        momentMs: widget.controller.selectedTimestampMs,
        momentWindowSecs: widget.controller.momentWindowSecs,
      );
      final status = await widget.controller.fetchFileHistoryStatus();
      final entries = await widget.controller.fetchFileHistory(
        binaryId: widget.binaryId,
        fromMs: window.fromMs,
        toMs: window.toMs,
        query: _query,
        limit: historyQueryLimit,
      );
      if (!mounted || request != _requestId) return;
      setState(() {
        _status = status;
        _entries = entries;
        _error = null;
        _loading = false;
      });
    } catch (e) {
      if (!mounted || request != _requestId) return;
      // A failed background refresh keeps what is on screen instead of replacing it with an error.
      if (silent) return;
      setState(() {
        _error = '$e';
        _loading = false;
      });
    } finally {
      _pending--;
    }
  }

  Future<void> _enable() async {
    final current = _status;
    try {
      final status = await widget.controller.setFileHistory(
        enabled: true,
        retentionDays: current?.retentionDays ?? 7,
      );
      if (!mounted) return;
      setState(() => _status = status);
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = '$e');
    }
  }

  Future<void> _reveal(FileHistoryEntry f) async {
    try {
      await Process.start('explorer.exe', ['/select,', f.path]);
    } catch (_) {}
  }

  String _bytesLabel(int read, int write) {
    final parts = <String>[
      if (read > 0) 'read ${Formatters.bytes(read)}',
      if (write > 0) 'wrote ${Formatters.bytes(write)}',
    ];
    return parts.join(' · ');
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final status = _status;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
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
                onChanged: (v) {
                  _query = v;
                  _debounce?.cancel();
                  _debounce = Timer(const Duration(milliseconds: 300), _load);
                },
              ),
            ),
            OcDropdown<HistoryScope>(
              icon: Icons.schedule,
              label: _scopeLabel(_scope),
              tooltip: 'Time range',
              items: [
                for (final s in _scopes)
                  OcMenuItem<HistoryScope>(
                    value: s,
                    label: _scopeLabel(s),
                    selected: _scope == s,
                  ),
              ],
              onSelected: (v) {
                setState(() => _scope = v);
                _load();
              },
            ),
            IconButton(
              tooltip: 'Refresh',
              onPressed: _loading ? null : _load,
              icon: const Icon(Icons.refresh),
            ),
          ],
        ),
        if (status != null && !status.enabled) ...[
          const SizedBox(height: 10),
          Row(
            children: [
              const Expanded(
                child: _Notice(
                  icon: Icons.history_toggle_off,
                  text: 'File access recording is off. Turn it on to keep a history '
                      'of which files this app reads and writes (needs Administrator).',
                ),
              ),
              const SizedBox(width: 10),
              FilledButton(
                onPressed: _enable,
                child: const Text('Enable recording'),
              ),
            ],
          ),
        ] else if (status != null && status.requiresElevation) ...[
          const SizedBox(height: 10),
          const _Notice(
            icon: Icons.shield_outlined,
            text: 'Recording is on, but the OpenControl service is not running as '
                'Administrator, so nothing is being captured. Restart it elevated.',
          ),
        ] else if (status != null && status.active) ...[
          const SizedBox(height: 10),
          _Notice(
            icon: Icons.fiber_manual_record,
            text: 'Recording. History is kept for ${status.retentionDays} day(s).',
          ),
        ],
        const SizedBox(height: 10),
        Expanded(child: _buildBody(theme, scheme)),
        const SizedBox(height: 8),
        Text(
          _entries.length >= historyQueryLimit
              ? 'Showing the first $historyQueryLimit files · narrow the time range or search to see more'
              : '${_entries.length} file(s) · grouped in $historyBucketSecs-second steps',
          style: theme.textTheme.bodySmall?.copyWith(
            color: scheme.onSurfaceVariant,
          ),
        ),
      ],
    );
  }

  Widget _buildBody(ThemeData theme, ColorScheme scheme) {
    if (_loading && _entries.isEmpty) {
      return const Center(child: CircularProgressIndicator());
    }
    if (_error != null) {
      return Center(
        child: Text(
          'Could not load file history: $_error',
          textAlign: TextAlign.center,
          style: theme.textTheme.bodyMedium?.copyWith(color: scheme.error),
        ),
      );
    }
    if (_entries.isEmpty) {
      return Center(
        child: Text(
          isOpenControlService(widget.processName)
              ? "OpenControl's own service is never recorded (its database "
                  'writes would otherwise fill its own history). Pick another '
                  'app to see its file activity.'
              : 'No recorded file access in this period.',
          textAlign: TextAlign.center,
          style: theme.textTheme.bodyMedium?.copyWith(
            color: scheme.onSurfaceVariant,
          ),
        ),
      );
    }
    return ListView.separated(
      itemCount: _entries.length,
      separatorBuilder: (_, __) =>
          Divider(height: 1, color: theme.dividerTheme.color),
      itemBuilder: (_, i) {
        final f = _entries[i];
        final bytes = _bytesLabel(f.readBytes, f.writeBytes);
        return Padding(
          padding: const EdgeInsets.symmetric(vertical: 6),
          child: Row(
            children: [
              Icon(
                Icons.insert_drive_file_outlined,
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
                      'Last ${Formatters.dateTimeMs(f.lastSeenMs)}'
                      '${bytes.isEmpty ? '' : ' · $bytes'}'
                      ' · ${f.eventCount} event(s)',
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
              if (f.ops.contains('create')) const _Badge('NEW'),
              if (f.ops.contains('read')) const _Badge('R'),
              if (f.ops.contains('write')) const _Badge('W'),
              if (f.ops.contains('delete')) const _Badge('DEL'),
              if (f.ops.contains('rename')) const _Badge('REN'),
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
