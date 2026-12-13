import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../services/api_client.dart';
import '../state/monitor_controller.dart';
import '../utils/formatters.dart';
import '../widgets/app_icon.dart';
import '../widgets/app_inspector_drawer.dart';

enum _AppsFilter { all, running, unsigned }

class AppsScreen extends StatefulWidget {
  const AppsScreen({
    super.key,
    required this.api,
    required this.controller,
  });

  final OpenControlApiClient api;
  final MonitorController controller;

  @override
  State<AppsScreen> createState() => _AppsScreenState();
}

class _AppsScreenState extends State<AppsScreen> {
  List<BinaryInfo> _binaries = [];
  bool _loading = true;
  String? _error;
  String _search = '';
  _AppsFilter _filter = _AppsFilter.all;
  bool _groupByPublisher = false;

  @override
  void initState() {
    super.initState();
    _loadBinaries();
  }

  Future<void> _loadBinaries() async {
    setState(() {
      _loading = true;
      _error = null;
    });
    try {
      final list = await widget.api.listBinaries(
        search: _search.isEmpty ? null : _search,
        unsignedOnly: _filter == _AppsFilter.unsigned,
      );
      if (!mounted) return;
      setState(() {
        _binaries = list;
        _loading = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _error = e.toString();
        _loading = false;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final ctrl = widget.controller;
        final runningIds =
            ctrl.liveProcesses.map((p) => p.binaryId).toSet();

        final filtered = _binaries.where((b) {
          if (_filter == _AppsFilter.running && !runningIds.contains(b.id)) {
            return false;
          }
          if (_filter == _AppsFilter.unsigned && b.isSigned) {
            return false;
          }
          if (_search.isNotEmpty) {
            final q = _search.toLowerCase();
            return b.name.toLowerCase().contains(q) ||
                b.path.toLowerCase().contains(q) ||
                b.publisherLabel.toLowerCase().contains(q);
          }
          return true;
        }).toList();

        final isNarrow = MediaQuery.sizeOf(context).width < 1150;
        final hasDrawer = ctrl.selectedBinaryId != null;

        final mainContent = Padding(
          padding: const EdgeInsets.all(20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      'Tracked Applications & Binaries',
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: Theme.of(context)
                          .textTheme
                          .headlineSmall
                          ?.copyWith(fontWeight: FontWeight.w700),
                    ),
                  ),
                  const SizedBox(width: 12),
                  FilterChip(
                    label: const Text('Group by Publisher'),
                    selected: _groupByPublisher,
                    onSelected: (v) => setState(() => _groupByPublisher = v),
                  ),
                  const SizedBox(width: 8),
                  IconButton(
                    onPressed: _loadBinaries,
                    icon: const Icon(Icons.refresh),
                    tooltip: 'Refresh binaries',
                  ),
                ],
              ),
              const SizedBox(height: 12),
              Row(
                children: [
                  SegmentedButton<_AppsFilter>(
                    segments: const [
                      ButtonSegment(
                        value: _AppsFilter.all,
                        label: Text('All'),
                      ),
                      ButtonSegment(
                        value: _AppsFilter.running,
                        label: Text('Running'),
                      ),
                      ButtonSegment(
                        value: _AppsFilter.unsigned,
                        label: Text('Unsigned'),
                      ),
                    ],
                    selected: {_filter},
                    onSelectionChanged: (s) {
                      setState(() => _filter = s.first);
                    },
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: TextField(
                      decoration: const InputDecoration(
                        hintText:
                            'Search by app name, executable path, or publisher...',
                        prefixIcon: Icon(Icons.search, size: 18),
                      ),
                      onChanged: (v) => setState(() => _search = v.trim()),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              Expanded(
                child: Card(
                  child: _loading
                      ? const Center(child: CircularProgressIndicator())
                      : _error != null
                          ? Center(
                              child: Text(
                                'Failed to load binaries: $_error',
                                style: TextStyle(
                                  color: Theme.of(context).colorScheme.error,
                                ),
                              ),
                            )
                          : filtered.isEmpty
                              ? const Center(
                                  child: Text('No matching binaries found'),
                                )
                              : _groupByPublisher
                                  ? _GroupedBinaryList(
                                      binaries: filtered,
                                      runningIds: runningIds,
                                      selectedId: ctrl.selectedBinaryId,
                                      onSelect: ctrl.selectBinary,
                                    )
                                  : _FlatBinaryList(
                                      binaries: filtered,
                                      runningIds: runningIds,
                                      selectedId: ctrl.selectedBinaryId,
                                      onSelect: ctrl.selectBinary,
                                    ),
                ),
              ),
            ],
          ),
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

class _FlatBinaryList extends StatelessWidget {
  const _FlatBinaryList({
    required this.binaries,
    required this.runningIds,
    required this.selectedId,
    required this.onSelect,
  });

  final List<BinaryInfo> binaries;
  final Set<int> runningIds;
  final int? selectedId;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    return ListView.separated(
      itemCount: binaries.length,
      separatorBuilder: (_, __) => const Divider(height: 1),
      itemBuilder: (context, index) {
        final bin = binaries[index];
        return _BinaryTile(
          binary: bin,
          isRunning: runningIds.contains(bin.id),
          isSelected: bin.id == selectedId,
          onTap: () => onSelect(bin.id),
        );
      },
    );
  }
}

class _GroupedBinaryList extends StatelessWidget {
  const _GroupedBinaryList({
    required this.binaries,
    required this.runningIds,
    required this.selectedId,
    required this.onSelect,
  });

  final List<BinaryInfo> binaries;
  final Set<int> runningIds;
  final int? selectedId;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final grouped = <String, List<BinaryInfo>>{};
    for (final b in binaries) {
      grouped.putIfAbsent(b.publisherLabel, () => []).add(b);
    }
    final publishers = grouped.keys.toList()..sort();

    return ListView.builder(
      itemCount: publishers.length,
      itemBuilder: (context, idx) {
        final pub = publishers[idx];
        final items = grouped[pub]!;
        return ExpansionTile(
          initiallyExpanded: idx < 3,
          title: Text(
            '$pub (${items.length})',
            style: const TextStyle(fontWeight: FontWeight.w600),
          ),
          children: items
              .map(
                (b) => _BinaryTile(
                  binary: b,
                  isRunning: runningIds.contains(b.id),
                  isSelected: b.id == selectedId,
                  onTap: () => onSelect(b.id),
                ),
              )
              .toList(),
        );
      },
    );
  }
}

class _BinaryTile extends StatelessWidget {
  const _BinaryTile({
    required this.binary,
    required this.isRunning,
    required this.isSelected,
    required this.onTap,
  });

  final BinaryInfo binary;
  final bool isRunning;
  final bool isSelected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return ListTile(
      selected: isSelected,
      onTap: onTap,
      leading: AppIcon(
        binaryId: binary.id,
        size: 24,
        isSigned: binary.isSigned,
      ),
      title: Row(
        children: [
          Flexible(
            child: Text(
              binary.name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(fontWeight: FontWeight.w600),
            ),
          ),
          if (isRunning) ...[
            const SizedBox(width: 8),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
              decoration: BoxDecoration(
                color: Formatters.withOpacityCompat(
                  const Color(0xFF10B981),
                  0.16,
                ),
                borderRadius: BorderRadius.circular(6),
              ),
              child: const Text(
                'RUNNING',
                style: TextStyle(
                  fontSize: 10,
                  fontWeight: FontWeight.w700,
                  color: Color(0xFF10B981),
                ),
              ),
            ),
          ],
        ],
      ),
      subtitle: Text(
        '${binary.publisherLabel} · ${binary.path}',
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: theme.textTheme.bodySmall,
      ),
      trailing: Text(
        'Last seen ${Formatters.dateTimeMs(binary.lastSeenMs)}',
        style: theme.textTheme.labelSmall?.copyWith(
          color: theme.colorScheme.onSurfaceVariant,
        ),
      ),
    );
  }
}
