import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../services/api_client.dart';
import '../state/monitor_controller.dart';
import '../state/settings_controller.dart';
import '../state/theme_controller.dart';
import 'opencontrol_logo.dart';

class CustomTitleBar extends StatefulWidget {
  const CustomTitleBar({
    super.key,
    required this.monitorController,
    required this.onOpenSettings,
    this.settingsController,
  });

  final MonitorController monitorController;
  final VoidCallback onOpenSettings;
  final SettingsController? settingsController;

  @override
  State<CustomTitleBar> createState() => _CustomTitleBarState();
}

class _CustomTitleBarState extends State<CustomTitleBar> {
  static const _channel = MethodChannel('opencontrol/window');
  bool _isMaximized = false;
  bool _maxButtonHovered = false;

  @override
  void initState() {
    super.initState();
    _channel.setMethodCallHandler(_handleWindowCall);
    _syncMaximized();
  }

  @override
  void dispose() {
    _channel.setMethodCallHandler(null);
    super.dispose();
  }

  Future<dynamic> _handleWindowCall(MethodCall call) async {
    if (!mounted) return;
    switch (call.method) {
      case 'onMaxButtonHover':
        final hovered = call.arguments as bool? ?? false;
        if (hovered != _maxButtonHovered) {
          setState(() => _maxButtonHovered = hovered);
        }
      case 'onWindowStateChanged':
        final max = call.arguments as bool? ?? false;
        if (max != _isMaximized) {
          setState(() => _isMaximized = max);
        }
    }
  }

  Future<void> _syncMaximized() async {
    try {
      final max = await _channel.invokeMethod<bool>('isMaximized') ?? false;
      if (mounted && max != _isMaximized) {
        setState(() => _isMaximized = max);
      }
    } catch (_) {}
  }

  Future<void> _startDrag() async {
    try {
      await _channel.invokeMethod('startDrag');
      await _syncMaximized();
    } catch (_) {}
  }

  Future<void> _toggleMaximize() async {
    try {
      final max = await _channel.invokeMethod<bool>('toggleMaximize') ?? false;
      if (mounted) {
        setState(() => _isMaximized = max);
      }
    } catch (_) {}
  }

  Future<void> _minimize() async {
    try {
      await _channel.invokeMethod('minimize');
    } catch (_) {}
  }

