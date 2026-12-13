import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../utils/formatters.dart';
import 'app_icon.dart';
import 'oc_dropdown.dart';

class AlertToastOverlay extends StatefulWidget {
  const AlertToastOverlay({
    super.key,
    required this.controller,
    required this.onSeeDetails,
  });

  final MonitorController controller;
  final ValueChanged<SecurityEvent> onSeeDetails;

  @override
  State<AlertToastOverlay> createState() => _AlertToastOverlayState();
}

class _AlertToastOverlayState extends State<AlertToastOverlay> {
  final List<SecurityEvent> _active = [];
  StreamSubscription<SecurityEvent>? _sub;

  @override
  void initState() {
    super.initState();
    _sub = widget.controller.alertToasts.listen((ev) {
      if (!mounted) return;
      setState(() {
        _active.insert(0, ev);
        if (_active.length > 3) {
          _active.removeLast();
        }
      });
    });
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  void _dismiss(SecurityEvent ev) {
    if (!mounted) return;
    setState(() => _active.remove(ev));
  }

  void _dismissAll() {
    if (!mounted) return;
    setState(() => _active.clear());
  }

  @override
  Widget build(BuildContext context) {
    if (_active.isEmpty) return const SizedBox.shrink();

    return Positioned(
      right: 18,
      bottom: 18,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        mainAxisSize: MainAxisSize.min,
        children: _active
            .map(
              (ev) => _AlertToastCard(
                key: ObjectKey(ev),
                event: ev,
                controller: widget.controller,
                onDismiss: () => _dismiss(ev),
                onDismissAll: _dismissAll,
                onSeeDetails: () {
                  _dismiss(ev);
                  widget.onSeeDetails(ev);
                },
              ),
            )
            .toList(),
      ),
    );
  }
}

class _AlertToastCard extends StatefulWidget {
  const _AlertToastCard({
    super.key,
    required this.event,
    required this.controller,
    required this.onDismiss,
    required this.onDismissAll,
    required this.onSeeDetails,
  });

  final SecurityEvent event;
  final MonitorController controller;
  final VoidCallback onDismiss;
  final VoidCallback onDismissAll;
  final VoidCallback onSeeDetails;

  @override
  State<_AlertToastCard> createState() => _AlertToastCardState();
}

class _AlertToastCardState extends State<_AlertToastCard> {
  Timer? _dismissTimer;
  bool _hovered = false;
  bool _menuOpen = false;

  @override
  void initState() {
    super.initState();
    _scheduleDismiss(const Duration(seconds: 8));
  }

  @override
  void dispose() {
    _dismissTimer?.cancel();
    super.dispose();
  }

  void _scheduleDismiss(Duration delay) {
    _dismissTimer?.cancel();
    _dismissTimer = Timer(delay, () {
      if (!mounted || _hovered || _menuOpen) return;
      widget.onDismiss();
    });
  }

  void _pauseTimer() {
    _dismissTimer?.cancel();
    _dismissTimer = null;
  }

