import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import 'oc_dropdown.dart';

/// Settings card: opt-in switch, retention and "clear" for persisted file access history.
class FileHistoryCard extends StatefulWidget {
  const FileHistoryCard({super.key, required this.controller});

  final MonitorController controller;

  @override
  State<FileHistoryCard> createState() => _FileHistoryCardState();
}

class _FileHistoryCardState extends State<FileHistoryCard> {
  static const _retentionChoices = [1, 7, 30, 90, 365];

  FileHistoryStatus? _status;
  String? _error;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  Future<void> _refresh() async {
    try {
      final s = await widget.controller.fetchFileHistoryStatus();
      if (!mounted) return;
      setState(() {
        _status = s;
        _error = null;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = '$e');
    }
  }

  Future<void> _apply({bool? enabled, int? retentionDays}) async {
    // The backend replaces the whole config, so a second change started before the first
    // response arrives would send stale values (e.g. re-enabling a just-disabled recorder).
    if (_busy) return;
    final current = _status ?? const FileHistoryStatus();
    setState(() => _busy = true);
    try {
      final s = await widget.controller.setFileHistory(
        enabled: enabled ?? current.enabled,
        retentionDays: retentionDays ?? current.retentionDays,
      );
      if (!mounted) return;
      setState(() {
        _status = s;
        _error = null;
        _busy = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = '$e';
        _busy = false;
      });
    }
  }

  Future<void> _confirmClear() async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Clear file access history?'),
        content: const Text(
          'This permanently deletes every recorded file access entry. '
          'It cannot be undone.',
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Clear history'),
          ),
        ],
      ),
    );
    if (ok != true) return;
    try {
      await widget.controller.clearFileHistory();
      await _refresh();
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = '$e');
    }
  }

  String _statusLine(FileHistoryStatus s) {
    if (!s.enabled) return 'Off. Nothing is being recorded.';
    if (s.requiresElevation) {
      return 'On, but the service is not running as Administrator, so nothing '
          'is captured yet.';
    }
    if (s.active) return 'Recording. ${s.rowCount} entries stored.';
    return 'Starting… ${s.rowCount} entries stored.';
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final status = _status;
    final muted = theme.colorScheme.onSurfaceVariant;

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(18),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    'File Access History',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
                Switch(
                  value: status?.enabled ?? false,
                  onChanged: (status == null || _busy)
                      ? null
                      : (v) => _apply(enabled: v),
                ),
              ],
            ),
            const SizedBox(height: 4),
            Text(
              'Keeps a local log of which apps read, write, create, delete and '
              'rename which files, so you can look back at what an app touched '
              'earlier. Off by default. Requires the service to run as '
              'Administrator and adds some background overhead. Stored only on '
              'this PC in events.db.',
              style: theme.textTheme.bodySmall?.copyWith(color: muted),
            ),
            if (status != null) ...[
              const SizedBox(height: 12),
              Text(_statusLine(status), style: theme.textTheme.bodyMedium),
              const SizedBox(height: 12),
              Wrap(
                spacing: 10,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  OcDropdown<int>(
                    icon: Icons.event_available_outlined,
                    label: 'Keep ${status.retentionDays} day(s)',
                    tooltip: 'Retention',
                    items: [
                      for (final d in _retentionChoices)
                        OcMenuItem<int>(
                          value: d,
                          label: '$d day(s)',
                          selected: status.retentionDays == d,
                        ),
                    ],
                    onSelected: (d) {
                      if (!_busy) _apply(retentionDays: d);
                    },
                  ),
                  OutlinedButton.icon(
                    onPressed: status.rowCount == 0 ? null : _confirmClear,
                    icon: const Icon(Icons.delete_outline, size: 16),
                    label: const Text('Clear history'),
                  ),
                ],
              ),
            ],
            if (_error != null) ...[
              const SizedBox(height: 8),
              Text(
                _error!,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.error,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