  Future<void> _close() async {
    try {
      await _channel.invokeMethod('close');
    } catch (_) {}
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    final accent = theme.colorScheme.primary;
    final ocColors = theme.extension<OpenControlColors>();

    return Container(
      height: 38,
      color: ocColors?.titleBarBg ??
          (isDark ? const Color(0xFF0B0E14) : theme.colorScheme.surface),
      child: Row(
        children: [
          Expanded(
            child: GestureDetector(
              behavior: HitTestBehavior.translucent,
              onPanStart: (_) => _startDrag(),
              onDoubleTap: _toggleMaximize,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 14),
                child: Row(
                  children: [
                    OpenControlLogo(size: 22, color: accent),
                    const SizedBox(width: 9),
                    RichText(
                      text: TextSpan(
                        style: theme.textTheme.labelLarge?.copyWith(
                          fontSize: 13,
                          letterSpacing: -0.2,
                        ),
                        children: [
                          TextSpan(
                            text: 'Open',
                            style: TextStyle(
                              fontWeight: FontWeight.w800,
                              color: theme.colorScheme.onSurface,
                            ),
                          ),
                          TextSpan(
                            text: 'Control',
                            style: TextStyle(
                              fontWeight: FontWeight.w500,
                              color: theme.colorScheme.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const SizedBox(width: 8),
                    Container(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 6,
                        vertical: 1.5,
                      ),
                      decoration: BoxDecoration(
                        color: accent.withValues(alpha: 0.12),
                        borderRadius: BorderRadius.circular(5),
                        border: Border.all(
                          color: accent.withValues(alpha: 0.28),
                        ),
                      ),
                      child: Text(
                        'FOSS',
                        style: TextStyle(
                          color: accent,
                          fontSize: 9,
                          fontWeight: FontWeight.w700,
                          letterSpacing: 0.6,
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    ListenableBuilder(
                      listenable: widget.monitorController,
                      builder: (context, _) {
                        final status =
                            widget.monitorController.connectionStatus;
                        final isConnected =
                            status == ConnectionStateStatus.connected;
                        final dotColor = isConnected
                            ? const Color(0xFF10B981)
                            : (status == ConnectionStateStatus.connecting
                                ? Colors.amber
                                : Colors.redAccent);
                        return Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 7,
                                vertical: 2,
                              ),
                              decoration: BoxDecoration(
                                color: dotColor.withValues(alpha: 0.10),
                                borderRadius: BorderRadius.circular(10),
                                border: Border.all(
                                  color: dotColor.withValues(alpha: 0.25),
                                ),
                              ),
                              child: Row(
                                mainAxisSize: MainAxisSize.min,
                                children: [
                                  Container(
                                    width: 6.5,
                                    height: 6.5,
                                    decoration: BoxDecoration(
                                      color: dotColor,
                                      shape: BoxShape.circle,
                                      boxShadow: isConnected
                                          ? [
                                              BoxShadow(
                                                color: dotColor.withValues(
                                                  alpha: 0.6,
                                                ),
                                                blurRadius: 5,
                                              ),
                                            ]
                                          : null,
                                    ),
                                  ),
                                  const SizedBox(width: 5),
                                  Text(
                                    isConnected ? 'Live' : status.name,
                                    style: TextStyle(
                                      color: isConnected
                                          ? theme.colorScheme.onSurface
                                          : dotColor,
                                      fontSize: 10.5,
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                            if (widget.monitorController.isDndActive) ...[
                              const SizedBox(width: 8),
                              Tooltip(
                                message: 'Alerts paused — click to resume',
                                child: InkWell(
                                  borderRadius: BorderRadius.circular(10),
                                  onTap: () =>
                                      widget.monitorController.clearAllDnd(),
                                  child: Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 7,
                                      vertical: 2,
                                    ),
                                    decoration: BoxDecoration(
                                      color: Colors.amber.withValues(alpha: 0.16),
                                      borderRadius: BorderRadius.circular(10),
                                      border: Border.all(
                                        color:
                                            Colors.amber.withValues(alpha: 0.45),
                                      ),
                                    ),
                                    child: Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        const Icon(
                                          Icons.do_not_disturb_on_outlined,
                                          size: 11,
                                          color: Colors.amber,
                                        ),
                                        const SizedBox(width: 4),
                                        Text(
                                          widget.monitorController.isSnoozed
                                              ? 'DND · ${widget.monitorController.dndRemainingLabel}'
                                              : 'DND',
                                          style: const TextStyle(
                                            color: Colors.amber,
                                            fontSize: 10,
                                            fontWeight: FontWeight.w700,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                ),
                              ),
                            ],
                          ],
                        );
                      },
                    ),
                  ],
                ),
              ),
            ),
          ),
          if (widget.settingsController != null &&
              widget.settingsController!.hasLiteUiBinary)
            _TitleBarButton(
              icon: Icons.bolt_rounded,
              tooltip: 'Switch to Lite / Gaming UI',
              onPressed: () {
                widget.settingsController!.launchLiteUi();
              },
            ),
          _TitleBarButton(
            icon: Icons.settings_outlined,
            tooltip: 'Settings',
            onPressed: widget.onOpenSettings,
          ),
          _TitleBarButton(
            icon: Icons.remove,
            tooltip: 'Minimize',
            onPressed: _minimize,
          ),
          _TitleBarButton(
            icon: _isMaximized
                ? Icons.filter_none_rounded
                : Icons.crop_square_rounded,
            iconSize: _isMaximized ? 13 : 15,
            tooltip: _isMaximized ? 'Restore' : 'Maximize',
            forceHovered: _maxButtonHovered,
            onPressed: _toggleMaximize,
          ),
          _TitleBarButton(
            icon: Icons.close,
            tooltip: 'Close',
            isClose: true,
            onPressed: _close,
          ),
        ],
      ),
    );
  }
}

class _TitleBarButton extends StatefulWidget {
  const _TitleBarButton({
    required this.icon,
    required this.tooltip,
    required this.onPressed,
    this.isClose = false,
    this.forceHovered = false,
    this.iconSize = 16,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback onPressed;
  final bool isClose;
  final bool forceHovered;
  final double iconSize;

  @override
  State<_TitleBarButton> createState() => _TitleBarButtonState();
}

class _TitleBarButtonState extends State<_TitleBarButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final effectiveHovered = _hovered || widget.forceHovered;
    final bg = effectiveHovered
        ? (widget.isClose
            ? const Color(0xFFE81123)
            : theme.colorScheme.onSurface.withValues(alpha: 0.08))
        : Colors.transparent;
    final fg = (effectiveHovered && widget.isClose)
        ? Colors.white
        : theme.colorScheme.onSurfaceVariant;

    return Tooltip(
      message: widget.tooltip,
      waitDuration: const Duration(milliseconds: 500),
      child: MouseRegion(
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          onTap: widget.onPressed,
          child: Container(
            width: 44,
            height: 38,
            color: bg,
            alignment: Alignment.center,
            child: Icon(widget.icon, size: widget.iconSize, color: fg),
          ),
        ),
      ),
    );
  }
}
