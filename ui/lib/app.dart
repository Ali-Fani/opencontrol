import 'package:flutter/material.dart';

import 'screens/alerts_screen.dart';
import 'screens/apps_screen.dart';
import 'screens/events_screen.dart';
import 'screens/monitor_screen.dart';
import 'screens/settings_screen.dart';
import 'services/api_client.dart';
import 'state/monitor_controller.dart';
import 'state/settings_controller.dart';
import 'state/theme_controller.dart';
import 'widgets/alert_toast_overlay.dart';
import 'widgets/custom_title_bar.dart';
import 'widgets/telemetry_consent_dialog.dart';

class OpenControlApp extends StatefulWidget {
  const OpenControlApp({
    super.key,
    required this.api,
    required this.themeController,
    required this.monitorController,
    required this.settingsController,
  });

  final OpenControlApiClient api;
  final ThemeController themeController;
  final MonitorController monitorController;
  final SettingsController settingsController;

  @override
  State<OpenControlApp> createState() => _OpenControlAppState();
}

class _OpenControlAppState extends State<OpenControlApp> {
  final GlobalKey<NavigatorState> _navigatorKey = GlobalKey<NavigatorState>();
  int _selectedIndex = 0;
  bool _userNavigated = false;
  bool _appliedInitialTab = false;
  bool _consentShown = false;

  @override
  void initState() {
    super.initState();
    widget.monitorController.onNavigateToEvents = () {
      if (mounted) {
        setState(() {
          _userNavigated = true;
          _selectedIndex = 2;
        });
      }
    };
    widget.settingsController.addListener(_syncInitialTab);
    _syncInitialTab();
  }

  void _syncInitialTab() {
    if (!widget.settingsController.loaded) return;
    if (!_appliedInitialTab && !_userNavigated) {
      _appliedInitialTab = true;
      final tab = widget.settingsController.defaultTabIndex;
      if (tab != _selectedIndex && mounted) {
        setState(() => _selectedIndex = tab);
      }
    }
    if (!_consentShown && !widget.settingsController.errorReportingPrompted) {
      _consentShown = true;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final navContext = _navigatorKey.currentContext;
        if (mounted && navContext != null) {
          showTelemetryConsentDialog(navContext, widget.settingsController);
        }
      });
    }
  }

  @override
  void dispose() {
    widget.settingsController.removeListener(_syncInitialTab);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.themeController,
      builder: (context, _) {
        final activeTheme = widget.themeController.buildActiveTheme();
        return MaterialApp(
          navigatorKey: _navigatorKey,
          title: 'OpenControl',
          debugShowCheckedModeBanner: false,
          themeMode: widget.themeController.themeMode,
          theme: activeTheme,
          darkTheme: activeTheme,
          home: Scaffold(
            body: LayoutBuilder(
              builder: (context, constraints) {
                if (constraints.maxWidth < 300 || constraints.maxHeight < 200) {
                  return const SizedBox.shrink();
                }
                return Stack(
                  children: [
                    Column(
                      children: [
                        CustomTitleBar(
                          monitorController: widget.monitorController,
                          onOpenSettings: () => setState(() {
                            _userNavigated = true;
                            _selectedIndex = 4;
                          }),
                        ),
                        const Divider(height: 1),
                        Expanded(
                          child: Row(
                            children: [
                              _DesktopSidebar(
                                selectedIndex: _selectedIndex,
                                monitorController: widget.monitorController,
                                onDestinationSelected: (idx) {
                                  setState(() {
                                    _userNavigated = true;
                                    _selectedIndex = idx;
                                  });
                                },
                              ),
                              const VerticalDivider(width: 1),
                              Expanded(
                                child: IndexedStack(
                                  index: _selectedIndex,
                                  children: [
                                    MonitorScreen(
                                      controller: widget.monitorController,
                                      settingsController:
                                          widget.settingsController,
                                    ),
                                    AppsScreen(
                                      api: widget.api,
                                      controller: widget.monitorController,
                                    ),
                                    EventsScreen(
                                      api: widget.api,
                                      controller: widget.monitorController,
                                    ),
                                    AlertsScreen(
                                      controller: widget.monitorController,
                                    ),
                                    SettingsScreen(
                                      themeController: widget.themeController,
                                      monitorController:
                                          widget.monitorController,
                                      settingsController:
                                          widget.settingsController,
                                    ),
                                  ],
                                ),
                              ),
                            ],
                          ),
                        ),
                      ],
                    ),
                    AlertToastOverlay(
                      controller: widget.monitorController,
                      onSeeDetails: (ev) {
                        if (ev.binaryId != null && ev.binaryId! > 0) {
                          widget.monitorController
                              .openEventsForBinary(ev.binaryId!);
                        } else {
                          widget.monitorController.clearEventsFilter();
                          setState(() => _selectedIndex = 2);
                        }
                      },
                    ),
                  ],
                );
              },
            ),
          ),
        );
      },
    );
  }
}

class _DesktopSidebar extends StatelessWidget {
  const _DesktopSidebar({
    required this.selectedIndex,
    required this.monitorController,
    required this.onDestinationSelected,
  });