  void _resumeTimerIfIdle() {
    if (!_hovered && !_menuOpen) {
      _scheduleDismiss(const Duration(seconds: 3));
    }
  }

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
      _ => Icons.notifications_active_outlined,
    };
  }

  String _basename(String path) {
    final normalized = path.replaceAll('/', '\\');
    final idx = normalized.lastIndexOf('\\');
    return idx >= 0 && idx + 1 < normalized.length
        ? normalized.substring(idx + 1)
        : normalized;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = theme.colorScheme.primary;
    final ev = widget.event;
    final details = ev.parsedDetails ?? const <String, dynamic>{};

    final Color severityColor = switch (ev.severity) {
      Severity.critical => Colors.redAccent,
      Severity.warning => Colors.amber,
      Severity.notice || Severity.info => accent,
    };

    RunningProcess? matchedProc;
    if (ev.binaryId != null && ev.binaryId! > 0) {
      for (final p in widget.controller.liveProcesses) {
        if (p.binaryId == ev.binaryId) {
          matchedProc = p;
          break;
        }
      }
    }

    final rawPath = (details['path']?.toString().trim().isNotEmpty ?? false)
        ? details['path'].toString().trim()
        : (matchedProc?.path ?? '');
    final targetLine = rawPath.isNotEmpty
        ? rawPath
        : (details['host']?.toString() ??
            details['extension']?.toString() ??
            details['key']?.toString() ??
            '');

    final appName = (details['app_name']?.toString().trim().isNotEmpty ?? false)
        ? details['app_name'].toString().trim()
        : (matchedProc?.displayName?.trim().isNotEmpty ?? false)
            ? matchedProc!.displayName!.trim()
            : (matchedProc?.name ??
                (rawPath.isNotEmpty ? _basename(rawPath) : ''));

    final publisher = details['publisher']?.toString().trim().isNotEmpty == true
        ? details['publisher'].toString().trim()
        : (matchedProc?.signerCn?.trim().isNotEmpty == true
            ? matchedProc!.signerCn!.trim()
            : '');

    final bool? signedFlag = details['signed'] is bool
        ? details['signed'] as bool
        : matchedProc?.isSigned;
    final bool isUnsigned = signedFlag == false;
    final int? pid = ev.pid ?? matchedProc?.pid;
    final bool canKill = ev.binaryId != null &&
        ev.binaryId! > 0 &&
        matchedProc != null;
    final bool hasMetadata = appName.isNotEmpty ||
        pid != null ||
        publisher.isNotEmpty ||
        isUnsigned ||
        targetLine.isNotEmpty;

    return MouseRegion(
      onEnter: (_) {
        _hovered = true;
        _pauseTimer();
      },
      onExit: (_) {
        _hovered = false;
        _resumeTimerIfIdle();
      },
      child: Container(
        width: 384,
        margin: const EdgeInsets.only(top: 10),
        decoration: BoxDecoration(
          color: theme.cardTheme.color,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: severityColor.withValues(alpha: 0.45),
          ),
          boxShadow: [
            BoxShadow(
              color: Colors.black.withValues(alpha: 0.42),
              blurRadius: 18,
              offset: const Offset(0, 6),
            ),
          ],
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(11),
          child: IntrinsicHeight(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Container(width: 3.5, color: severityColor),
                Expanded(
                  child: Padding(
                    padding: const EdgeInsets.fromLTRB(12, 11, 12, 9),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        // Header row
                        Row(
                          children: [
                            Container(
                              width: 24,
                              height: 24,
                              decoration: BoxDecoration(
                                color: severityColor.withValues(alpha: 0.14),
                                borderRadius: BorderRadius.circular(6),
                              ),
                              alignment: Alignment.center,
                              child: Icon(
                                _iconForEvent(ev.eventType),
                                size: 14,
                                color: severityColor,
                              ),
                            ),
                            const SizedBox(width: 8),
                            Expanded(
                              child: Row(
                                children: [
                                  Flexible(
                                    child: Text(
                                      ev.eventType.displayName,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: theme.textTheme.labelLarge?.copyWith(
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
                                      borderRadius: BorderRadius.circular(6),
                                    ),
                                    child: Text(
                                      ev.severity.displayName,
                                      style: TextStyle(
                                        color: severityColor,
                                        fontSize: 9.5,
                                        fontWeight: FontWeight.w700,
                                      ),
                                    ),
                                  ),
                                ],
                              ),
                            ),
                            const SizedBox(width: 6),
                            Text(
                              Formatters.timeMs(ev.tsMs),
                              style: theme.textTheme.labelSmall?.copyWith(
                                color: theme.colorScheme.onSurfaceVariant,
                                fontSize: 10.5,
                              ),
                            ),
                            const SizedBox(width: 4),
                            InkWell(
                              borderRadius: BorderRadius.circular(4),
                              onTap: widget.onDismiss,
                              child: Padding(
                                padding: const EdgeInsets.all(2),
                                child: Icon(
                                  Icons.close,
                                  size: 14,
                                  color: theme.colorScheme.onSurfaceVariant,
                                ),
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 6),
                        // Summary
                        Text(
                          ev.summary,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: theme.textTheme.bodySmall?.copyWith(
                            height: 1.3,
                          ),
                        ),
                        // Details Box
                        if (hasMetadata) ...[
                          const SizedBox(height: 8),
                          Container(
                            width: double.infinity,
                            padding: const EdgeInsets.symmetric(
                              horizontal: 9,
                              vertical: 7,
                            ),
                            decoration: BoxDecoration(
                              color: theme.scaffoldBackgroundColor
                                  .withValues(alpha: 0.55),
                              borderRadius: BorderRadius.circular(8),
                              border: Border.all(
                                color: theme.dividerTheme.color ??
                                    Colors.white12,
                              ),
                            ),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              mainAxisSize: MainAxisSize.min,
                              children: [
                                if (appName.isNotEmpty ||
                                    pid != null ||
                                    publisher.isNotEmpty ||
                                    isUnsigned)
                                  Wrap(
                                    spacing: 6,
                                    runSpacing: 4,
                                    crossAxisAlignment:
                                        WrapCrossAlignment.center,
                                    children: [
                                      if (ev.binaryId != null &&
                                          ev.binaryId! > 0)
                                        AppIcon(
                                          binaryId: ev.binaryId,
                                          size: 14,
                                          isSigned: !isUnsigned,
                                        ),
                                      if (appName.isNotEmpty)
                                        Text(
                                          appName,
                                          style: theme.textTheme.labelSmall
                                              ?.copyWith(
                                            fontWeight: FontWeight.w700,
                                          ),
                                        ),
                                      if (pid != null)
                                        Container(
                                          padding: const EdgeInsets.symmetric(
                                            horizontal: 5,
                                            vertical: 1,
                                          ),
                                          decoration: BoxDecoration(
                                            color: theme.colorScheme.onSurface
                                                .withValues(alpha: 0.08),
                                            borderRadius:
                                                BorderRadius.circular(4),
                                          ),
                                          child: Text(
                                            'PID $pid',
                                            style: TextStyle(
                                              fontFamily: 'Consolas',
                                              fontSize: 10,
                                              color: theme.colorScheme
                                                  .onSurfaceVariant,
                                            ),
                                          ),
                                        ),
                                      if (isUnsigned)
                                        Container(
                                          padding: const EdgeInsets.symmetric(
                                            horizontal: 5,
                                            vertical: 1,
                                          ),
                                          decoration: BoxDecoration(
                                            color: Colors.amber
                                                .withValues(alpha: 0.16),
                                            borderRadius:
                                                BorderRadius.circular(4),
                                          ),
                                          child: const Text(
                                            'Unsigned',
                                            style: TextStyle(
                                              fontSize: 10,
                                              fontWeight: FontWeight.w700,
                                              color: Colors.amber,
                                            ),
                                          ),
                                        )
                                      else if (publisher.isNotEmpty)
                                        Text(
                                          '· $publisher',
                                          style: theme.textTheme.labelSmall
                                              ?.copyWith(
                                            color: theme
                                                .colorScheme.onSurfaceVariant,
                                            fontSize: 10.5,
                                          ),
                                        ),
                                    ],
                                  ),
                                if (targetLine.isNotEmpty) ...[
                                  if (appName.isNotEmpty ||
                                      pid != null ||
                                      publisher.isNotEmpty ||
                                      isUnsigned)
                                    const SizedBox(height: 4),
                                  Tooltip(
                                    message: targetLine,
                                    child: Text(
                                      targetLine,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: TextStyle(
                                        fontFamily: 'Consolas',
                                        fontSize: 10.5,
                                        color: theme
                                            .colorScheme.onSurfaceVariant,
                                      ),
                                    ),
                                  ),
                                ],
                              ],
                            ),
                          ),
                        ],
                        const SizedBox(height: 8),
                        const Divider(height: 1),
                        const SizedBox(height: 6),
                        // Action Bar
                        Row(
                          children: [
                            _ToastActionButton(
                              label: 'See Details',
                              color: accent,
                              onTap: widget.onSeeDetails,
                            ),
                            const SizedBox(width: 6),
                            OcMenuButton<String>(
                              tooltip: 'Pause alerts temporarily',
                              preferUpward: true,
                              minMenuWidth: 215,
                              onOpenChanged: (open) {
                                _menuOpen = open;
                                if (open) {
                                  _pauseTimer();
                                } else {
                                  _resumeTimerIfIdle();
                                }
                              },
                              onSelected: (val) {
                                switch (val) {
                                  case '15m':
                                    widget.controller.snoozeAlerts(
                                      const Duration(minutes: 15),
                                    );
                                    widget.onDismissAll();
                                  case '30m':
                                    widget.controller.snoozeAlerts(
                                      const Duration(minutes: 30),
                                    );
                                    widget.onDismissAll();
                                  case '60m':
                                    widget.controller.snoozeAlerts(
                                      const Duration(hours: 1),
                                    );
                                    widget.onDismissAll();
                                  case 'dnd':
                                    widget.controller.setDoNotDisturb(true);
                                    widget.onDismissAll();
                                }
                              },
                              items: const [
                                OcMenuItem(
                                  value: '15m',
                                  label: 'Snooze 15 minutes',
                                  icon: Icons.timer_outlined,
                                ),
                                OcMenuItem(
                                  value: '30m',
                                  label: 'Snooze 30 minutes',
                                  icon: Icons.timer_outlined,
                                ),
                                OcMenuItem(
                                  value: '60m',
                                  label: 'Snooze 1 hour',
                                  icon: Icons.timer_outlined,
                                ),
                                OcMenuItem(
                                  value: 'dnd',
                                  label: 'Do Not Disturb (until off)',
                                  icon: Icons.do_not_disturb_on_outlined,
                                  dividerBefore: true,
                                ),
                              ],
                              builder: (context, isOpen, isHovered) => Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 8,
                                  vertical: 4,
                                ),
                                decoration: BoxDecoration(
                                  color: theme.colorScheme.onSurface.withValues(
                                    alpha: isHovered || isOpen ? 0.11 : 0.06,
                                  ),
                                  borderRadius: BorderRadius.circular(6),
                                ),
                                child: Row(
                                  mainAxisSize: MainAxisSize.min,
                                  children: [
                                    Icon(
                                      Icons.snooze_outlined,
                                      size: 13,
                                      color: isOpen
                                          ? accent
                                          : theme.colorScheme.onSurfaceVariant,
                                    ),
                                    const SizedBox(width: 4),
                                    Text(
                                      'Snooze',
                                      style: TextStyle(
                                        fontSize: 11.5,
                                        fontWeight: FontWeight.w600,
                                        color: theme.colorScheme.onSurface,
                                      ),
                                    ),
                                    const SizedBox(width: 2),
                                    Icon(
                                      isOpen
                                          ? Icons.keyboard_arrow_up_rounded
                                          : Icons.keyboard_arrow_down_rounded,
                                      size: 14,
                                      color: isOpen
                                          ? accent
                                          : theme.colorScheme.onSurfaceVariant,
                                    ),
                                  ],
                                ),
                              ),
                            ),
                            if (rawPath.isNotEmpty) ...[
                              const SizedBox(width: 6),
                              _ToastActionButton(
                                label: 'Exclude',
                                color: theme.colorScheme.onSurfaceVariant,
                                onTap: () {
                                  widget.controller.addAlertExclusion(rawPath);
                                  widget.onDismiss();
                                },
                              ),
                            ],
                            const Spacer(),
                            if (canKill)
                              _ToastActionButton(
                                label: 'Kill',
                                color: Colors.redAccent,
                                filled: true,
                                onTap: () {
                                  widget.controller.killBinary(ev.binaryId!);
                                  widget.onDismiss();
                                },
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _ToastActionButton extends StatelessWidget {
  const _ToastActionButton({
    required this.label,
    required this.color,
    required this.onTap,
    this.filled = false,
  });

  final String label;
  final Color color;
  final VoidCallback onTap;
  final bool filled;

  @override
  Widget build(BuildContext context) {
    return InkWell(
      borderRadius: BorderRadius.circular(6),
      onTap: onTap,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        decoration: BoxDecoration(
          color: filled ? color.withValues(alpha: 0.14) : Colors.transparent,
          borderRadius: BorderRadius.circular(6),
        ),
        child: Text(
          label,
          style: TextStyle(
            color: color,
            fontSize: 11.5,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
  }
}
