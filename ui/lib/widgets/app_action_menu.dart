import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';

enum _AppMenuAction {
  kill,
  toggleDisable,
  toggleNetwork,
  cpuPriority,
  events,
  details,
}

class AppActionMenu extends StatefulWidget {
  const AppActionMenu({
    super.key,
    required this.binaryId,
    required this.appLabel,
    required this.binaryPath,
    required this.controller,
    this.instanceCount = 1,
  });

  final int binaryId;
  final String appLabel;
  final String binaryPath;
  final MonitorController controller;
  final int instanceCount;

  static void showResultSnackBar(
    BuildContext context,
    ControlActionResult res,
  ) {
    if (!context.mounted) return;
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text(res.message),
          backgroundColor: res.ok
              ? const Color(0xFF1E293B)
              : (res.elevationRequired
                  ? Colors.amber.shade900
                  : Colors.red.shade900),
          behavior: SnackBarBehavior.floating,
          duration: const Duration(seconds: 3),
        ),
      );
  }

  static Future<String?> showPriorityDialog(
    BuildContext context,
    String appLabel,
    String current,
  ) {
    const priorities = [
      ('idle', 'Idle (Lowest)'),
      ('below_normal', 'Below Normal'),
      ('normal', 'Normal (Default)'),
      ('above_normal', 'Above Normal'),
      ('high', 'High'),
      ('realtime', 'Realtime (Caution)'),
    ];

    return showDialog<String>(
      context: context,
      builder: (ctx) => SimpleDialog(
        title: Text('CPU Priority — $appLabel'),
        children: priorities.map((p) {
          final isSelected = p.$1 == current;
          return SimpleDialogOption(
            onPressed: () => Navigator.of(ctx).pop(p.$1),
            child: Row(
              children: [
                Icon(
                  isSelected
                      ? Icons.radio_button_checked
                      : Icons.radio_button_off,
                  size: 18,
                  color: isSelected
                      ? Theme.of(ctx).colorScheme.primary
                      : Theme.of(ctx).colorScheme.onSurfaceVariant,
                ),
                const SizedBox(width: 10),
                Text(
                  p.$2,
                  style: TextStyle(
                    fontWeight:
                        isSelected ? FontWeight.w600 : FontWeight.normal,
                  ),
                ),
              ],
            ),
          );
        }).toList(),
      ),
    );
  }

  @override
  State<AppActionMenu> createState() => _AppActionMenuState();
}

class _AppActionMenuState extends State<AppActionMenu> {
  bool _hovered = false;
  bool _menuOpen = false;

  Future<void> _handleAction(
    BuildContext rootContext,
    _AppMenuAction action,
  ) async {
    final isDisabled = widget.controller.isBinaryDisabled(widget.binaryPath);
    final isNetBlocked =
        widget.controller.isBinaryNetworkBlocked(widget.binaryPath);

    switch (action) {
      case _AppMenuAction.kill:
        final res = await widget.controller.killBinary(widget.binaryId);
        if (rootContext.mounted) {
          AppActionMenu.showResultSnackBar(rootContext, res);
        }
      case _AppMenuAction.toggleDisable:
        final res = await widget.controller
            .setBinaryDisabled(widget.binaryId, !isDisabled);
        if (rootContext.mounted) {
          AppActionMenu.showResultSnackBar(rootContext, res);
        }
      case _AppMenuAction.toggleNetwork:
        final res = await widget.controller
            .setBinaryNetworkBlocked(widget.binaryId, !isNetBlocked);
        if (rootContext.mounted) {
          AppActionMenu.showResultSnackBar(rootContext, res);
        }
      case _AppMenuAction.cpuPriority:
        final selected = await AppActionMenu.showPriorityDialog(
          rootContext,
          widget.appLabel,
          widget.controller.pinnedPriorityFor(widget.binaryPath) ?? 'normal',
        );
        if (selected != null) {
          final res = await widget.controller
              .setBinaryPriority(widget.binaryId, selected);
          if (rootContext.mounted) {
            AppActionMenu.showResultSnackBar(rootContext, res);
          }
        }
      case _AppMenuAction.events:
        widget.controller.openEventsForBinary(widget.binaryId);
      case _AppMenuAction.details:
        await widget.controller.selectBinary(widget.binaryId);
    }
  }

