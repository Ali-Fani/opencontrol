import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

/// Custom vector brand mark for OpenControl: an open aperture-control ring
/// with a central telemetry core and horizontal control bar.
class OpenControlLogo extends StatelessWidget {
  const OpenControlLogo({
    super.key,
    this.size = 22,
    this.color,
    this.withContainer = true,
  });

  final double size;
  final Color? color;
  final bool withContainer;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = color ?? theme.colorScheme.primary;
    final isDark = theme.brightness == Brightness.dark;

    final mark = CustomPaint(
      size: Size.square(withContainer ? size * 0.62 : size),
      painter: _OpenControlMarkPainter(
        accent: accent,
        isDark: isDark,
      ),
    );

    if (!withContainer) return mark;

    return Container(
      width: size,
      height: size,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(size * 0.28),
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [
            accent.withValues(alpha: isDark ? 0.26 : 0.18),
            accent.withValues(alpha: isDark ? 0.08 : 0.06),
          ],
        ),
        border: Border.all(
          color: accent.withValues(alpha: isDark ? 0.45 : 0.35),
          width: 1,
        ),
      ),
      child: mark,
    );
  }
}

class _OpenControlMarkPainter extends CustomPainter {
  const _OpenControlMarkPainter({
    required this.accent,
    required this.isDark,
  });

  final Color accent;
  final bool isDark;

  @override
  void paint(Canvas canvas, Size size) {
    final center = Offset(size.width / 2, size.height / 2);
    final radius = size.shortestSide * 0.38;
    final strokeW = math.max(1.6, size.shortestSide * 0.13);

    final highlight = Color.lerp(
          accent,
          isDark ? Colors.white : Colors.black,
          isDark ? 0.35 : 0.15,
        ) ??
        accent;

    // Open C-ring aperture (280 degrees, open on the right)
    final ringPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = strokeW
      ..strokeCap = StrokeCap.round
      ..shader = LinearGradient(
        begin: Alignment.topLeft,
        end: Alignment.bottomRight,
        colors: [highlight, accent],
      ).createShader(Rect.fromCircle(center: center, radius: radius));

    const startAngle = 0.22 * math.pi; // ~40 deg (bottom-right opening)
    const sweepAngle = 1.56 * math.pi; // ~280 deg
    canvas.drawArc(
      Rect.fromCircle(center: center, radius: radius),
      startAngle,
      sweepAngle,
      false,
      ringPaint,
    );

    // Central control core dot
    final corePaint = Paint()
      ..style = PaintingStyle.fill
      ..color = highlight;
    canvas.drawCircle(center, strokeW * 0.72, corePaint);

    // Horizontal telemetry/control bar extending into the open right notch
    final barPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = strokeW * 0.85
      ..strokeCap = StrokeCap.round
      ..color = accent;
    canvas.drawLine(
      Offset(center.dx + strokeW * 0.9, center.dy),
      Offset(center.dx + radius + strokeW * 0.35, center.dy),
      barPaint,
    );
  }

  @override
  bool shouldRepaint(covariant _OpenControlMarkPainter oldDelegate) {
    return oldDelegate.accent != accent || oldDelegate.isDark != isDark;
  }
}