  final int selectedIndex;
  final MonitorController monitorController;
  final ValueChanged<int> onDestinationSelected;

  static const _destinations = [
    (
      icon: Icons.show_chart_rounded,
      selectedIcon: Icons.show_chart_rounded,
      label: 'Monitor',
    ),
    (
      icon: Icons.apps_outlined,
      selectedIcon: Icons.apps_rounded,
      label: 'Apps',
    ),
    (
      icon: Icons.notifications_none_rounded,
      selectedIcon: Icons.notifications_rounded,
      label: 'Events',
    ),
    (
      icon: Icons.tune_rounded,
      selectedIcon: Icons.tune_rounded,
      label: 'Alerts',
    ),
    (
      icon: Icons.settings_outlined,
      selectedIcon: Icons.settings_rounded,
      label: 'Settings',
    ),
  ];

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final sidebarBg =
        theme.navigationRailTheme.backgroundColor ?? theme.cardTheme.color;

    return Container(
      width: 72,
      color: sidebarBg,
      padding: const EdgeInsets.only(top: 10, bottom: 12),
      child: ListenableBuilder(
        listenable: monitorController,
        builder: (context, _) {
          final dndActive = monitorController.isDndActive;
          final health = monitorController.health;
          final versionLabel =
              health != null ? 'v${health.version}' : 'v0.1';
          final isConnected = monitorController.connectionStatus ==
              ConnectionStateStatus.connected;

          return Column(
            children: [
              for (int i = 0; i < _destinations.length; i++)
                _SidebarNavItem(
                  icon: selectedIndex == i
                      ? _destinations[i].selectedIcon
                      : _destinations[i].icon,
                  label: _destinations[i].label,
                  selected: selectedIndex == i,
                  badgeColor: i == 3 && dndActive ? Colors.amber : null,
                  onTap: () => onDestinationSelected(i),
                ),
              const Spacer(),
              Tooltip(
                message: isConnected
                    ? 'OpenControl Service $versionLabel (Connected)'
                    : 'OpenControl Service (${monitorController.connectionStatus.name})',
                child: Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 4,
                  ),
                  decoration: BoxDecoration(
                    color: theme.colorScheme.onSurface.withValues(alpha: 0.04),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Container(
                        width: 5.5,
                        height: 5.5,
                        decoration: BoxDecoration(
                          color: isConnected
                              ? const Color(0xFF10B981)
                              : Colors.amber,
                          shape: BoxShape.circle,
                        ),
                      ),
                      const SizedBox(width: 4),
                      Text(
                        versionLabel,
                        style: TextStyle(
                          fontSize: 9.5,
                          fontWeight: FontWeight.w600,
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ],
          );
        },
      ),
    );
  }
}

class _SidebarNavItem extends StatefulWidget {
  const _SidebarNavItem({
    required this.icon,
    required this.label,
    required this.selected,
    required this.onTap,
    this.badgeColor,
  });

  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;
  final Color? badgeColor;

  @override
  State<_SidebarNavItem> createState() => _SidebarNavItemState();
}

class _SidebarNavItemState extends State<_SidebarNavItem> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = theme.colorScheme.primary;
    final selected = widget.selected;

    final bgColor = selected
        ? accent.withValues(alpha: 0.14)
        : (_hovered
            ? theme.colorScheme.onSurface.withValues(alpha: 0.06)
            : Colors.transparent);

    final fgColor = selected
        ? accent
        : (_hovered
            ? theme.colorScheme.onSurface
            : theme.colorScheme.onSurfaceVariant);

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: Stack(
          alignment: Alignment.centerLeft,
          children: [
            AnimatedContainer(
              duration: const Duration(milliseconds: 90),
              height: 52,
              width: double.infinity,
              margin: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
              decoration: BoxDecoration(
                color: bgColor,
                borderRadius: BorderRadius.circular(10),
                border: Border.all(
                  color: selected
                      ? accent.withValues(alpha: 0.28)
                      : Colors.transparent,
                ),
              ),
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  Stack(
                    clipBehavior: Clip.none,
                    children: [
                      Icon(widget.icon, size: 19, color: fgColor),
                      if (widget.badgeColor != null)
                        Positioned(
                          right: -3,
                          top: -2,
                          child: Container(
                            width: 6.5,
                            height: 6.5,
                            decoration: BoxDecoration(
                              color: widget.badgeColor,
                              shape: BoxShape.circle,
                            ),
                          ),
                        ),
                    ],
                  ),
                  const SizedBox(height: 4),
                  Text(
                    widget.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 10.5,
                      fontWeight: selected ? FontWeight.w600 : FontWeight.w500,
                      color: fgColor,
                    ),
                  ),
                ],
              ),
            ),
            if (selected)
              Positioned(
                left: 0,
                child: Container(
                  width: 3,
                  height: 22,
                  decoration: BoxDecoration(
                    color: accent,
                    borderRadius: const BorderRadius.horizontal(
                      right: Radius.circular(3),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