  Future<void> _openPopover() async {
    final renderBox = context.findRenderObject() as RenderBox?;
    if (renderBox == null) return;
    final offset = renderBox.localToGlobal(Offset.zero);
    final triggerSize = renderBox.size;
    final screenSize = MediaQuery.of(context).size;

    const menuWidth = 216.0;
    const menuEstHeight = 236.0;
    final openUpward =
        offset.dy + triggerSize.height + menuEstHeight + 12 > screenSize.height;
    final left = offset.dx
        .clamp(8.0, math.max(8.0, screenSize.width - menuWidth - 8))
        .toDouble();
    final top = openUpward
        ? math.max(8.0, offset.dy - menuEstHeight - 4)
        : offset.dy + triggerSize.height + 4;

    setState(() => _menuOpen = true);
    final isDisabled = widget.controller.isBinaryDisabled(widget.binaryPath);
    final isNetBlocked =
        widget.controller.isBinaryNetworkBlocked(widget.binaryPath);
    final prio = widget.controller.pinnedPriorityFor(widget.binaryPath);

    final selected = await showGeneralDialog<_AppMenuAction>(
      context: context,
      barrierDismissible: true,
      barrierLabel: 'Dismiss',
      barrierColor: Colors.transparent,
      transitionDuration: const Duration(milliseconds: 80),
      pageBuilder: (dialogCtx, _, __) {
        final theme = Theme.of(dialogCtx);
        final isDark = theme.brightness == Brightness.dark;
        return Stack(
          children: [
            Positioned(
              left: left,
              top: top,
              child: Material(
                color: Colors.transparent,
                child: Container(
                  width: menuWidth,
                  padding: const EdgeInsets.all(5),
                  decoration: BoxDecoration(
                    color: isDark ? const Color(0xFF181F2E) : theme.cardColor,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(
                      color: isDark
                          ? Colors.white.withValues(alpha: 0.1)
                          : Colors.black.withValues(alpha: 0.1),
                    ),
                    boxShadow: [
                      BoxShadow(
                        color: Colors.black.withValues(alpha: 0.35),
                        blurRadius: 16,
                        offset: const Offset(0, 6),
                      ),
                    ],
                  ),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      _MenuRow(
                        icon: Icons.dangerous_outlined,
                        iconColor: Colors.redAccent,
                        label: widget.instanceCount > 1
                            ? 'Kill (×${widget.instanceCount})'
                            : 'Kill',
                        onTap: () =>
                            Navigator.of(dialogCtx).pop(_AppMenuAction.kill),
                      ),
                      _MenuRow(
                        icon: isDisabled
                            ? Icons.check_circle_outline
                            : Icons.block_outlined,
                        iconColor: isDisabled ? const Color(0xFF10B981) : null,
                        label: isDisabled ? 'Re-enable' : 'Disable',
                        onTap: () => Navigator.of(dialogCtx)
                            .pop(_AppMenuAction.toggleDisable),
                      ),
                      _MenuRow(
                        icon: isNetBlocked
                            ? Icons.wifi
                            : Icons.wifi_off_outlined,
                        iconColor: isNetBlocked ? Colors.amber : null,
                        label: isNetBlocked ? 'Allow Network' : 'Block Network',
                        onTap: () => Navigator.of(dialogCtx)
                            .pop(_AppMenuAction.toggleNetwork),
                      ),
                      _MenuRow(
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
                        onTap: () => Navigator.of(dialogCtx)
                            .pop(_AppMenuAction.cpuPriority),
                      ),
                      Padding(
                        padding: const EdgeInsets.symmetric(vertical: 4),
                        child: Divider(
                          height: 1,
                          color: Colors.white.withValues(alpha: 0.08),
                        ),
                      ),
                      _MenuRow(
                        icon: Icons.fact_check_outlined,
                        label: 'Events...',
                        onTap: () =>
                            Navigator.of(dialogCtx).pop(_AppMenuAction.events),
                      ),
                      _MenuRow(
                        icon: Icons.info_outline,
                        label: 'App Details...',
                        onTap: () =>
                            Navigator.of(dialogCtx).pop(_AppMenuAction.details),
                      ),
                    ],
                  ),
                ),
              ),
            ),
          ],
        );
      },
      transitionBuilder: (_, anim, __, child) {
        final curved = CurvedAnimation(parent: anim, curve: Curves.easeOutCubic);
        return FadeTransition(
          opacity: curved,
          child: ScaleTransition(
            scale: Tween<double>(begin: 0.96, end: 1.0).animate(curved),
            alignment: openUpward ? Alignment.bottomLeft : Alignment.topLeft,
            child: child,
          ),
        );
      },
    );

    if (mounted) {
      setState(() => _menuOpen = false);
    }
    if (selected != null && mounted) {
      await _handleAction(context, selected);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    final isDisabled = widget.controller.isBinaryDisabled(widget.binaryPath);
    final isNetBlocked =
        widget.controller.isBinaryNetworkBlocked(widget.binaryPath);
    final prio = widget.controller.pinnedPriorityFor(widget.binaryPath);
    final hasRule = isDisabled || isNetBlocked || prio != null;

    final activeColor = isDisabled
        ? Colors.redAccent
        : (isNetBlocked
            ? Colors.amber
            : (prio != null
                ? theme.colorScheme.primary
                : theme.colorScheme.onSurfaceVariant));

    final bgColor = hasRule
        ? activeColor.withValues(alpha: _hovered || _menuOpen ? 0.22 : 0.14)
        : (_hovered || _menuOpen
            ? (isDark
                ? Colors.white.withValues(alpha: 0.11)
                : Colors.black.withValues(alpha: 0.08))
            : (isDark
                ? Colors.white.withValues(alpha: 0.05)
                : Colors.black.withValues(alpha: 0.04)));

    final borderColor = hasRule
        ? activeColor.withValues(alpha: 0.55)
        : (_hovered || _menuOpen
            ? Colors.white.withValues(alpha: 0.22)
            : Colors.white.withValues(alpha: 0.09));

    return Tooltip(
      message: 'App controls (${widget.appLabel})',
      waitDuration: const Duration(milliseconds: 600),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          onTap: _openPopover,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 90),
            height: 24,
            padding: const EdgeInsets.symmetric(horizontal: 7),
            decoration: BoxDecoration(
              color: bgColor,
              borderRadius: BorderRadius.circular(6),
              border: Border.all(color: borderColor, width: 1),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  isDisabled
                      ? Icons.block_rounded
                      : (isNetBlocked
                          ? Icons.wifi_off_rounded
                          : (prio != null
                              ? Icons.speed_rounded
                              : Icons.tune_rounded)),
                  size: 13,
                  color: hasRule
                      ? activeColor
                      : (_hovered || _menuOpen
                          ? theme.colorScheme.onSurface
                          : theme.colorScheme.onSurfaceVariant),
                ),
                const SizedBox(width: 2),
                Icon(
                  Icons.keyboard_arrow_down_rounded,
                  size: 13,
                  color: hasRule
                      ? activeColor
                      : (_hovered || _menuOpen
                          ? theme.colorScheme.onSurface
                          : theme.colorScheme.onSurfaceVariant),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _MenuRow extends StatefulWidget {
  const _MenuRow({
    required this.icon,
    required this.label,
    required this.onTap,
    this.iconColor,
    this.trailing,
  });

  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final Color? iconColor;
  final Widget? trailing;

  @override
  State<_MenuRow> createState() => _MenuRowState();
}

class _MenuRowState extends State<_MenuRow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: Container(
          height: 33,
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: BoxDecoration(
            color: _hovered
                ? theme.colorScheme.primary.withValues(alpha: 0.14)
                : Colors.transparent,
            borderRadius: BorderRadius.circular(6),
          ),
          child: Row(
            children: [
              Icon(
                widget.icon,
                size: 16,
                color: widget.iconColor ??
                    (_hovered
                        ? theme.colorScheme.onSurface
                        : theme.colorScheme.onSurfaceVariant),
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Text(
                  widget.label,
                  style: theme.textTheme.bodySmall?.copyWith(
                    fontWeight: FontWeight.w500,
                    color: theme.colorScheme.onSurface,
                  ),
                ),
              ),
              if (widget.trailing != null) widget.trailing!,
            ],
          ),
        ),
      ),
    );
  }
}
