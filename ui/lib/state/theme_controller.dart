import 'package:material_ui/material_ui.dart';

enum AccentPreset {
  indigo('Indigo', Color(0xFF7C83FF)),
  emerald('Emerald', Color(0xFF10B981)),
  cyan('Cyan', Color(0xFF06B6D4)),
  violet('Violet', Color(0xFFA855F7)),
  amber('Amber', Color(0xFFF59E0B)),
  rose('Rose', Color(0xFFF43F5E));

  const AccentPreset(this.label, this.color);

  final String label;
  final Color color;
}

enum AppThemePreset {
  midnightIndigo(
    label: 'Midnight Indigo',
    subtitle: 'Deep slate & violet heat',
    brightness: Brightness.dark,
    scaffoldBg: Color(0xFF0B0E17),
    cardBg: Color(0xFF121624),
    titleBarBg: Color(0xFF090B12),
    borderColor: Color(0xFF22293D),
    defaultAccent: AccentPreset.indigo,
    midHeat: Color(0xFFC084FC),
    peakHeat: Color(0xFFF43F5E),
  ),
  obsidianEmerald(
    label: 'Obsidian Emerald',
    subtitle: 'Charcoal & emerald glow',
    brightness: Brightness.dark,
    scaffoldBg: Color(0xFF0B0F14),
    cardBg: Color(0xFF131922),
    titleBarBg: Color(0xFF080B0F),
    borderColor: Color(0xFF232C3B),
    defaultAccent: AccentPreset.emerald,
    midHeat: Color(0xFFF59E0B),
    peakHeat: Color(0xFFF43F5E),
  ),
  nordFrost(
    label: 'Nord Frost',
    subtitle: 'Arctic slate & aurora',
    brightness: Brightness.dark,
    scaffoldBg: Color(0xFF1B212C),
    cardBg: Color(0xFF242B38),
    titleBarBg: Color(0xFF171C26),
    borderColor: Color(0xFF333D4F),
    defaultAccent: AccentPreset.cyan,
    midHeat: Color(0xFFEBCB8B),
    peakHeat: Color(0xFFBF616A),
  ),
  catppuccinMocha(
    label: 'Catppuccin Mocha',
    subtitle: 'Velvety mauve & peach',
    brightness: Brightness.dark,
    scaffoldBg: Color(0xFF181825),
    cardBg: Color(0xFF1E1E2E),
    titleBarBg: Color(0xFF11111B),
    borderColor: Color(0xFF313244),
    defaultAccent: AccentPreset.violet,
    midHeat: Color(0xFFFAB387),
    peakHeat: Color(0xFFF38BA8),
  ),
  carbonOled(
    label: 'Carbon OLED',
    subtitle: 'Pitch black & electric cyan',
    brightness: Brightness.dark,
    scaffoldBg: Color(0xFF000000),
    cardBg: Color(0xFF0B0E14),
    titleBarBg: Color(0xFF000000),
    borderColor: Color(0xFF1C2330),
    defaultAccent: AccentPreset.cyan,
    midHeat: Color(0xFFF59E0B),
    peakHeat: Color(0xFFEF4444),
  ),
  daylightClean(
    label: 'Daylight Clean',
    subtitle: 'Crisp light workspace',
    brightness: Brightness.light,
    scaffoldBg: Color(0xFFF4F6FA),
    cardBg: Color(0xFFFFFFFF),
    titleBarBg: Color(0xFFEBEEF5),
    borderColor: Color(0xFFE2E8F0),
    defaultAccent: AccentPreset.indigo,
    midHeat: Color(0xFFF59E0B),
    peakHeat: Color(0xFFE11D48),
  );

  const AppThemePreset({
    required this.label,
    required this.subtitle,
    required this.brightness,
    required this.scaffoldBg,
    required this.cardBg,
    required this.titleBarBg,
    required this.borderColor,
    required this.defaultAccent,
    required this.midHeat,
    required this.peakHeat,
  });

  final String label;
  final String subtitle;
  final Brightness brightness;
  final Color scaffoldBg;
  final Color cardBg;
  final Color titleBarBg;
  final Color borderColor;
  final AccentPreset defaultAccent;
  final Color midHeat;
  final Color peakHeat;
}

