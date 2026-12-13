import 'package:material_ui/material_ui.dart';
import 'package:intl/intl.dart';

class Formatters {
  Formatters._();

  static final DateFormat _timeWithSecs = DateFormat('HH:mm:ss');
  static final DateFormat _timeShort = DateFormat('HH:mm');
  static final DateFormat _dateTimeShort = DateFormat('MMM d, HH:mm');
  static final DateFormat _dateTimeFull = DateFormat('yyyy-MM-dd HH:mm:ss');
  static final NumberFormat _compactInt = NumberFormat.decimalPattern();

  static String bytes(int value, {int decimals = 1}) {
    if (value < 1024) return '$value B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
    var v = value.toDouble();
    var idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx++;
    }
    return '${v.toStringAsFixed(decimals)} ${units[idx]}';
  }

  static String bps(int value, {int decimals = 1}) {
    if (value < 1024) return '$value B/s';
    const units = ['B/s', 'KB/s', 'MB/s', 'GB/s', 'TB/s'];
    var v = value.toDouble();
    var idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx++;
    }
    return '${v.toStringAsFixed(decimals)} ${units[idx]}';
  }

  static String pct(double value, {int decimals = 1}) =>
      '${value.clamp(0.0, 100.0).toStringAsFixed(decimals)}%';

  static String count(int value) => _compactInt.format(value);

  static String timeMs(int tsMs, {bool withSeconds = true}) {
    final dt = DateTime.fromMillisecondsSinceEpoch(tsMs);
    return withSeconds ? _timeWithSecs.format(dt) : _timeShort.format(dt);
  }

  static String dateTimeMs(int tsMs, {bool full = false}) {
    final dt = DateTime.fromMillisecondsSinceEpoch(tsMs);
    return full ? _dateTimeFull.format(dt) : _dateTimeShort.format(dt);
  }

  static String axisTimestamp(int tsMs, int spanMs) {
    final dt = DateTime.fromMillisecondsSinceEpoch(tsMs);
    if (spanMs <= const Duration(minutes: 10).inMilliseconds) {
      return _timeWithSecs.format(dt);
    }
    if (spanMs <= const Duration(hours: 24).inMilliseconds) {
      return _timeShort.format(dt);
    }
    return _dateTimeShort.format(dt);
  }

  static String uptime(int seconds) {
    final d = seconds ~/ 86400;
    final h = (seconds % 86400) ~/ 3600;
    final m = (seconds % 3600) ~/ 60;
    final s = seconds % 60;
    if (d > 0) return '${d}d ${h}h ${m}m';
    if (h > 0) return '${h}h ${m}m ${s}s';
    if (m > 0) return '${m}m ${s}s';
    return '${s}s';
  }

  static Color withOpacityCompat(Color color, double opacity) {
    return color.withAlpha((opacity * 255).round().clamp(0, 255));
  }
}
