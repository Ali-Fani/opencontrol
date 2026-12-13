import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../models/models.dart';
import '../services/api_client.dart';
import '../services/error_reporting_service.dart';
import '../services/update_service.dart';
import '../state/monitor_controller.dart';
import '../state/settings_controller.dart';
import '../state/theme_controller.dart';
import '../utils/formatters.dart';
import '../widgets/file_history_card.dart';
import '../widgets/oc_dropdown.dart';
import '../widgets/opencontrol_logo.dart';

enum _SettingsSection {
  general('General', Icons.tune_rounded),
  devices('Devices', Icons.devices_other_rounded),
  appearance('Appearance', Icons.palette_outlined),
  rulesData('Rules & Data', Icons.storage_outlined),
  service('Service Health', Icons.monitor_heart_outlined),
  about('About & Credits', Icons.info_outline_rounded);

  const _SettingsSection(this.label, this.icon);

  final String label;
  final IconData icon;
}

class SettingsScreen extends StatefulWidget {
  const SettingsScreen({
    super.key,
    required this.themeController,
    required this.monitorController,
    required this.settingsController,
  });

  final ThemeController themeController;
  final MonitorController monitorController;
  final SettingsController settingsController;

  @override
  State<SettingsScreen> createState() => _SettingsScreenState();
}

class _SettingsScreenState extends State<SettingsScreen> {
  _SettingsSection _section = _SettingsSection.general;
  final UpdateService _updateService = UpdateService();
  late final TextEditingController _repoCtrl;
  bool _checkingUpdate = false;
  bool _downloadingUpdate = false;
  double _downloadProgress = 0;
  UpdateCheckResult? _updateResult;
  String? _downloadError;

  @override
  void initState() {
    super.initState();
    _repoCtrl = TextEditingController(text: widget.settingsController.updateRepo);
  }

  @override
  void dispose() {
    _repoCtrl.dispose();
    _updateService.dispose();
    super.dispose();
  }

  Future<void> _checkForUpdates() async {
    setState(() {
      _checkingUpdate = true;
      _downloadError = null;
    });
    await widget.settingsController.setUpdateRepo(_repoCtrl.text);
    final res = await _updateService.checkForUpdates(
      repo: widget.settingsController.updateRepo,
    );
    if (!mounted) return;
    setState(() {
      _checkingUpdate = false;
      _updateResult = res;
    });
  }

  Future<void> _downloadAndInstall(UpdateInfo info) async {
    setState(() {
      _downloadingUpdate = true;
      _downloadProgress = 0;
      _downloadError = null;
    });
    try {
      await _updateService.downloadAndInstall(
        info,
        onProgress: (p) {
          if (mounted) setState(() => _downloadProgress = p);
        },
        onBeforeInstall: widget.settingsController.shutdownServiceForUpdate,
      );
    } catch (e) {
      if (mounted) {
        setState(() {
          _downloadingUpdate = false;
          _downloadError = e.toString();
        });
      }
    }
  }

  static const _landingTabs = [
    (0, 'Monitor'),
    (1, 'Apps'),
    (2, 'Events'),
    (3, 'Alerts'),
  ];