class OpenControlColors extends ThemeExtension<OpenControlColors> {
  const OpenControlColors({
    required this.titleBarBg,
    required this.chartAccent,
    required this.chartMidHeat,
    required this.chartPeakHeat,
  });

  final Color titleBarBg;
  final Color chartAccent;
  final Color chartMidHeat;
  final Color chartPeakHeat;

  @override
  OpenControlColors copyWith({
    Color? titleBarBg,
    Color? chartAccent,
    Color? chartMidHeat,
    Color? chartPeakHeat,
  }) {
    return OpenControlColors(
      titleBarBg: titleBarBg ?? this.titleBarBg,
      chartAccent: chartAccent ?? this.chartAccent,
      chartMidHeat: chartMidHeat ?? this.chartMidHeat,
      chartPeakHeat: chartPeakHeat ?? this.chartPeakHeat,
    );
  }

  @override
  OpenControlColors lerp(ThemeExtension<OpenControlColors>? other, double t) {
    if (other is! OpenControlColors) return this;
    return OpenControlColors(
      titleBarBg: Color.lerp(titleBarBg, other.titleBarBg, t) ?? titleBarBg,
      chartAccent: Color.lerp(chartAccent, other.chartAccent, t) ?? chartAccent,
      chartMidHeat:
          Color.lerp(chartMidHeat, other.chartMidHeat, t) ?? chartMidHeat,
      chartPeakHeat:
          Color.lerp(chartPeakHeat, other.chartPeakHeat, t) ?? chartPeakHeat,
    );
  }
}

class ThemeController extends ChangeNotifier {
  AppThemePreset _themePreset = AppThemePreset.midnightIndigo;
  AccentPreset _accent = AppThemePreset.midnightIndigo.defaultAccent;

  AppThemePreset get themePreset => _themePreset;
  AccentPreset get accent => _accent;
  ThemeMode get themeMode => _themePreset.brightness == Brightness.dark
      ? ThemeMode.dark
      : ThemeMode.light;

  void setThemePreset(AppThemePreset preset) {
    if (_themePreset == preset && _accent == preset.defaultAccent) return;
    _themePreset = preset;
    _accent = preset.defaultAccent;
    notifyListeners();
  }

  void setThemeMode(ThemeMode mode) {
    if (mode == ThemeMode.light) {
      setThemePreset(AppThemePreset.daylightClean);
    } else if (_themePreset.brightness == Brightness.light) {
      setThemePreset(AppThemePreset.midnightIndigo);
    }
  }

  void setAccent(AccentPreset preset) {
    if (_accent == preset) return;
    _accent = preset;
    notifyListeners();
  }

  ThemeData buildActiveTheme() {
    final p = _themePreset;
    final isDark = p.brightness == Brightness.dark;
    final seed = _accent.color;
    final scheme = ColorScheme.fromSeed(
      seedColor: seed,
      brightness: p.brightness,
      surface: p.cardBg,
    );

    return ThemeData(
      useMaterial3: true,
      brightness: p.brightness,
      colorScheme: scheme,
      scaffoldBackgroundColor: p.scaffoldBg,
      extensions: [
        OpenControlColors(
          titleBarBg: p.titleBarBg,
          chartAccent: seed,
          chartMidHeat: p.midHeat,
          chartPeakHeat: p.peakHeat,
        ),
      ],
      cardTheme: CardThemeData(
        color: p.cardBg,
        elevation: 0,
        margin: EdgeInsets.zero,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(12),
          side: BorderSide(color: p.borderColor, width: 1),
        ),
      ),
      dividerTheme: DividerThemeData(
        color: p.borderColor,
        thickness: 1,
        space: 1,
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: isDark
            ? Color.lerp(p.scaffoldBg, p.cardBg, 0.5)
            : const Color(0xFFF8FAFC),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(10),
          borderSide: BorderSide(color: p.borderColor),
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(10),
          borderSide: BorderSide(color: p.borderColor),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(10),
          borderSide: BorderSide(color: seed, width: 1.5),
        ),
        contentPadding:
            const EdgeInsets.symmetric(horizontal: 12, vertical: 10),
        isDense: true,
      ),
      chipTheme: ChipThemeData(
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(8)),
        side: BorderSide(color: p.borderColor),
      ),
    );
  }
}
