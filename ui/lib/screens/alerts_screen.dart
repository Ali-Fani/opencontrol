import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../widgets/oc_dropdown.dart';

class _AlertItemDef {
  const _AlertItemDef(this.key, this.label, this.icon);

  final String key;
  final String label;
  final IconData icon;
}

const List<_AlertItemDef> _allAlertDefs = [
  _AlertItemDef('hash_changed', 'App Updated', Icons.update_rounded),
  _AlertItemDef('camera_access', 'Camera Access', Icons.videocam_outlined),
  _AlertItemDef('mic_access', 'Mic Access', Icons.mic_none_rounded),
  _AlertItemDef('location_access', 'Location Tracking', Icons.location_on_outlined),
  _AlertItemDef('binary_first_seen', 'New App Launch', Icons.rocket_launch_outlined),
  _AlertItemDef('unsigned_launch', 'Unsigned App Launch', Icons.gpp_maybe_outlined),
  _AlertItemDef('hosts_file_changed', 'Hosts File Changes', Icons.dns_outlined),
  _AlertItemDef('new_startup_app', 'New Startup App', Icons.power_settings_new_rounded),
  _AlertItemDef('new_browser_extension', 'New Browser Extension', Icons.extension_outlined),
  _AlertItemDef('timeline_pin', 'Timeline Pin', Icons.push_pin_outlined),
];

class AlertsScreen extends StatelessWidget {
  const AlertsScreen({super.key, required this.controller});

  final MonitorController controller;

