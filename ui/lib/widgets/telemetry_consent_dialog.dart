import 'package:material_ui/material_ui.dart';

import '../services/error_reporting_service.dart';
import '../state/settings_controller.dart';
import 'opencontrol_logo.dart';

Future<void> showTelemetryConsentDialog(
  BuildContext context,
  SettingsController settings,
) async {
  var showPreview = false;

  await showDialog<void>(
    context: context,
    barrierDismissible: false,
    builder: (ctx) => StatefulBuilder(
      builder: (ctx, setState) {
        final theme = Theme.of(ctx);
        final accent = theme.colorScheme.primary;
        return AlertDialog(
          title: Row(
            children: [
              OpenControlLogo(size: 28, color: accent),
              const SizedBox(width: 10),
              const Expanded(
                child: Text(
                  'Anonymous Error Reporting (Optional)',
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
          ),
          content: SizedBox(
            width: 500,
            child: SingleChildScrollView(
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Help improve OpenControl by sharing anonymous error reports. '
                    'This is 100% optional and can be changed anytime in Settings.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  _ConsentPoint(
                    icon: Icons.data_object_rounded,
                    title: 'What data it collects',
                    body:
                        'App version, component (ui or service), Windows OS & x64 arch, and redacted error messages/stack traces (C:\\Users\\<redacted>). Never collects usernames, PC hostnames, IPs, running apps, or usage analytics.',
                    accent: accent,
                  ),
                  const SizedBox(height: 10),
                  _ConsentPoint(
                    icon: Icons.bolt_rounded,
                    title: 'When it collects',
                    body:
                        'Only when an error or crash occurs (including non-fatal runtime errors). Zero background pings or session tracking.',
                    accent: accent,
                  ),
                  const SizedBox(height: 10),
                  _ConsentPoint(
                    icon: Icons.lock_outline_rounded,
                    title: 'Where it sends',
                    body:
                        'Over HTTPS to the project’s Sentry error collector only if you opt in below.',
                    accent: accent,
                  ),
                  const SizedBox(height: 12),
                  InkWell(
                    borderRadius: BorderRadius.circular(6),
                    onTap: () => setState(() => showPreview = !showPreview),
                    child: Padding(
                      padding: const EdgeInsets.symmetric(vertical: 4),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(
                            showPreview
                                ? Icons.keyboard_arrow_up_rounded
                                : Icons.keyboard_arrow_down_rounded,
                            size: 18,
                            color: accent,
                          ),
                          const SizedBox(width: 4),
                          Text(
                            showPreview
                                ? 'Hide sample error report'
                                : 'Preview sample error report',
                            style: TextStyle(
                              color: accent,
                              fontSize: 12,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                  if (showPreview) ...[
                    const SizedBox(height: 6),
                    Container(
                      width: double.infinity,
                      padding: const EdgeInsets.all(10),
                      decoration: BoxDecoration(
                        color: theme.scaffoldBackgroundColor,
                        borderRadius: BorderRadius.circular(8),
                        border: Border.all(
                          color: theme.dividerTheme.color ?? Colors.white12,
                        ),
                      ),
                      child: SelectableText(
                        ErrorReportingService.samplePayloadJson(),
                        style: const TextStyle(
                          fontFamily: 'Consolas',
                          fontSize: 11,
                        ),
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
          actions: [
            OutlinedButton(
              onPressed: () async {
                await settings.setAnonymousErrorReporting(
                  false,
                  markPrompted: true,
                );
                if (ctx.mounted) Navigator.of(ctx).pop();
              },
              child: const Text('No Thanks (Keep Off)'),
            ),
            FilledButton(
              onPressed: () async {
                await settings.setAnonymousErrorReporting(
                  true,
                  markPrompted: true,
                );
                if (ctx.mounted) Navigator.of(ctx).pop();
              },
              child: const Text('Enable Anonymous Error Reports'),
            ),
          ],
        );
      },
    ),
  );
}

class _ConsentPoint extends StatelessWidget {
  const _ConsentPoint({
    required this.icon,
    required this.title,
    required this.body,
    required this.accent,
  });

  final IconData icon;
  final String title;
  final String body;
  final Color accent;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Container(
          width: 26,
          height: 26,
          decoration: BoxDecoration(
            color: accent.withValues(alpha: 0.12),
            borderRadius: BorderRadius.circular(6),
          ),
          alignment: Alignment.center,
          child: Icon(icon, size: 15, color: accent),
        ),
        const SizedBox(width: 10),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                title,
                style: theme.textTheme.labelMedium?.copyWith(
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                body,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}
