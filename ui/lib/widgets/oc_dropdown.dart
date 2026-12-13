import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

class OcMenuItem<T> {
  const OcMenuItem({
    required this.value,
    required this.label,
    this.icon,
    this.iconColor,
    this.trailing,
    this.selected = false,
    this.dividerBefore = false,
    this.destructive = false,
  });

  final T value;
  final String label;
  final IconData? icon;
  final Color? iconColor;
  final Widget? trailing;
  final bool selected;
  final bool dividerBefore;
  final bool destructive;
}

class _Picked<T> {
  const _Picked(this.value);
  final T value;
}

Future<void> showOcPopoverMenu<T>({
  required BuildContext context,
  required Offset anchorOffset,
  required Size anchorSize,
  required List<OcMenuItem<T>> items,
  required ValueChanged<T> onSelected,
  double minWidth = 176,
  double maxHeight = 320,
  bool preferUpward = false,
  bool alignRight = false,
}) async {
  if (items.isEmpty) return;

  final screenSize = MediaQuery.of(context).size;
  final dividerCount = items.where((i) => i.dividerBefore).length;
  final estHeight = math.min(
    maxHeight,
    items.length * 32.0 + dividerCount * 9.0 + 12.0,
  );
  final estWidth = math.max(minWidth, 210.0);

  final openUpward = preferUpward
      ? anchorOffset.dy - estHeight - 4 >= 8
      : anchorOffset.dy + anchorSize.height + estHeight + 12 >
          screenSize.height;

  final rawLeft = alignRight
      ? (anchorOffset.dx + anchorSize.width - estWidth)
      : anchorOffset.dx;
  final left = rawLeft
      .clamp(8.0, math.max(8.0, screenSize.width - estWidth - 8.0))
      .toDouble();
  final top = openUpward
      ? math.max(8.0, anchorOffset.dy - estHeight - 4.0)
      : math.min(
          screenSize.height - estHeight - 8.0,
          anchorOffset.dy + anchorSize.height + 4.0,
        );

  final picked = await showGeneralDialog<_Picked<T>>(
    context: context,
    barrierDismissible: true,
    barrierLabel: 'Dismiss',
    barrierColor: Colors.transparent,
    transitionDuration: const Duration(milliseconds: 55),
    pageBuilder: (dialogCtx, _, __) {
      final theme = Theme.of(dialogCtx);
      final isDark = theme.brightness == Brightness.dark;
      final accent = theme.colorScheme.primary;
      final surfaceBg = theme.cardTheme.color ?? theme.colorScheme.surface;

      return Stack(
        children: [
          Positioned(
            left: left,
            top: top,
            child: Material(
              color: Colors.transparent,
              child: ConstrainedBox(
                constraints: BoxConstraints(
                  minWidth: minWidth,
                  maxWidth: math.max(minWidth, 260),
                  maxHeight: maxHeight,
                ),
                child: Container(
                  padding: const EdgeInsets.all(5),
                  decoration: BoxDecoration(
                    color: surfaceBg,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(
                      color: theme.colorScheme.onSurface
                          .withValues(alpha: isDark ? 0.12 : 0.10),
                    ),
                    boxShadow: [
                      BoxShadow(
                        color: Colors.black.withValues(
                          alpha: isDark ? 0.42 : 0.14,
                        ),
                        blurRadius: 18,
                        offset: const Offset(0, 6),
                      ),
                    ],
                  ),
                  child: IntrinsicWidth(
                    child: SingleChildScrollView(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          for (final item in items) ...[
                            if (item.dividerBefore)
                              Padding(
                                padding:
                                    const EdgeInsets.symmetric(vertical: 4),
                                child: Divider(
                                  height: 1,
                                  color: theme.colorScheme.onSurface
                                      .withValues(alpha: 0.08),
                                ),
                              ),
                            _OcMenuRow(
                              label: item.label,
                              icon: item.icon,
                              iconColor: item.iconColor,
                              selected: item.selected,
                              destructive: item.destructive,
                              accentColor: accent,
                              trailing: item.trailing ??
                                  (item.selected
                                      ? Icon(
                                          Icons.check_rounded,
                                          size: 14,
                                          color: accent,
                                        )
                                      : null),
                              onTap: () => Navigator.of(dialogCtx)
                                  .pop(_Picked<T>(item.value)),
                            ),
                          ],
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ],
      );
    },
    transitionBuilder: (_, anim, __, child) {
      final curved = CurvedAnimation(parent: anim, curve: Curves.easeOutCubic);
      final alignment = alignRight
          ? (openUpward ? Alignment.bottomRight : Alignment.topRight)
          : (openUpward ? Alignment.bottomLeft : Alignment.topLeft);
      return FadeTransition(
        opacity: curved,
        child: ScaleTransition(
          scale: Tween<double>(begin: 0.97, end: 1.0).animate(curved),
          alignment: alignment,
          child: child,
        ),
      );
    },
  );

  if (picked != null) {
    onSelected(picked.value);
  }
}

class OcDropdown<T> extends StatefulWidget {
  const OcDropdown({
    super.key,
    required this.items,
    required this.onSelected,
    required this.label,
    this.prefix,
    this.icon,
    this.tooltip,
    this.compact = false,
    this.minMenuWidth = 176,
    this.maxMenuHeight = 320,
    this.preferUpward = false,
    this.alignRight = false,
  });

  final List<OcMenuItem<T>> items;
  final ValueChanged<T> onSelected;
  final String label;
  final String? prefix;
  final IconData? icon;
  final String? tooltip;
  final bool compact;
  final double minMenuWidth;
  final double maxMenuHeight;
  final bool preferUpward;
  final bool alignRight;

  @override
  State<OcDropdown<T>> createState() => _OcDropdownState<T>();
}

class _OcDropdownState<T> extends State<OcDropdown<T>> {
  bool _hovered = false;
  bool _open = false;

  Future<void> _handleTap() async {
    final box = context.findRenderObject() as RenderBox?;
    if (box == null) return;
    final offset = box.localToGlobal(Offset.zero);
    final size = box.size;

    setState(() => _open = true);
    await showOcPopoverMenu<T>(
      context: context,
      anchorOffset: offset,
      anchorSize: size,
      items: widget.items,
      onSelected: widget.onSelected,
      minWidth: math.max(widget.minMenuWidth, size.width),
      maxHeight: widget.maxMenuHeight,
      preferUpward: widget.preferUpward,
      alignRight: widget.alignRight,
    );
    if (mounted) {
      setState(() => _open = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = theme.colorScheme.primary;
    final onSurface = theme.colorScheme.onSurface;
    final onSurfaceVariant = theme.colorScheme.onSurfaceVariant;

    final bgColor = onSurface.withValues(alpha: _hovered || _open ? 0.08 : 0.04);
    final borderColor = _open
        ? accent.withValues(alpha: 0.65)
        : (_hovered
            ? onSurface.withValues(alpha: 0.22)
            : (theme.dividerTheme.color ??
                onSurface.withValues(alpha: 0.12)));

    final trigger = MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: _handleTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 80),
          height: widget.compact ? 28 : 32,
          padding: EdgeInsets.symmetric(horizontal: widget.compact ? 9 : 11),
          decoration: BoxDecoration(
            color: bgColor,
            borderRadius: BorderRadius.circular(8),
            border: Border.all(color: borderColor),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (widget.icon != null) ...[
                Icon(
                  widget.icon,
                  size: widget.compact ? 14 : 15,
                  color: _open ? accent : onSurfaceVariant,
                ),
                const SizedBox(width: 6),
              ],
              if (widget.prefix != null)
                Text(
                  widget.prefix!,
                  style: theme.textTheme.labelMedium?.copyWith(
                    color: onSurfaceVariant,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              Flexible(
                child: Text(
                  widget.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.labelMedium?.copyWith(
                    color: onSurface,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              const SizedBox(width: 5),
              Icon(
                _open
                    ? Icons.keyboard_arrow_up_rounded
                    : Icons.keyboard_arrow_down_rounded,
                size: 16,
                color: _open ? accent : onSurfaceVariant,
              ),
            ],
          ),
        ),
      ),
    );

    if (widget.tooltip != null && widget.tooltip!.isNotEmpty) {
      return Tooltip(
        message: widget.tooltip!,
        waitDuration: const Duration(milliseconds: 500),
        child: trigger,
      );
    }
    return trigger;
  }
}

class OcMenuButton<T> extends StatefulWidget {
  const OcMenuButton({
    super.key,
    required this.items,
    required this.onSelected,
    required this.builder,
    this.onOpenChanged,
    this.tooltip,
    this.minMenuWidth = 176,
    this.maxMenuHeight = 320,
    this.preferUpward = false,
    this.alignRight = false,
  });

  final List<OcMenuItem<T>> items;
  final ValueChanged<T> onSelected;
  final Widget Function(BuildContext context, bool isOpen, bool isHovered)
      builder;
  final ValueChanged<bool>? onOpenChanged;
  final String? tooltip;
  final double minMenuWidth;
  final double maxMenuHeight;
  final bool preferUpward;
  final bool alignRight;

  @override
  State<OcMenuButton<T>> createState() => _OcMenuButtonState<T>();
}

class _OcMenuButtonState<T> extends State<OcMenuButton<T>> {
  bool _hovered = false;
  bool _open = false;

  Future<void> _handleTap() async {
    final box = context.findRenderObject() as RenderBox?;
    if (box == null) return;
    final offset = box.localToGlobal(Offset.zero);
    final size = box.size;

    setState(() => _open = true);
    widget.onOpenChanged?.call(true);
    await showOcPopoverMenu<T>(
      context: context,
      anchorOffset: offset,
      anchorSize: size,
      items: widget.items,
      onSelected: widget.onSelected,
      minWidth: widget.minMenuWidth,
      maxHeight: widget.maxMenuHeight,
      preferUpward: widget.preferUpward,
      alignRight: widget.alignRight,
    );
    if (mounted) {
      setState(() => _open = false);
      widget.onOpenChanged?.call(false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final child = MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: _handleTap,
        child: widget.builder(context, _open, _hovered),
      ),
    );

    if (widget.tooltip != null && widget.tooltip!.isNotEmpty) {
      return Tooltip(
        message: widget.tooltip!,
        waitDuration: const Duration(milliseconds: 500),
        child: child,
      );
    }
    return child;
  }
}

class _OcMenuRow extends StatefulWidget {
  const _OcMenuRow({
    required this.label,
    required this.onTap,
    required this.accentColor,
    this.icon,
    this.iconColor,
    this.trailing,
    this.selected = false,
    this.destructive = false,
  });

  final String label;
  final VoidCallback onTap;
  final Color accentColor;
  final IconData? icon;
  final Color? iconColor;
  final Widget? trailing;
  final bool selected;
  final bool destructive;

  @override
  State<_OcMenuRow> createState() => _OcMenuRowState();
}

class _OcMenuRowState extends State<_OcMenuRow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final hoverColor = widget.destructive
        ? Colors.redAccent.withValues(alpha: 0.14)
        : widget.accentColor.withValues(alpha: 0.14);
    final bgColor = _hovered
        ? hoverColor
        : (widget.selected
            ? widget.accentColor.withValues(alpha: 0.08)
            : Colors.transparent);

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: Container(
          height: 32,
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: BoxDecoration(
            color: bgColor,
            borderRadius: BorderRadius.circular(6),
          ),
          child: Row(
            children: [
              if (widget.icon != null) ...[
                Icon(
                  widget.icon,
                  size: 15,
                  color: widget.iconColor ??
                      (widget.selected
                          ? widget.accentColor
                          : (_hovered
                              ? theme.colorScheme.onSurface
                              : theme.colorScheme.onSurfaceVariant)),
                ),
                const SizedBox(width: 9),
              ],
              Expanded(
                child: Text(
                  widget.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodySmall?.copyWith(
                    fontWeight:
                        widget.selected ? FontWeight.w600 : FontWeight.w500,
                    color: widget.destructive
                        ? Colors.redAccent
                        : theme.colorScheme.onSurface,
                  ),
                ),
              ),
              if (widget.trailing != null) ...[
                const SizedBox(width: 8),
                widget.trailing!,
              ],
            ],
          ),
        ),
      ),
    );
  }
}