  String _landingTabLabel(int idx) {
    for (final t in _landingTabs) {
      if (t.$1 == idx) return t.$2;
    }
    return 'Monitor';
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: Listenable.merge([
        widget.themeController,
        widget.monitorController,
        widget.settingsController,
      ]),
      builder: (context, _) {
        final theme = Theme.of(context);
        final accent = theme.colorScheme.primary;

        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Header + Segmented Section Switcher
            Padding(
              padding: const EdgeInsets.fromLTRB(24, 20, 24, 14),
              child: Wrap(
                spacing: 16,
                runSpacing: 12,
                alignment: WrapAlignment.spaceBetween,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        'Settings',
                        style: theme.textTheme.headlineSmall?.copyWith(
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        'Startup, defaults, appearance, rules, and local service diagnostics',
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ),
                  SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    child: Container(
                      padding: const EdgeInsets.all(4),
                      decoration: BoxDecoration(
                        color: theme.cardTheme.color,
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(
                          color: theme.dividerTheme.color ?? Colors.white12,
                        ),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          for (final sec in _SettingsSection.values)
                            _SectionTabButton(
                              label: sec.label,
                              icon: sec.icon,
                              selected: _section == sec,
                              accent: accent,
                              onTap: () => setState(() => _section = sec),
                            ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
            const Divider(height: 1),
            Expanded(
              child: ListView(
                padding: const EdgeInsets.all(24),
                children: [
                  switch (_section) {
                    _SettingsSection.general => _buildGeneralSection(theme),
                    _SettingsSection.devices => _buildDevicesSection(theme),
                    _SettingsSection.appearance =>
                      _buildAppearanceSection(theme),
                    _SettingsSection.rulesData =>
                      _buildRulesDataSection(theme),
                    _SettingsSection.service => _buildServiceSection(theme),
                    _SettingsSection.about => _buildAboutSection(theme),
                  },
                ],
              ),
            ),
          ],
        );
      },
    );
  }

  Widget _buildGeneralSection(ThemeData theme) {
    final settings = widget.settingsController;
    final accent = theme.colorScheme.primary;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Startup & Window',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'Control how OpenControl starts when you sign in to Windows.',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 16),
                _SettingSwitchRow(
                  icon: Icons.power_settings_new_rounded,
                  title: 'Launch at Windows startup',
                  subtitle: settings.launchAtStartup
                      ? 'Registered in HKCU\\...\\Run (auto-starts on sign-in)'
                      : 'Starts OpenControl automatically when you log in',
                  value: settings.launchAtStartup,
                  onChanged: settings.setLaunchAtStartup,
                ),
                if (settings.startupError != null) ...[
                  const SizedBox(height: 6),
                  Text(
                    settings.startupError!,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: Colors.redAccent,
                    ),
                  ),
                ],
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.minimize_rounded,
                  title: 'Start minimized to tray',
                  subtitle:
                      'Launch quietly in the system tray when started with --minimized',
                  value: settings.startMinimized,
                  onChanged: settings.setStartMinimized,
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.close_fullscreen_rounded,
                  title: 'Close to system tray',
                  subtitle:
                      'Keep OpenControl running in the tray instead of exiting when closing the window',
                  value: settings.closeToTray,
                  onChanged: settings.setCloseToTray,
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.vertical_align_bottom_rounded,
                  title: 'Minimize to system tray',
                  subtitle:
                      'Hide to the system tray instead of the taskbar when minimizing',
                  value: settings.minimizeToTray,
                  onChanged: settings.setMinimizeToTray,
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.notifications_paused_outlined,
                  title: 'Always show tray icon',
                  subtitle:
                      'Keep the OpenControl icon visible in the Windows notification area',
                  value: settings.showTrayIcon,
                  onChanged: settings.setShowTrayIcon,
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        _ServicePrivilegesCard(
          settings: settings,
          health: widget.monitorController.health,
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Performance & Gaming',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'Reduce UI GPU and CPU usage while gaming or running on battery.',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 16),
                _SettingControlRow(
                  icon: Icons.speed_rounded,
                  title: 'Chart refresh rate',
                  subtitle: settings.chartRefreshMode ==
                          ChartRefreshMode.powerSaver
                      ? 'Repaints only when 1-second samples arrive (lowest GPU)'
                      : 'Throttles live chart animation frames (${settings.chartRefreshMode.label})',
                  control: OcDropdown<ChartRefreshMode>(
                    icon: Icons.speed_rounded,
                    label: settings.chartRefreshMode.label,
                    minMenuWidth: 210,
                    alignRight: true,
                    items: [
                      for (final mode in ChartRefreshMode.values)
                        OcMenuItem(
                          value: mode,
                          label: mode.label,
                          selected: mode == settings.chartRefreshMode,
                        ),
                    ],
                    onSelected: settings.setChartRefreshMode,
                  ),
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.sports_esports_outlined,
                  title: 'Disable hardware acceleration (Gaming Mode)',
                  subtitle: settings.disableHardwareAcceleration
                      ? 'Software rendering enabled (0% GPU, ~0 MB VRAM — restart required if just changed)'
                      : 'Uses Low-Power integrated GPU by default; enable for 0% UI GPU usage on CPU',
                  value: settings.disableHardwareAcceleration,
                  onChanged: settings.setDisableHardwareAcceleration,
                ),
                if (settings.hardwareAccelerationRestartRequired) ...[
                  const SizedBox(height: 12),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 10,
                    ),
                    decoration: BoxDecoration(
                      color: accent.withValues(alpha: 0.10),
                      borderRadius: BorderRadius.circular(8),
                      border: Border.all(
                        color: accent.withValues(alpha: 0.30),
                      ),
                    ),
                    child: Row(
                      children: [
                        Icon(
                          Icons.restart_alt_rounded,
                          size: 18,
                          color: accent,
                        ),
                        const SizedBox(width: 10),
                        Expanded(
                          child: Text(
                            'Restart OpenControl to apply hardware acceleration changes.',
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: theme.textTheme.bodySmall?.copyWith(
                              fontWeight: FontWeight.w500,
                            ),
                          ),
                        ),
                        const SizedBox(width: 10),
                        FilledButton.tonalIcon(
                          onPressed: settings.restartApp,
                          icon: const Icon(Icons.refresh_rounded, size: 16),
                          label: const Text('Restart OpenControl'),
                        ),
                      ],
                    ),
                  ),
                ],
                const Divider(height: 24),
                _SettingControlRow(
                  icon: Icons.bolt_rounded,
                  title: 'Lite / Gaming UI (Slint)',
                  subtitle: settings.hasLiteUiBinary
                      ? 'Ultra-lightweight Rust + Slint monitor. Closes Full UI and opens OpenControl Lite.'
                      : 'Ultra-lightweight Rust + Slint monitor (opencontrol-lite.exe not found next to app binary).',
                  control: FilledButton.tonalIcon(
                    onPressed: settings.hasLiteUiBinary
                        ? () async {
                            final messenger = ScaffoldMessenger.of(context);
                            final ok = await settings.launchLiteUi();
                            if (!ok) {
                              messenger.showSnackBar(
                                const SnackBar(
                                  content: Text(
                                    'Could not launch opencontrol-lite.exe.',
                                  ),
                                ),
                              );
                            }
                          }
                        : null,
                    icon: const Icon(Icons.bolt_rounded, size: 16),
                    label: const Text('Switch to Lite UI'),
                  ),
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.memory_rounded,
                  title: 'Lite UI hardware acceleration (FemtoVG GPU)',
                  subtitle: settings.liteHardwareAcceleration
                      ? 'FemtoVG GPU renderer enabled for OpenControl Lite'
                      : 'CPU Software renderer enabled (0% GPU — recommended for Gaming Mode)',
                  value: settings.liteHardwareAcceleration,
                  onChanged: settings.setLiteHardwareAcceleration,
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Defaults & Safety',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 16),
                _SettingControlRow(
                  icon: Icons.schedule_rounded,
                  title: 'Default timeline range',
                  subtitle:
                      'Initial history window loaded when OpenControl opens',
                  control: OcDropdown<TimeRangePreset>(
                    icon: Icons.schedule_rounded,
                    label: settings.defaultTimeRange.longLabel,
                    minMenuWidth: 170,
                    alignRight: true,
                    items: [
                      for (final p in TimeRangePreset.values)
                        OcMenuItem(
                          value: p,
                          label: p.longLabel,
                          selected: p == settings.defaultTimeRange,
                        ),
                    ],
                    onSelected: (preset) {
                      settings.setDefaultTimeRange(preset);
                      widget.monitorController.setTimeRange(preset);
                    },
                  ),
                ),
                const Divider(height: 24),
                _SettingControlRow(
                  icon: Icons.tab_rounded,
                  title: 'Default landing tab',
                  subtitle: 'Workspace view shown on application launch',
                  control: OcDropdown<int>(
                    label: _landingTabLabel(settings.defaultTabIndex),
                    minMenuWidth: 150,
                    alignRight: true,
                    items: [
                      for (final t in _landingTabs)
                        OcMenuItem(
                          value: t.$1,
                          label: t.$2,
                          selected: t.$1 == settings.defaultTabIndex,
                        ),
                    ],
                    onSelected: settings.setDefaultTabIndex,
                  ),
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.gpp_maybe_outlined,
                  title: 'Confirm before killing apps',
                  subtitle:
                      'Prompt for confirmation before terminating running processes',
                  value: settings.confirmBeforeKill,
                  onChanged: settings.setConfirmBeforeKill,
                ),
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.device_hub_rounded,
                  title: 'Per-disk & per-network metrics',
                  subtitle:
                      'Collect per-drive I/O and per-interface network history for breakdown & filtering',
                  value: settings.perDeviceMetrics,
                  onChanged: settings.setPerDeviceMetrics,
                ),
                if (settings.perDeviceMetrics) ...[
                  const SizedBox(height: 12),
                  _EtwAttributionRow(
                    settings: settings,
                    health: widget.monitorController.health,
                  ),
                ],
                const Divider(height: 24),
                _SettingSwitchRow(
                  icon: Icons.bug_report_outlined,
                  title: 'Send anonymous error reports (Opt-in)',
                  subtitle:
                      'Reports non-fatal errors and crashes with redacted paths — no PII, no analytics',
                  value: settings.anonymousErrorReporting,
                  onChanged: settings.setAnonymousErrorReporting,
                ),
                const SizedBox(height: 8),
                Wrap(
                  spacing: 10,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    TextButton.icon(
                      onPressed: () {
                        showDialog<void>(
                          context: context,
                          builder: (ctx) => AlertDialog(
                            title: const Text('Sample Anonymous Error Report'),
                            content: SizedBox(
                              width: 480,
                              child: SelectableText(
                                ErrorReportingService.samplePayloadJson(),
                                style: const TextStyle(
                                  fontFamily: 'Consolas',
                                  fontSize: 11.5,
                                ),
                              ),
                            ),
                            actions: [
                              TextButton(
                                onPressed: () => Navigator.of(ctx).pop(),
                                child: const Text('Close'),
                              ),
                            ],
                          ),
                        );
                      },
                      icon: const Icon(Icons.visibility_outlined, size: 15),
                      label: const Text('Preview Sample Report'),
                    ),
                    Builder(
                      builder: (context) {
                        final uiDsn =
                            ErrorReportingService.instance.isDsnConfigured;
                        final svcDsn =
                            widget.monitorController.health?.sentryConfigured ??
                                false;
                        final hasAnyDsn = uiDsn || svcDsn;
                        final isOn = settings.anonymousErrorReporting;
                        final statusLabel = !isOn
                            ? 'Off'
                            : (hasAnyDsn ? 'Active' : 'No DSN in build');
                        final statusColor = !isOn
                            ? theme.colorScheme.onSurfaceVariant
                            : (hasAnyDsn
                                ? const Color(0xFF10B981)
                                : Colors.amber);
                        return Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 8,
                                vertical: 3,
                              ),
                              decoration: BoxDecoration(
                                color: statusColor.withValues(alpha: 0.14),
                                borderRadius: BorderRadius.circular(8),
                              ),
                              child: Text(
                                statusLabel,
                                style: theme.textTheme.labelSmall?.copyWith(
                                  color: statusColor,
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                            ),
                            const SizedBox(width: 8),
                            OutlinedButton.icon(
                              onPressed: (isOn && hasAnyDsn)
                                  ? () async {
                                      final res = await settings
                                          .sendTestErrorReport();
                                      if (!context.mounted) return;
                                      final msg = (res.uiSent ||
                                              res.serviceSent)
                                          ? 'Sent test report (UI: ${res.uiSent ? 'ok' : 'n/a'}, Service: ${res.serviceSent ? 'ok' : 'n/a'})'
                                          : 'Could not send test report (check DSN / connection).';
                                      ScaffoldMessenger.of(context)
                                          .showSnackBar(
                                        SnackBar(content: Text(msg)),
                                      );
                                    }
                                  : null,
                              icon: const Icon(Icons.send_outlined, size: 14),
                              label: const Text('Send Test Report'),
                            ),
                          ],
                        );
                      },
                    ),
                  ],
                ),
                const SizedBox(height: 18),
                Wrap(
                  spacing: 12,
                  runSpacing: 8,
                  alignment: WrapAlignment.spaceBetween,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.check_circle_outline,
                          size: 14,
                          color: accent,
                        ),
                        const SizedBox(width: 6),
                        Flexible(
                          child: Text(
                            'Settings are saved locally to ui_settings.json',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: theme.textTheme.labelSmall?.copyWith(
                              color: theme.colorScheme.onSurfaceVariant,
                            ),
                          ),
                        ),
                      ],
                    ),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        OutlinedButton.icon(
                          onPressed: settings.quitApp,
                          icon: const Icon(Icons.power_settings_new_rounded,
                              size: 15),
                          label: const Text('Quit OpenControl'),
                        ),
                        TextButton.icon(
                          onPressed: () => settings.resetDefaults(
                            themeController: widget.themeController,
                          ),
                          icon: const Icon(Icons.refresh, size: 16),
                          label: const Text('Reset Settings to Defaults'),
                        ),
                      ],
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildAppearanceSection(ThemeData theme) {
    final accent = theme.colorScheme.primary;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(18),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Text(
                  'Themes',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const Spacer(),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  decoration: BoxDecoration(
                    color: accent.withValues(alpha: 0.12),
                    borderRadius: BorderRadius.circular(8),
                  ),
                  child: Text(
                    'Saved automatically',
                    style: TextStyle(
                      color: accent,
                      fontSize: 11,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 12,
              runSpacing: 12,
              children: AppThemePreset.values.map((preset) {
                final selected = widget.themeController.themePreset == preset;
                return _ThemePreviewCard(
                  preset: preset,
                  selected: selected,
                  onTap: () => widget.themeController.setThemePreset(preset),
                );
              }).toList(),
            ),
            const SizedBox(height: 22),
            Text('Accent Color', style: theme.textTheme.labelMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 10,
              runSpacing: 10,
              children: AccentPreset.values.map((preset) {
                final selected = widget.themeController.accent == preset;
                return ChoiceChip(
                  avatar: CircleAvatar(
                    backgroundColor: preset.color,
                    radius: 8,
                  ),
                  label: Text(preset.label),
                  selected: selected,
                  onSelected: (_) => widget.themeController.setAccent(preset),
                );
              }).toList(),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildRulesDataSection(ThemeData theme) {
    final rules = widget.monitorController.rules;
    final health = widget.monitorController.health;
    final dataDir = (health != null && health.dataDir.isNotEmpty)
        ? health.dataDir
        : widget.settingsController.defaultDataDir;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        FileHistoryCard(controller: widget.monitorController),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Text(
                      'Active App Control Rules (${rules.length})',
                      style: theme.textTheme.titleMedium?.copyWith(
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    const Spacer(),
                    OutlinedButton.icon(
                      onPressed: widget.monitorController.refreshRules,
                      icon: const Icon(Icons.refresh, size: 15),
                      label: const Text('Refresh'),
                    ),
                  ],
                ),
                const SizedBox(height: 8),
                if (rules.isEmpty)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 12),
                    child: Text(
                      'No active rules configured. Use the action menu on any app in Monitor or Apps to disable, block network, or pin CPU priority.',
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  )
                else
                  Column(
                    children: [
                      for (int i = 0; i < rules.length; i++) ...[
                        if (i > 0) const Divider(height: 12),
                        _RuleRow(rule: rules[i]),
                      ],
                    ],
                  ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Local Storage & Retention Policy',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 8),
                Text(
                  'Telemetry is stored locally in SQLite WAL databases '
                  '(metadata.db, metrics.db, events.db) with automatic '
                  '1s â†’ 10s â†’ 1m rollups and background pruning.',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 14),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 12,
                    vertical: 10,
                  ),
                  decoration: BoxDecoration(
                    color:
                        theme.scaffoldBackgroundColor.withValues(alpha: 0.55),
                    borderRadius: BorderRadius.circular(8),
                    border: Border.all(
                      color: theme.dividerTheme.color ?? Colors.white12,
                    ),
                  ),
                  child: Row(
                    children: [
                      Icon(
                        Icons.folder_outlined,
                        size: 16,
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: SelectableText(
                          dataDir,
                          style: const TextStyle(
                            fontFamily: 'Consolas',
                            fontSize: 12,
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      IconButton(
                        tooltip: 'Copy path',
                        icon: const Icon(Icons.copy_rounded, size: 16),
                        onPressed: () {
                          Clipboard.setData(ClipboardData(text: dataDir));
                          ScaffoldMessenger.of(context).showSnackBar(
                            const SnackBar(
                              content: Text('Data folder path copied'),
                              duration: Duration(seconds: 2),
                            ),
                          );
                        },
                      ),
                    ],
                  ),
                ),
                const SizedBox(height: 12),
                FilledButton.tonalIcon(
                  onPressed: () => widget.settingsController
                      .openDataFolder(health?.dataDir),
                  icon: const Icon(Icons.folder_open_outlined, size: 17),
                  label: const Text('Open Data Folder'),
                ),
              ],
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildServiceSection(ThemeData theme) {
    final health = widget.monitorController.health;
    final conn = widget.monitorController.connectionStatus;
    final isConnected = conn == ConnectionStateStatus.connected;
    final statusColor = isConnected
        ? const Color(0xFF10B981)
        : (conn == ConnectionStateStatus.connecting
            ? Colors.amber
            : Colors.redAccent);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
            Row(
              children: [
                Text(
                  'OpenControl Service Status',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(width: 12),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 3,
                  ),
                  decoration: BoxDecoration(
                    color: statusColor.withValues(alpha: 0.14),
                    borderRadius: BorderRadius.circular(10),
                  ),
                  child: Text(
                    conn.name.toUpperCase(),
                    style: TextStyle(
                      color: statusColor,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
                const Spacer(),
                OutlinedButton.icon(
                  onPressed: widget.monitorController.reconnect,
                  icon: const Icon(Icons.sync_rounded, size: 16),
                  label: const Text('Reconnect'),
                ),
                const SizedBox(width: 8),
                OutlinedButton.icon(
                  onPressed: widget.monitorController.refreshHealth,
                  icon: const Icon(Icons.refresh, size: 16),
                  label: const Text('Refresh'),
                ),
              ],
            ),
            const SizedBox(height: 14),
            const _InfoRow(
              label: 'API Endpoint',
              value: 'http://127.0.0.1:47621/api/v1',
            ),
            if (health != null) ...[
              _InfoRow(label: 'Service Version', value: health.version),
              _InfoRow(
                label: 'Uptime',
                value: Formatters.uptime(health.uptimeSecs),
              ),
              _InfoRow(
                label: 'Data Directory',
                value: health.dataDir.isNotEmpty
                    ? health.dataDir
                    : 'Default AppData',
              ),
              _InfoRow(
                label: 'System 1s Samples',
                value: Formatters.count(health.sys1sRows),
              ),
              _InfoRow(
                label: 'App 1s Samples',
                value: Formatters.count(health.app1sRows),
              ),
              _InfoRow(
                label: 'Tracked Binaries',
                value: Formatters.count(health.binaryCount),
              ),
              _InfoRow(
                label: 'Security Events',
                value: Formatters.count(health.eventCount),
              ),
              const SizedBox(height: 8),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 180,
                    child: Text(
                      'Active Modules',
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Wrap(
                      spacing: 6,
                      runSpacing: 6,
                      children: health.activeModules
                          .map(
                            (m) => Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 8,
                                vertical: 3,
                              ),
                              decoration: BoxDecoration(
                                color: theme.colorScheme.primary
                                    .withValues(alpha: 0.12),
                                borderRadius: BorderRadius.circular(6),
                              ),
                              child: Text(
                                m,
                                style: TextStyle(
                                  fontSize: 11,
                                  fontWeight: FontWeight.w600,
                                  color: theme.colorScheme.primary,
                                ),
                              ),
                            ),
                          )
                          .toList(),
                    ),
                  ),
                ],
              ),
            ] else
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  widget.monitorController.lastError ??
                      'Waiting for OpenControl service on 127.0.0.1:47621...',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ),
          ],
        ),
      ),
    ),
        const SizedBox(height: 16),
        _ServicePrivilegesCard(
          settings: widget.settingsController,
          health: health,
        ),
      ],
    );
  }

  static const _rustCredits = [
    ('axum', 'HTTP & WebSocket API server', 'MIT'),
    ('tokio', 'Asynchronous runtime', 'MIT'),
    ('rusqlite + SQLite', 'Embedded WAL time-series & event DB', 'MIT / Public Domain'),
    ('sysinfo', 'System CPU, memory, disk & process metrics', 'MIT'),
    ('windows-rs', 'User-mode Win32 API bindings', 'MIT OR Apache-2.0'),
    ('serde / serde_json', 'Configuration & wire serialization', 'MIT OR Apache-2.0'),
    ('sha2 / hex', 'SHA-256 binary digest verification', 'MIT OR Apache-2.0'),
    ('png', 'Application icon PNG encoding', 'MIT OR Apache-2.0'),
    ('sentry', 'Optional anonymous error reporting', 'Apache-2.0'),
    ('chrono / clap / tracing', 'Timestamps, CLI flags & diagnostics', 'MIT / Apache-2.0'),
    ('zstd', 'Fast compression of older app history', 'MIT / BSD-3-Clause'),
    ('Slint', 'Lite / Gaming Desktop UI (crates/opencontrol-lite)', 'GPL-3.0-only'),
  ];

  static const _dartCredits = [
    ('Flutter', 'Cross-platform UI framework & Windows runner', 'BSD-3-Clause'),
    ('http', 'Local REST client & GitHub release checks', 'BSD-3-Clause'),
    ('web_socket_channel', 'Live WebSocket telemetry stream', 'BSD-3-Clause'),
    ('intl', 'Date, time & number formatting', 'BSD-3-Clause'),
    ('material_ui', 'Material Design widget library', 'BSD-3-Clause'),
    ('sentry', 'Optional anonymous UI error reporting', 'MIT'),
    ('Inno Setup', 'Custom Windows x64 installer packaging', 'Inno Setup License'),
  ];

  Widget _buildAboutSection(ThemeData theme) {
    final accent = theme.colorScheme.primary;
    final settings = widget.settingsController;
    final updateInfo = _updateResult?.info;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    OpenControlLogo(size: 40, color: accent),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'OpenControl v$kAppVersion',
                            style: theme.textTheme.titleMedium?.copyWith(
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            '100% Free and Open-Source (GNU GPL v3.0) Windows system monitor, privacy watcher, and application controller.',
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: theme.colorScheme.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
                const Divider(height: 24),
                Text(
                  'GitHub Auto-Updates',
                  style: theme.textTheme.titleSmall?.copyWith(
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(height: 10),
                _SettingSwitchRow(
                  icon: Icons.system_update_alt_rounded,
                  title: 'Check for updates automatically',
                  subtitle:
                      'Query GitHub Releases on startup for newer installer or portable builds',
                  value: settings.autoCheckUpdates,
                  onChanged: settings.setAutoCheckUpdates,
                ),
                const SizedBox(height: 12),
                Row(
                  children: [
                    Expanded(
                      child: TextField(
                        controller: _repoCtrl,
                        decoration: const InputDecoration(
                          labelText: 'GitHub Repository (owner/repo)',
                          hintText: kDefaultGithubRepo,
                        ),
                        onSubmitted: (_) => _checkForUpdates(),
                      ),
                    ),
                    const SizedBox(width: 10),
                    FilledButton.tonalIcon(
                      onPressed: _checkingUpdate ? null : _checkForUpdates,
                      icon: _checkingUpdate
                          ? const SizedBox(
                              width: 14,
                              height: 14,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            )
                          : const Icon(Icons.refresh_rounded, size: 16),
                      label: Text(
                        _checkingUpdate ? 'Checking...' : 'Check for Updates',
                      ),
                    ),
                  ],
                ),
                if (_updateResult != null) ...[
                  const SizedBox(height: 12),
                  if (_updateResult!.error != null)
                    Text(
                      _updateResult!.error!,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: Colors.amber,
                      ),
                    )
                  else if (_updateResult!.hasUpdate && updateInfo != null)
                    Container(
                      padding: const EdgeInsets.all(12),
                      decoration: BoxDecoration(
                        color: accent.withValues(alpha: 0.10),
                        borderRadius: BorderRadius.circular(10),
                        border: Border.all(
                          color: accent.withValues(alpha: 0.35),
                        ),
                      ),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Row(
                            children: [
                              Icon(Icons.new_releases_outlined,
                                  size: 18, color: accent),
                              const SizedBox(width: 8),
                              Expanded(
                                child: Text(
                                  'Update available: ${updateInfo.latestVersion} (${updateInfo.assetName})',
                                  style: theme.textTheme.labelLarge?.copyWith(
                                    fontWeight: FontWeight.w700,
                                  ),
                                ),
                              ),
                              FilledButton.icon(
                                onPressed: _downloadingUpdate
                                    ? null
                                    : () => _downloadAndInstall(updateInfo),
                                icon: const Icon(Icons.download_rounded,
                                    size: 16),
                                label: Text(
                                  _downloadingUpdate
                                      ? 'Downloading...'
                                      : (updateInfo.isInstaller
                                          ? 'Download & Install'
                                          : 'Download ZIP'),
                                ),
                              ),
                            ],
                          ),
                          if (_downloadingUpdate) ...[
                            const SizedBox(height: 8),
                            LinearProgressIndicator(value: _downloadProgress),
                          ],
                          if (_downloadError != null) ...[
                            const SizedBox(height: 6),
                            Text(
                              _downloadError!,
                              style: theme.textTheme.bodySmall?.copyWith(
                                color: Colors.redAccent,
                              ),
                            ),
                          ],
                        ],
                      ),
                    )
                  else
                    Row(
                      children: [
                        const Icon(
                          Icons.check_circle_outline,
                          size: 16,
                          color: Color(0xFF10B981),
                        ),
                        const SizedBox(width: 6),
                        Text(
                          'You are running the latest version (v$kAppVersion).',
                          style: theme.textTheme.bodySmall?.copyWith(
                            color: const Color(0xFF10B981),
                          ),
                        ),
                      ],
                    ),
                ],
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Open-Source Libraries & Credits',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'OpenControl is made possible by these open-source projects:',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 14),
                Text(
                  'Rust Backend Crates',
                  style: theme.textTheme.labelMedium?.copyWith(
                    fontWeight: FontWeight.w700,
                    color: accent,
                  ),
                ),
                const SizedBox(height: 6),
                for (final item in _rustCredits)
                  _CreditRow(
                    name: item.$1,
                    purpose: item.$2,
                    license: item.$3,
                  ),
                const SizedBox(height: 14),
                Text(
                  'Flutter UI & Packaging',
                  style: theme.textTheme.labelMedium?.copyWith(
                    fontWeight: FontWeight.w700,
                    color: accent,
                  ),
                ),
                const SizedBox(height: 6),
                for (final item in _dartCredits)
                  _CreditRow(
                    name: item.$1,
                    purpose: item.$2,
                    license: item.$3,
                  ),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

class _CreditRow extends StatelessWidget {
  const _CreditRow({
    required this.name,
    required this.purpose,
    required this.license,
  });

  final String name;
  final String purpose;
  final String license;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        children: [
          SizedBox(
            width: 170,
            child: Text(
              name,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall?.copyWith(
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          Expanded(
            child: Text(
              purpose,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          const SizedBox(width: 8),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
            decoration: BoxDecoration(
              color: theme.colorScheme.onSurface.withValues(alpha: 0.06),
              borderRadius: BorderRadius.circular(5),
            ),
            child: Text(
              license,
              style: TextStyle(
                fontSize: 10,
                fontWeight: FontWeight.w600,
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _SectionTabButton extends StatelessWidget {
  const _SectionTabButton({
    required this.label,
    required this.icon,
    required this.selected,
    required this.accent,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final bool selected;
  final Color accent;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return InkWell(
      borderRadius: BorderRadius.circular(7),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 100),
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
        decoration: BoxDecoration(
          color: selected ? accent.withValues(alpha: 0.16) : Colors.transparent,
          borderRadius: BorderRadius.circular(7),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              icon,
              size: 15,
              color: selected ? accent : theme.colorScheme.onSurfaceVariant,
            ),
            const SizedBox(width: 6),
            Text(
              label,
              style: theme.textTheme.labelMedium?.copyWith(
                fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                color: selected ? accent : theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ],
        ),
      ),
    );
  }

}

class _SettingSwitchRow extends StatelessWidget {
  const _SettingSwitchRow({
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return _SettingControlRow(
      icon: icon,
      title: title,
      subtitle: subtitle,
      control: Switch(value: value, onChanged: onChanged),
    );
  }
}

class _SettingControlRow extends StatelessWidget {
  const _SettingControlRow({
    required this.icon,
    required this.title,
    required this.subtitle,
    required this.control,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final Widget control;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Row(
      children: [
        Container(
          width: 34,
          height: 34,
          decoration: BoxDecoration(
            color: theme.colorScheme.onSurface.withValues(alpha: 0.05),
            borderRadius: BorderRadius.circular(8),
          ),
          alignment: Alignment.center,
          child: Icon(
            icon,
            size: 18,
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                title,
                style: theme.textTheme.bodyMedium?.copyWith(
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                subtitle,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ],
          ),
        ),
        const SizedBox(width: 12),
        control,
      ],
    );
  }
}

class _RuleRow extends StatelessWidget {
  const _RuleRow({required this.rule});

  final AppRule rule;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final Color badgeColor = switch (rule.action) {
      'disable' => Colors.redAccent,
      'block_network' => Colors.amber,
      _ => theme.colorScheme.primary,
    };
    return Row(
      children: [
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                rule.name,
                style: theme.textTheme.bodyMedium?.copyWith(
                  fontWeight: FontWeight.w600,
                ),
              ),
              if (rule.binaryPath != null)
                Text(
                  rule.binaryPath!,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontFamily: 'Consolas',
                    fontSize: 11,
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
            ],
          ),
        ),
        const SizedBox(width: 10),
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
          decoration: BoxDecoration(
            color: badgeColor.withValues(alpha: 0.14),
            borderRadius: BorderRadius.circular(6),
          ),
          child: Text(
            rule.action,
            style: TextStyle(
              color: badgeColor,
              fontSize: 11,
              fontWeight: FontWeight.w700,
            ),
          ),
        ),
      ],
    );
  }
}

class _InfoRow extends StatelessWidget {
  const _InfoRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 5),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 180,
            child: Text(
              label,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          Expanded(
            child: SelectableText(
              value,
              style: theme.textTheme.bodyMedium?.copyWith(
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _ThemePreviewCard extends StatelessWidget {
  const _ThemePreviewCard({
    required this.preset,
    required this.selected,
    required this.onTap,
  });

  final AppThemePreset preset;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isLight = preset.brightness == Brightness.light;
    final textColor = isLight ? const Color(0xFF0F172A) : Colors.white;
    final subColor =
        isLight ? const Color(0xFF64748B) : const Color(0xFF94A3B8);

    return InkWell(
      borderRadius: BorderRadius.circular(12),
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        width: 196,
        padding: const EdgeInsets.all(12),
        decoration: BoxDecoration(
          color: preset.scaffoldBg,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(
            color: selected ? theme.colorScheme.primary : preset.borderColor,
            width: selected ? 2 : 1,
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Container(
              height: 36,
              padding: const EdgeInsets.all(6),
              decoration: BoxDecoration(
                color: preset.cardBg,
                borderRadius: BorderRadius.circular(7),
                border: Border.all(color: preset.borderColor),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Container(
                      height: 8,
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(4),
                        gradient: LinearGradient(
                          colors: [
                            preset.defaultAccent.color,
                            preset.midHeat,
                            preset.peakHeat,
                          ],
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(width: 8),
                  if (selected)
                    Icon(
                      Icons.check_circle,
                      size: 16,
                      color: theme.colorScheme.primary,
                    )
                  else
                    Container(
                      width: 14,
                      height: 14,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: preset.defaultAccent.color,
                      ),
                    ),
                ],
              ),
            ),
            const SizedBox(height: 10),
            Text(
              preset.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: textColor,
                fontSize: 13,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(height: 2),
            Text(
              preset.subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: subColor,
                fontSize: 11,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

extension _DevicesSettingsSection on _SettingsScreenState {
  Future<void> _renameDevice(
    BuildContext context, {
    required String aliasKey,
    required String hardwareLabel,
  }) async {
    final settings = widget.settingsController;
    final currentAlias = settings.deviceAlias(aliasKey);
    final result = await showDialog<(String, String?)>(
      context: context,
      builder: (_) => _SettingsRenameDeviceDialog(
        hardwareLabel: hardwareLabel,
        initialAlias: currentAlias,
      ),
    );
    if (result == null) return;
    final (action, value) = result;
    bool ok = true;
    if (action == 'save') {
      ok = await settings.setDeviceAlias(aliasKey, value);
    } else if (action == 'reset') {
      ok = await settings.setDeviceAlias(aliasKey, null);
    }
    if (!ok && context.mounted) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            'Failed to save device alias: ${settings.lastSaveError ?? 'write error'}',
          ),
          action: SnackBarAction(
            label: 'Retry',
            onPressed: () {
              settings.setDeviceAlias(
                aliasKey,
                action == 'reset' ? null : value,
              );
            },
          ),
        ),
      );
    }
  }

  Widget _buildDevicesSection(ThemeData theme) {
    final settings = widget.settingsController;
    final monitor = widget.monitorController;
    final accent = theme.colorScheme.primary;
    final liveDisks = {for (final d in monitor.allLiveDisks) d.diskId: d};
    final liveIfs = {for (final n in monitor.allLiveInterfaces) n.ifId: n};
    final diskIds = monitor.allKnownDiskIds;
    final ifIds = monitor.allKnownIfIds;

    final filterDriverIds = ifIds.where((id) {
      final kind = liveIfs[id]?.ifKind;
      if (kind != null) return kind == 'filter';
      return id.contains('Filter Driver') || id.contains('Packet Driver');
    }).toList();
    final hasVisibleFilterDrivers = filterDriverIds.any(
      (id) => !settings.isInterfaceHidden(id),
    );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'Per-Device Telemetry',
                  style: theme.textTheme.titleMedium?.copyWith(
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  'Toggle individual physical disks, RAID arrays, and network interfaces. '
                  'Disabled devices are hidden from Monitor and stop recording history to SQLite.',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 14),
                _SettingSwitchRow(
                  icon: Icons.device_hub_outlined,
                  title: 'Enable per-disk & per-network metrics',
                  subtitle: settings.perDeviceMetrics
                      ? 'Collecting live and historical stats for enabled devices'
                      : 'Disabled — zero extra collection or database writes',
                  value: settings.perDeviceMetrics,
                  onChanged: settings.setPerDeviceMetrics,
                ),
                const SizedBox(height: 10),
                Row(
                  children: [
                    Icon(
                      Icons.info_outline_rounded,
                      size: 14,
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        'Monitor shows only currently live devices; recently seen devices from history also appear here so you can rename or hide them.',
                        style: theme.textTheme.labelSmall?.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ),
                  ],
                ),
                if (settings.perDeviceSyncFailed) ...[
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      Icon(
                        Icons.sync_problem_rounded,
                        size: 14,
                        color: theme.colorScheme.error,
                      ),
                      const SizedBox(width: 6),
                      Expanded(
                        child: Text(
                          'Device settings pending sync with service: ${settings.perDeviceSyncError ?? 'connection error'}',
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: theme.textTheme.labelSmall?.copyWith(
                            color: theme.colorScheme.error,
                          ),
                        ),
                      ),
                      TextButton(
                        onPressed: settings.retryPerDeviceSync,
                        child: const Text('Retry'),
                      ),
                    ],
                  ),
                ],
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            'Physical Disks & RAID Arrays',
                            style: theme.textTheme.titleMedium?.copyWith(
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            'Show or hide individual drives and detected RAID arrays',
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: theme.colorScheme.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (settings.excludedDisks.isNotEmpty)
                      TextButton.icon(
                        onPressed: settings.showAllDisks,
                        icon: const Icon(Icons.visibility_outlined, size: 15),
                        label: Text(
                          'Show All (${settings.excludedDisks.length} hidden)',
                        ),
                      ),
                  ],
                ),
                const SizedBox(height: 14),
                if (!settings.perDeviceMetrics)
                  Text(
                    'Turn on per-device metrics above to discover and manage disks.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  )
                else if (diskIds.isEmpty)
                  Text(
                    'Waiting for disk telemetry from service...',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  )
                else
                  for (var i = 0; i < diskIds.length; i++) ...[
                    if (i > 0) const Divider(height: 16),
                    Builder(
                      builder: (ctx) {
                        final id = diskIds[i];
                        final live = liveDisks[id];
                        final hardwareLabel = monitor.diskLabelFor(id);
                        final alias = settings.deviceAlias('disk:$id');
                        final enabled = !settings.isDiskHidden(id);
                        final isVirtual = live?.isRaidVirtual ?? false;
                        final raidGroup = live?.raidGroup;
                        final rateText = live != null
                            ? 'R ${Formatters.bps(live.readBps)} · W ${Formatters.bps(live.writeBps)}'
                            : 'Recent history only (not currently live)';
                        final subtitle = alias != null && alias.isNotEmpty
                            ? '$hardwareLabel · $rateText'
                            : rateText;
                        return _DeviceConfigRow(
                          icon: isVirtual
                              ? Icons.layers_outlined
                              : Icons.disc_full_outlined,
                          title: alias != null && alias.isNotEmpty
                              ? alias
                              : hardwareLabel,
                          subtitle: subtitle,
                          badge: raidGroup != null ? 'RAID' : null,
                          accent: accent,
                          enabled: enabled,
                          onRename: () => _renameDevice(
                            ctx,
                            aliasKey: 'disk:$id',
                            hardwareLabel: hardwareLabel,
                          ),
                          onToggle: (v) => settings.setDiskExcluded(id, !v),
                        );
                      },
                    ),
                  ],
              ],
            ),
          ),
        ),
        const SizedBox(height: 16),
        Card(
          child: Padding(
            padding: const EdgeInsets.all(18),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                LayoutBuilder(
                  builder: (ctx, constraints) {
                    final heading = Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          'Network Interfaces',
                          style: theme.textTheme.titleMedium?.copyWith(
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(height: 2),
                        Text(
                          'Hide virtual packet/filter drivers or unused adapters',
                          style: theme.textTheme.bodySmall?.copyWith(
                            color: theme.colorScheme.onSurfaceVariant,
                          ),
                        ),
                      ],
                    );

                    final actions = <Widget>[
                      if (hasVisibleFilterDrivers)
                        OutlinedButton.icon(
                          onPressed: () {
                            final merged = {
                              ...settings.excludedInterfaces,
                              ...filterDriverIds,
                            };
                            settings.setExcludedInterfaces(merged);
                          },
                          icon: const Icon(
                            Icons.filter_alt_off_outlined,
                            size: 15,
                          ),
                          label: const Text('Hide Filter Drivers'),
                        ),
                      if (settings.excludedInterfaces.isNotEmpty)
                        TextButton.icon(
                          onPressed: settings.showAllInterfaces,
                          icon:
                              const Icon(Icons.visibility_outlined, size: 15),
                          label: Text(
                            'Show All (${settings.excludedInterfaces.length} hidden)',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                    ];

                    if (constraints.maxWidth < 640) {
                      return Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          heading,
                          if (actions.isNotEmpty) ...[
                            const SizedBox(height: 10),
                            Wrap(
                              spacing: 8,
                              runSpacing: 6,
                              children: actions,
                            ),
                          ],
                        ],
                      );
                    }

                    return Row(
                      children: [
                        Expanded(child: heading),
                        if (actions.isNotEmpty) ...[
                          const SizedBox(width: 8),
                          Flexible(
                            child: Wrap(
                              spacing: 8,
                              runSpacing: 6,
                              alignment: WrapAlignment.end,
                              children: actions,
                            ),
                          ),
                        ],
                      ],
                    );
                  },
                ),
                const SizedBox(height: 14),
                if (!settings.perDeviceMetrics)
                  Text(
                    'Turn on per-device metrics above to discover and manage network interfaces.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  )
                else if (ifIds.isEmpty)
                  Text(
                    'Waiting for network interface telemetry from service...',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  )
                else
                  ...() {
                    final ifIdSet = ifIds.toSet();
                    final childrenByParent = <String, List<String>>{};
                    final roots = <String>[];
                    for (final id in ifIds) {
                      final parent = liveIfs[id]?.parentIfId;
                      if (parent != null && ifIdSet.contains(parent)) {
                        childrenByParent.putIfAbsent(parent, () => []).add(id);
                      } else {
                        roots.add(id);
                      }
                    }

                    final ordered = <(String id, bool isChild)>[];
                    for (final root in roots) {
                      ordered.add((root, false));
                      for (final child in childrenByParent[root] ?? const <String>[]) {
                        ordered.add((child, true));
                      }
                    }

                    return <Widget>[
                      for (var i = 0; i < ordered.length; i++) ...[
                        if (i > 0) const Divider(height: 16),
                        Builder(
                          builder: (ctx) {
                            final (id, isChild) = ordered[i];
                            final live = liveIfs[id];
                            final hardwareLabel = monitor.ifLabelFor(id);
                            final alias = settings.deviceAlias('net:$id');
                            final enabled = !settings.isInterfaceHidden(id);
                            final desc = live?.description;
                            final kind = live?.ifKind;
                            final badge = switch (kind) {
                              'physical' => 'PHYSICAL',
                              'virtual' => 'VIRTUAL',
                              'filter' => 'FILTER',
                              _ => null,
                            };
                            final IconData icon;
                            if (kind == 'filter') {
                              icon = Icons.filter_alt_outlined;
                            } else if (kind == 'virtual') {
                              icon = Icons.hub_outlined;
                            } else if (id.toLowerCase().contains('wi-fi') ||
                                id.toLowerCase().contains('wifi')) {
                              icon = Icons.wifi;
                            } else {
                              icon = Icons.settings_ethernet;
                            }
                            final rateText = live != null
                                ? '↓ ${Formatters.bps(live.rxBps)} · ↑ ${Formatters.bps(live.txBps)}'
                                : 'Recent history only (not currently live)';
                            final parts = <String>[
                              if (alias != null && alias.isNotEmpty)
                                hardwareLabel,
                              if (desc != null &&
                                  desc.isNotEmpty &&
                                  desc != hardwareLabel)
                                desc,
                              rateText,
                            ];
                            return Padding(
                              padding: EdgeInsets.only(left: isChild ? 20 : 0),
                              child: _DeviceConfigRow(
                                icon: icon,
                                title: alias != null && alias.isNotEmpty
                                    ? alias
                                    : hardwareLabel,
                                subtitle: parts.join(' · '),
                                badge: badge,
                                accent: accent,
                                enabled: enabled,
                                onRename: () => _renameDevice(
                                  ctx,
                                  aliasKey: 'net:$id',
                                  hardwareLabel: desc != null && desc.isNotEmpty
                                      ? '$hardwareLabel — $desc'
                                      : hardwareLabel,
                                ),
                                onToggle: (v) =>
                                    settings.setInterfaceExcluded(id, !v),
                              ),
                            );
                          },
                        ),
                      ],
                    ];
                  }(),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

class _DeviceConfigRow extends StatelessWidget {
  const _DeviceConfigRow({
    required this.icon,
    required this.title,
    required this.subtitle,
    this.badge,
    required this.accent,
    required this.enabled,
    required this.onRename,
    required this.onToggle,
  });

  final IconData icon;
  final String title;
  final String subtitle;
  final String? badge;
  final Color accent;
  final bool enabled;
  final VoidCallback onRename;
  final ValueChanged<bool> onToggle;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    return Opacity(
      opacity: enabled ? 1.0 : 0.62,
      child: Row(
        children: [
          Icon(icon, size: 18, color: enabled ? accent : muted),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodyMedium?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    if (badge != null) ...[
                      const SizedBox(width: 6),
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 6,
                          vertical: 1,
                        ),
                        decoration: BoxDecoration(
                          color: accent.withValues(alpha: 0.16),
                          borderRadius: BorderRadius.circular(4),
                        ),
                        child: Text(
                          badge!,
                          style: TextStyle(
                            fontSize: 9.5,
                            fontWeight: FontWeight.w700,
                            color: accent,
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodySmall?.copyWith(color: muted),
                ),
              ],
            ),
          ),
          const SizedBox(width: 8),
          IconButton(
            onPressed: onRename,
            tooltip: 'Rename device',
            icon: const Icon(Icons.edit_outlined, size: 16),
            visualDensity: VisualDensity.compact,
          ),
          const SizedBox(width: 4),
          Switch(value: enabled, onChanged: onToggle),
        ],
      ),
    );
  }
}

class _SettingsRenameDeviceDialog extends StatefulWidget {
  const _SettingsRenameDeviceDialog({
    required this.hardwareLabel,
    required this.initialAlias,
  });

  final String hardwareLabel;
  final String? initialAlias;

  @override
  State<_SettingsRenameDeviceDialog> createState() =>
      _SettingsRenameDeviceDialogState();
}

class _SettingsRenameDeviceDialogState
    extends State<_SettingsRenameDeviceDialog> {
  late final TextEditingController _ctrl;

  @override
  void initState() {
    super.initState();
    _ctrl = TextEditingController(text: widget.initialAlias ?? '');
  }

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final hasExisting =
        widget.initialAlias != null && widget.initialAlias!.isNotEmpty;
    return AlertDialog(
      title: const Text('Rename Device'),
      content: SizedBox(
        width: 380,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              widget.hardwareLabel,
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                    color: Theme.of(context).colorScheme.onSurfaceVariant,
                  ),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _ctrl,
              autofocus: true,
              decoration: const InputDecoration(
                labelText: 'Custom alias',
                hintText: 'e.g. OS NVMe, Games HDD, Home Wi-Fi',
              ),
              onSubmitted: (_) =>
                  Navigator.of(context).pop(('save', _ctrl.text)),
            ),
          ],
        ),
      ),
      actions: [
        if (hasExisting)
          TextButton(
            onPressed: () => Navigator.of(context).pop(('reset', null)),
            child: const Text('Reset'),
          ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        FilledButton(
          onPressed: () => Navigator.of(context).pop(('save', _ctrl.text)),
          child: const Text('Save'),
        ),
      ],
    );
  }
}

class _EtwAttributionRow extends StatelessWidget {
  const _EtwAttributionRow({
    required this.settings,
    required this.health,
  });

  final SettingsController settings;
  final HealthStatus? health;

  Future<void> _onToggle(BuildContext context, bool nextValue) async {
    if (!nextValue) {
      await settings.setEtwPerDeviceAttribution(false);
      return;
    }

    final isElevated = health?.isElevated ?? false;
    if (isElevated) {
      await settings.setEtwPerDeviceAttribution(true);
      return;
    }

    final confirm = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Enable Admin Per-Device Attribution?'),
        content: const SizedBox(
          width: 400,
          child: Text(
            'Per-process Disk and Network attribution uses Windows ETW kernel '
            'tracing, which requires Administrator privileges.\n\n'
            'OpenControl will prompt for UAC permission to restart its '
            'background service elevated. The UI window stays open.',
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Restart Service as Admin'),
          ),
        ],
      ),
    );
    if (confirm != true || !context.mounted) return;

    await settings.setEtwPerDeviceAttribution(true);
    final elevated = await settings.restartServiceElevated();
    if (!elevated && context.mounted) {
      await settings.setEtwPerDeviceAttribution(false);
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          const SnackBar(
            content: Text(
              'Admin elevation was cancelled or unavailable; reverted to standard mode.',
            ),
          ),
        );
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isElevated = health?.isElevated ?? false;
    final etwActive = health?.etwActive ?? false;
    final statusColor = etwActive
        ? const Color(0xFF10B981)
        : (isElevated ? theme.colorScheme.primary : Colors.amber);
    final statusLabel = etwActive
        ? 'Active (Admin)'
        : (isElevated ? 'Elevated' : 'Requires Admin');

    return Container(
      margin: const EdgeInsets.only(left: 24),
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: theme.colorScheme.onSurface.withValues(alpha: 0.03),
        borderRadius: BorderRadius.circular(10),
        border: Border.all(
          color: theme.dividerTheme.color ?? theme.colorScheme.outlineVariant,
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Icon(
                Icons.admin_panel_settings_outlined,
                size: 18,
                color: theme.colorScheme.onSurfaceVariant,
              ),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            'Per-process Disk & Network attribution (ETW)',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: theme.textTheme.bodyMedium?.copyWith(
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 7,
                            vertical: 2,
                          ),
                          decoration: BoxDecoration(
                            color: statusColor.withValues(alpha: 0.14),
                            borderRadius: BorderRadius.circular(5),
                          ),
                          child: Text(
                            statusLabel,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: theme.textTheme.labelSmall?.copyWith(
                              fontSize: 10.5,
                              fontWeight: FontWeight.w600,
                              color: statusColor,
                            ),
                          ),
                        ),
                      ],
                    ),
                    const SizedBox(height: 2),
                    Text(
                      'Attributes individual drive & interface I/O to specific processes (requires UAC)',
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(width: 12),
              if (settings.restartingService)
                const SizedBox(
                  width: 20,
                  height: 20,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              else
                Switch(
                  value: settings.etwPerDeviceAttribution,
                  onChanged: (v) => _onToggle(context, v),
                ),
            ],
          ),
          if (settings.etwPerDeviceAttribution && !isElevated) ...[
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: OutlinedButton.icon(
                onPressed: settings.restartingService
                    ? null
                    : () => settings.restartServiceElevated(),
                icon: const Icon(Icons.security_rounded, size: 15),
                label: const Text('Restart Service as Admin'),
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _ServicePrivilegesCard extends StatelessWidget {
  const _ServicePrivilegesCard({
    required this.settings,
    required this.health,
  });

  final SettingsController settings;
  final HealthStatus? health;

  Future<void> _onRunAsAdmin(BuildContext context) async {
    final ok = await settings.restartServiceElevated();
    if (!context.mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(
          ok
              ? 'OpenControl service is now running as Administrator.'
              : 'Admin elevation was cancelled or failed.',
        ),
      ),
    );
  }

  Future<void> _onInstallAutoAdmin(BuildContext context) async {
    final confirm = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text('Install Auto-Admin Service?'),
        content: const SizedBox(
          width: 420,
          child: Text(
            'Registers a Windows Task Scheduler entry ("OpenControlService") '
            'with HighestAvailable privileges so the background service starts '
            'elevated automatically without prompting for UAC every time.\n\n'
            'You will see one UAC prompt now to register the task.',
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Install'),
          ),
        ],
      ),
    );
    if (confirm != true || !context.mounted) return;

    final ok = await settings.installElevatedServiceTask();
    if (!context.mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(
          ok
              ? 'Auto-Admin service task installed.'
              : 'Failed to install Auto-Admin service task.',
        ),
      ),
    );
  }

  Future<void> _onUninstallAutoAdmin(BuildContext context) async {
    final ok = await settings.uninstallElevatedServiceTask();
    if (!context.mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(
          ok
              ? 'Auto-Admin service task removed.'
              : 'Failed to remove Auto-Admin service task.',
        ),
      ),
    );
  }

  Widget _chip(ThemeData theme, String label, Color color) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(
        label,
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: theme.textTheme.labelSmall?.copyWith(
          color: color,
          fontWeight: FontWeight.w600,
          fontSize: 11,
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isElevated = health?.isElevated ?? false;
    final etwActive = health?.etwActive ?? false;
    final taskInstalled = settings.serviceTaskInstalled;
    final busy = settings.restartingService || settings.installingService;

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(18),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                Icon(
                  Icons.admin_panel_settings_outlined,
                  size: 20,
                  color: theme.colorScheme.primary,
                ),
                const SizedBox(width: 8),
                Flexible(
                  child: Text(
                    'Service Privileges & Auto-Admin',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleMedium?.copyWith(
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 6),
            Text(
              'Running the background service as Administrator enables kernel ETW per-device app attribution and process controls for elevated apps without elevating the UI window.',
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 6,
              children: [
                _chip(
                  theme,
                  isElevated ? 'Running as Admin' : 'Standard User',
                  isElevated ? const Color(0xFF10B981) : Colors.amber,
                ),
                if (etwActive)
                  _chip(theme, 'ETW Active', const Color(0xFF10B981)),
                if (taskInstalled)
                  _chip(
                    theme,
                    'Auto-Admin Installed',
                    theme.colorScheme.primary,
                  ),
              ],
            ),
            const SizedBox(height: 14),
            Wrap(
              spacing: 10,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                if (!isElevated)
                  FilledButton.tonalIcon(
                    onPressed: busy ? null : () => _onRunAsAdmin(context),
                    icon: const Icon(Icons.security_rounded, size: 16),
                    label: const Text('Run Service as Admin'),
                  ),
                if (!taskInstalled)
                  OutlinedButton.icon(
                    onPressed:
                        busy ? null : () => _onInstallAutoAdmin(context),
                    icon: const Icon(Icons.verified_user_outlined, size: 16),
                    label: const Text('Install Auto-Admin Service'),
                  )
                else
                  OutlinedButton.icon(
                    onPressed:
                        busy ? null : () => _onUninstallAutoAdmin(context),
                    icon: const Icon(Icons.delete_outline_rounded, size: 16),
                    label: const Text('Uninstall Auto-Admin Service'),
                  ),
                if (busy)
                  const SizedBox(
                    width: 16,
                    height: 16,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