  Future<void> _showExclusionsDialog(BuildContext context) async {
    final textCtrl = TextEditingController();
    await showDialog<void>(
      context: context,
      builder: (ctx) => ListenableBuilder(
        listenable: controller,
        builder: (ctx, _) {
          final excluded = controller.alertConfig.excludedPaths;
          return AlertDialog(
            title: const Text('Alert Exclusions'),
            content: SizedBox(
              width: 440,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Trusted executable paths below will never trigger Desktop Alerts.',
                    style: Theme.of(ctx).textTheme.bodySmall?.copyWith(
                          color: Theme.of(ctx).colorScheme.onSurfaceVariant,
                        ),
                  ),
                  const SizedBox(height: 12),
                  Row(
                    children: [
                      Expanded(
                        child: TextField(
                          controller: textCtrl,
                          decoration: const InputDecoration(
                            hintText: r'C:\Path\To\App.exe',
                          ),
                          onSubmitted: (val) {
                            controller.addAlertExclusion(val);
                            textCtrl.clear();
                          },
                        ),
                      ),
                      const SizedBox(width: 8),
                      FilledButton(
                        onPressed: () {
                          controller.addAlertExclusion(textCtrl.text);
                          textCtrl.clear();
                        },
                        child: const Text('Add'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  if (excluded.isEmpty)
                    const Text('No exclusions configured.')
                  else
                    ConstrainedBox(
                      constraints: const BoxConstraints(maxHeight: 180),
                      child: ListView.builder(
                        shrinkWrap: true,
                        itemCount: excluded.length,
                        itemBuilder: (_, i) {
                          final p = excluded[i];
                          return ListTile(
                            dense: true,
                            contentPadding: EdgeInsets.zero,
                            title: Text(p, overflow: TextOverflow.ellipsis),
                            trailing: IconButton(
                              icon: const Icon(Icons.close, size: 16),
                              onPressed: () =>
                                  controller.removeAlertExclusion(p),
                            ),
                          );
                        },
                      ),
                    ),
                ],
              ),
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.of(ctx).pop(),
                child: const Text('Done'),
              ),
            ],
          );
        },
      ),
    );
    textCtrl.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final theme = Theme.of(context);
        final accent = theme.colorScheme.primary;
        final cfg = controller.alertConfig;

        final showAlerts = _allAlertDefs
            .where((d) => cfg.modeFor(d.key) == AlertMode.showAlert)
            .toList();
        final silentAlerts = _allAlertDefs
            .where((d) => cfg.modeFor(d.key) != AlertMode.showAlert)
            .toList();

        return ListView(
          padding: const EdgeInsets.all(24),
          children: [
            // Hero Header (AppControl style)
            Center(
              child: Column(
                children: [
                  Container(
                    width: 48,
                    height: 48,
                    decoration: BoxDecoration(
                      color: (cfg.enabled ? accent : Colors.grey)
                          .withValues(alpha: 0.14),
                      borderRadius: BorderRadius.circular(14),
                    ),
                    child: Icon(
                      cfg.enabled
                          ? Icons.notifications_active_rounded
                          : Icons.notifications_off_outlined,
                      color: cfg.enabled ? accent : theme.colorScheme.onSurfaceVariant,
                      size: 26,
                    ),
                  ),
                  const SizedBox(height: 10),
                  InkWell(
                    borderRadius: BorderRadius.circular(20),
                    onTap: () => controller.setAlertsEnabled(!cfg.enabled),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 12,
                        vertical: 4,
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text(
                            cfg.enabled
                                ? 'Desktop Alerts ON'
                                : 'Desktop Alerts OFF',
                            style: theme.textTheme.titleMedium?.copyWith(
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(width: 6),
                          Switch(
                            value: cfg.enabled,
                            onChanged: controller.setAlertsEnabled,
                          ),
                        ],
                      ),
                    ),
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'Choose which events trigger Desktop Alerts. Drag or click chips between the groups below.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(height: 20),

            Card(
              child: Padding(
                padding: const EdgeInsets.all(18),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      alignment: WrapAlignment.spaceBetween,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            Text(
                              'Alerts',
                              style: theme.textTheme.titleSmall?.copyWith(
                                fontWeight: FontWeight.w700,
                              ),
                            ),
                            const SizedBox(width: 8),
                            FilterChip(
                              avatar: const Icon(
                                Icons.do_not_disturb_on_outlined,
                                size: 15,
                              ),
                              label: const Text('Do Not Disturb'),
                              selected: cfg.doNotDisturb,
                              onSelected: controller.setDoNotDisturb,
                              visualDensity: VisualDensity.compact,
                            ),
                            if (controller.isSnoozed)
                              InputChip(
                                avatar: const Icon(
                                  Icons.snooze_outlined,
                                  size: 15,
                                  color: Colors.amber,
                                ),
                                label: Text(
                                  'Snoozed (${controller.dndRemainingLabel} left)',
                                ),
                                onDeleted: controller.cancelSnooze,
                                visualDensity: VisualDensity.compact,
                              )
                            else
                              OcDropdown<Duration>(
                                icon: Icons.snooze_outlined,
                                label: 'Snooze',
                                tooltip: 'Snooze desktop alerts',
                                minMenuWidth: 175,
                                items: const [
                                  OcMenuItem(
                                    value: Duration(minutes: 15),
                                    label: 'Snooze 15 minutes',
                                    icon: Icons.timer_outlined,
                                  ),
                                  OcMenuItem(
                                    value: Duration(minutes: 30),
                                    label: 'Snooze 30 minutes',
                                    icon: Icons.timer_outlined,
                                  ),
                                  OcMenuItem(
                                    value: Duration(hours: 1),
                                    label: 'Snooze 1 hour',
                                    icon: Icons.timer_outlined,
                                  ),
                                ],
                                onSelected: controller.snoozeAlerts,
                              ),
                          ],
                        ),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          crossAxisAlignment: WrapCrossAlignment.center,
                          children: [
                            OutlinedButton.icon(
                              onPressed: controller.emitTestAlert,
                              icon: const Icon(Icons.play_arrow_rounded, size: 16),
                              label: const Text('Test Alert'),
                              style: OutlinedButton.styleFrom(
                                visualDensity: VisualDensity.compact,
                              ),
                            ),
                            TextButton.icon(
                              onPressed: controller.resetAlertDefaults,
                              icon: const Icon(Icons.refresh, size: 16),
                              label: const Text('Reset to Defaults'),
                            ),
                          ],
                        ),
                      ],
                    ),
                    const SizedBox(height: 16),

                    // Bucket 1: Show Alerts
                    _AlertBucket(
                      title: 'Show Alerts',
                      icon: Icons.notifications_none_rounded,
                      trailing: TextButton(
                        onPressed: () => _showExclusionsDialog(context),
                        child: Text(
                          cfg.excludedPaths.isEmpty
                              ? 'Alert Exclusions >'
                              : 'Alert Exclusions (${cfg.excludedPaths.length}) >',
                        ),
                      ),
                      items: showAlerts,
                      config: cfg,
                      targetMode: AlertMode.showAlert,
                      onModeChanged: controller.setAlertMode,
                    ),
                    const SizedBox(height: 14),

                    // Bucket 2: Don't Show Alerts
                    _AlertBucket(
                      title: "Don't Show Alerts",
                      icon: Icons.notifications_off_outlined,
                      items: silentAlerts,
                      config: cfg,
                      targetMode: AlertMode.logOnly,
                      onModeChanged: controller.setAlertMode,
                    ),
                  ],
                ),
              ),
            ),
          ],
        );
      },
    );
  }
}

class _AlertBucket extends StatefulWidget {
  const _AlertBucket({
    required this.title,
    required this.icon,
    this.trailing,
    required this.items,
    required this.config,
    required this.targetMode,
    required this.onModeChanged,
  });

  final String title;
  final IconData icon;
  final Widget? trailing;
  final List<_AlertItemDef> items;
  final AlertConfig config;
  final AlertMode targetMode;
  final Future<void> Function(String key, AlertMode mode) onModeChanged;

  @override
  State<_AlertBucket> createState() => _AlertBucketState();
}

class _AlertBucketState extends State<_AlertBucket> {
  bool _dragOver = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = theme.colorScheme.primary;

    return DragTarget<String>(
      onWillAcceptWithDetails: (details) {
        if (!_dragOver) setState(() => _dragOver = true);
        return true;
      },
      onLeave: (_) => setState(() => _dragOver = false),
      onAcceptWithDetails: (details) {
        setState(() => _dragOver = false);
        widget.onModeChanged(details.data, widget.targetMode);
      },
      builder: (context, _, __) {
        return AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          padding: const EdgeInsets.all(14),
          decoration: BoxDecoration(
            color: _dragOver
                ? accent.withValues(alpha: 0.08)
                : theme.scaffoldBackgroundColor.withValues(alpha: 0.55),
            borderRadius: BorderRadius.circular(10),
            border: Border.all(
              color: _dragOver
                  ? accent
                  : (theme.dividerTheme.color ?? Colors.white12),
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Icon(
                    widget.icon,
                    size: 16,
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                  const SizedBox(width: 8),
                  Flexible(
                    child: Text(
                      widget.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelLarge?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  const Spacer(),
                  if (widget.trailing != null) widget.trailing!,
                ],
              ),
              const SizedBox(height: 12),
              if (widget.items.isEmpty)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  child: Text(
                    'Drag an alert chip here',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                )
              else
                Wrap(
                  spacing: 10,
                  runSpacing: 10,
                  children: widget.items.map((def) {
                    final mode = widget.config.modeFor(def.key);
                    final chip = _AlertChip(
                      def: def,
                      mode: mode,
                      onModeSelected: (m) => widget.onModeChanged(def.key, m),
                    );
                    return Draggable<String>(
                      data: def.key,
                      feedback: Material(
                        color: Colors.transparent,
                        child: Opacity(opacity: 0.9, child: chip),
                      ),
                      childWhenDragging: Opacity(opacity: 0.35, child: chip),
                      child: chip,
                    );
                  }).toList(),
                ),
            ],
          ),
        );
      },
    );
  }
}

class _AlertChip extends StatelessWidget {
  const _AlertChip({
    required this.def,
    required this.mode,
    required this.onModeSelected,
  });

  final _AlertItemDef def;
  final AlertMode mode;
  final ValueChanged<AlertMode> onModeSelected;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDisabled = mode == AlertMode.disabled;
    final isShow = mode == AlertMode.showAlert;
    final accent = theme.colorScheme.primary;

    return OcMenuButton<AlertMode>(
      tooltip: 'Configure ${def.label}',
      minMenuWidth: 185,
      onSelected: onModeSelected,
      items: [
        for (final m in AlertMode.values)
          OcMenuItem<AlertMode>(
            value: m,
            label: m.label,
            selected: mode == m,
          ),
      ],
      builder: (context, isOpen, isHovered) => AnimatedContainer(
        duration: const Duration(milliseconds: 80),
        padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 7),
        decoration: BoxDecoration(
          color: isShow
              ? accent.withValues(alpha: isHovered || isOpen ? 0.22 : 0.14)
              : (isHovered || isOpen
                  ? theme.colorScheme.onSurface.withValues(alpha: 0.08)
                  : theme.cardTheme.color),
          borderRadius: BorderRadius.circular(18),
          border: Border.all(
            color: isOpen
                ? accent
                : (isShow
                    ? accent.withValues(alpha: 0.45)
                    : (theme.dividerTheme.color ?? Colors.white12)),
          ),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              def.icon,
              size: 15,
              color: isDisabled
                  ? theme.colorScheme.onSurfaceVariant.withValues(alpha: 0.45)
                  : (isShow ? accent : theme.colorScheme.onSurfaceVariant),
            ),
            const SizedBox(width: 7),
            Text(
              def.label,
              style: theme.textTheme.labelMedium?.copyWith(
                color: isDisabled
                    ? theme.colorScheme.onSurfaceVariant.withValues(alpha: 0.5)
                    : theme.colorScheme.onSurface,
                decoration: isDisabled ? TextDecoration.lineThrough : null,
                fontWeight: FontWeight.w500,
              ),
            ),
            const SizedBox(width: 4),
            Icon(
              isOpen
                  ? Icons.keyboard_arrow_up_rounded
                  : Icons.keyboard_arrow_down_rounded,
              size: 15,
              color: isOpen ? accent : theme.colorScheme.onSurfaceVariant,
            ),
          ],
        ),
      ),
    );
  }
}
