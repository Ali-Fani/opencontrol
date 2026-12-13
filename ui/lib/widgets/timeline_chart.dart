import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/scheduler.dart';

import '../models/models.dart';
import '../state/monitor_controller.dart';
import '../state/settings_controller.dart';
import '../state/theme_controller.dart';
import '../utils/formatters.dart';
import 'app_icon.dart';

class TimelineChart extends StatefulWidget {
  const TimelineChart({
    super.key,
    required this.samples,
    required this.rangeStartMs,
    required this.rangeEndMs,
    required this.viewStartMs,
    required this.viewEndMs,
    required this.isLive,
    this.liveReferenceTsMs,
    this.selectedTimestampMs,
    required this.activeTab,
    required this.pins,
    required this.accentColor,
    this.isDeviceFiltered = false,
    this.etwActive = false,
    this.hoverWindowSecs = 1,
    this.onRangeSelected,
    this.onViewportChanged,
    this.onMomentTapped,
    this.onSampleHovered,
    this.loadHoverApps,
    this.height = 240,
    this.refreshMode = ChartRefreshMode.balanced,
  });

  final List<SystemSample> samples;
  final int rangeStartMs;
  final int rangeEndMs;
  final int viewStartMs;
  final int viewEndMs;
  final bool isLive;
  final int? liveReferenceTsMs;
  final int? selectedTimestampMs;
  final MonitorTab activeTab;
  final List<TimelinePin> pins;
  final Color accentColor;
  final bool isDeviceFiltered;
  final bool etwActive;
  final int hoverWindowSecs;
  final void Function(int fromMs, int toMs)? onRangeSelected;
  final void Function(int fromMs, int toMs)? onViewportChanged;
  final void Function(int tsMs, int viewStartMs, int viewEndMs)? onMomentTapped;
  final void Function(SystemSample? sample)? onSampleHovered;
  final Future<List<AppAggregate>> Function(int tsMs)? loadHoverApps;
  final double height;
  final ChartRefreshMode refreshMode;

  @override
  State<TimelineChart> createState() => _TimelineChartState();
}

class _TimelineChartState extends State<TimelineChart>
    with SingleTickerProviderStateMixin, WidgetsBindingObserver {
  final ValueNotifier<Offset?> _hoverPos = ValueNotifier<Offset?>(null);
  final ValueNotifier<double> _liveTick = ValueNotifier<double>(0.0);
  final ValueNotifier<int> _hoverAppsTick = ValueNotifier<int>(0);
  late final Ticker _ticker;

  bool _appHidden = false;
  double _lastEmitElapsedMs = -1000.0;
  double _lastEmitWindowEndMs = 0.0;
  double _lastChartWidth = 600.0;

  Timer? _hoverFetchDebounce;
  int? _hoverRequestedBucket;
  List<AppAggregate> _hoverApps = const [];
  bool _loadingHoverApps = false;

  double? _dragStartX;
  double? _dragCurrentX;
  double? _scrubberDragStartX;
  int? _scrubberOrigFromMs;
  int? _scrubberOrigToMs;

  double _animatedMaxY = 20.0;
  double _animatedLiveVal = 0.0;
  bool _hasAnimatedLiveVal = false;

  // Monotonic sub-millisecond clock anchored to sample timestamps
  double _baseWallMs = DateTime.now().millisecondsSinceEpoch.toDouble();
  double _lastElapsedMs = 0.0;
  double _currentLiveEndMs = DateTime.now().millisecondsSinceEpoch.toDouble();
  double _targetClockOffsetMs = 0.0;
  double _clockOffsetMs = 0.0;

  static const double _leftPad = 12;
  static const double _rightPad = 56;
  static const double _topPad = 16;
  static const double _bottomPad = 24;

  bool get _shouldRunTicker =>
      widget.isLive &&
      !_appHidden &&
      widget.refreshMode != ChartRefreshMode.powerSaver;

  void _syncTickerState() {
    if (_shouldRunTicker && !_ticker.isActive) {
      _baseWallMs = DateTime.now().millisecondsSinceEpoch.toDouble();
      _lastElapsedMs = 0.0;
      _lastEmitElapsedMs = -1000.0;
      _syncClockOffset(snap: true);
      _ticker.start();
    } else if (!_shouldRunTicker && _ticker.isActive) {
      _ticker.stop();
    }
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _syncClockOffset(snap: true);
    if (widget.samples.isNotEmpty) {
      _animatedLiveVal = _valueFor(widget.samples.last);
      _hasAnimatedLiveVal = true;
    }
    _ticker = createTicker(_onTick);
    _syncTickerState();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    // Not `inactive`: on Windows that only means the window lost focus.
    final hidden = state == AppLifecycleState.hidden ||
        state == AppLifecycleState.paused ||
        state == AppLifecycleState.detached;
    if (hidden != _appHidden) {
      _appHidden = hidden;
      _syncTickerState();
    }
  }

  void _syncClockOffset({bool snap = false}) {
    final refTs = widget.liveReferenceTsMs ??
        (widget.samples.isNotEmpty ? widget.samples.last.tsMs : null);
    if (refTs != null) {
      final monotonicNow = _baseWallMs + _lastElapsedMs;
      final latestTs = refTs.toDouble();
      final desired = latestTs - monotonicNow;
      if (snap || (desired - _clockOffsetMs).abs() > 2500.0) {
        _clockOffsetMs = desired;
        _targetClockOffsetMs = desired;
        _currentLiveEndMs = monotonicNow + _clockOffsetMs;
      } else {
        _targetClockOffsetMs = desired;
      }
    }
  }

  void _onTick(Duration elapsed) {
    final elapsedMs = elapsed.inMicroseconds / 1000.0;
    final dtSec =
        ((elapsedMs - _lastElapsedMs).clamp(0.0, 100.0)) / 1000.0;
    _lastElapsedMs = elapsedMs;

    // Gentle drift correction so the conveyor belt never visibly snaps
    _clockOffsetMs += (_targetClockOffsetMs - _clockOffsetMs) * 0.03;
    _currentLiveEndMs = _baseWallMs + elapsedMs + _clockOffsetMs;

    // Frame-rate-independent exponential smoothing for Y-axis & latest value
    final alphaY = 1.0 - math.exp(-dtSec * 7.5);
    final alphaVal = 1.0 - math.exp(-dtSec * 12.0);

    final (wStart, wEnd) = _liveWindow;
    final visible = _visibleSamplesFor(wStart, wEnd);
    final targetMax = _computeMaxY(visible);
    if ((_animatedMaxY - targetMax).abs() < 0.02) {
      _animatedMaxY = targetMax;
    } else {
      _animatedMaxY += (targetMax - _animatedMaxY) * alphaY;
    }

    var targetVal = _animatedLiveVal;
    if (widget.samples.isNotEmpty) {
      targetVal = _valueFor(widget.samples.last);
      if (!_hasAnimatedLiveVal) {
        _animatedLiveVal = targetVal;
        _hasAnimatedLiveVal = true;
      } else if ((_animatedLiveVal - targetVal).abs() < 0.01) {
        _animatedLiveVal = targetVal;
      } else {
        _animatedLiveVal += (targetVal - _animatedLiveVal) * alphaVal;
      }
    }

    final targetFps = widget.refreshMode.targetFps;
    final minIntervalMs = targetFps > 0 ? (1000.0 / targetFps) : 0.0;
    final sinceEmitMs = elapsedMs - _lastEmitElapsedMs;
    if (minIntervalMs > 0.0 && sinceEmitMs < minIntervalMs) {
      return;
    }

    final spanMs = math.max(5000.0, wEnd - wStart);
    final pixelShift =
        ((_currentLiveEndMs - _lastEmitWindowEndMs).abs() / spanMs) *
            _lastChartWidth;
    final ySettled = (_animatedMaxY - targetMax).abs() < 0.05;
    final valSettled = (_animatedLiveVal - targetVal).abs() < 0.05;
    if (pixelShift < 0.5 && ySettled && valSettled && sinceEmitMs < 950.0) {
      return;
    }

    _lastEmitElapsedMs = elapsedMs;
    _lastEmitWindowEndMs = _currentLiveEndMs;
    _liveTick.value = _currentLiveEndMs;
  }

  @override
  void didUpdateWidget(covariant TimelineChart oldWidget) {
    super.didUpdateWidget(oldWidget);
    final newRefTs = widget.liveReferenceTsMs ??
        (widget.samples.isNotEmpty ? widget.samples.last.tsMs : null);
    final oldRefTs = oldWidget.liveReferenceTsMs ??
        (oldWidget.samples.isNotEmpty ? oldWidget.samples.last.tsMs : null);
    if (newRefTs != null && newRefTs != oldRefTs) {
      _syncClockOffset(
          snap: widget.refreshMode == ChartRefreshMode.powerSaver);
      _lastEmitElapsedMs = -1000.0;
    }
    if (widget.activeTab != oldWidget.activeTab) {
      _hoverRequestedBucket = null;
      _hoverApps = const [];
      final (wStart, wEnd) = _liveWindow;
      _animatedMaxY = _computeMaxY(_visibleSamplesFor(wStart, wEnd));
      if (widget.samples.isNotEmpty) {
        _animatedLiveVal = _valueFor(widget.samples.last);
        _hasAnimatedLiveVal = true;
      }
    }
    if (widget.refreshMode == ChartRefreshMode.powerSaver && widget.isLive) {
      final (wStart, wEnd) = _liveWindow;
      _animatedMaxY = _computeMaxY(_visibleSamplesFor(wStart, wEnd));
      if (widget.samples.isNotEmpty) {
        _animatedLiveVal = _valueFor(widget.samples.last);
        _hasAnimatedLiveVal = true;
      }
    }
    if (widget.isDeviceFiltered != oldWidget.isDeviceFiltered ||
        widget.etwActive != oldWidget.etwActive) {
      _hoverFetchDebounce?.cancel();
      _hoverRequestedBucket = null;
      _hoverApps = const [];
      _loadingHoverApps = false;
    }
    _syncTickerState();
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _hoverFetchDebounce?.cancel();
    _ticker.dispose();
    _hoverPos.dispose();
    _liveTick.dispose();
    _hoverAppsTick.dispose();
    super.dispose();
  }

  void _scheduleHoverAppsFetch(SystemSample? sample) {
    if ((widget.isDeviceFiltered && !widget.etwActive) ||
        sample == null ||
        widget.loadHoverApps == null) {
      _hoverFetchDebounce?.cancel();
      _hoverRequestedBucket = null;
      return;
    }
    final bucket = sample.tsMs ~/ 2000;
    if (bucket == _hoverRequestedBucket) return;
    _hoverRequestedBucket = bucket;
    _loadingHoverApps = true;
    _hoverAppsTick.value++;

    _hoverFetchDebounce?.cancel();
    _hoverFetchDebounce = Timer(const Duration(milliseconds: 85), () async {
      final apps = await widget.loadHoverApps!(sample.tsMs);
      if (!mounted || _hoverRequestedBucket != bucket) return;
      _hoverApps = apps;
      _loadingHoverApps = false;
      _hoverAppsTick.value++;
    });
  }

  (double, double) get _liveWindow {
    final span = math.max(5000.0, (widget.viewEndMs - widget.viewStartMs).toDouble());
    if (!widget.isLive) {
      return (widget.viewStartMs.toDouble(), widget.viewEndMs.toDouble());
    }
    return (_currentLiveEndMs - span, _currentLiveEndMs);
  }

  (double, double) get _liveRange {
    if (!widget.isLive) {
      return (widget.rangeStartMs.toDouble(), widget.rangeEndMs.toDouble());
    }
    final rangeSpan =
        math.max(5000.0, (widget.rangeEndMs - widget.rangeStartMs).toDouble());
    return (_currentLiveEndMs - rangeSpan, _currentLiveEndMs);
  }

  double _valueFor(SystemSample s) {
    return switch (widget.activeTab) {
      MonitorTab.cpu => s.cpuPct,
      MonitorTab.memory => s.memPct,
      MonitorTab.disk => s.totalDiskBps.toDouble(),
      MonitorTab.network => s.totalNetBps.toDouble(),
      MonitorTab.gpu => s.gpuPct ?? 0.0,
    };
  }

  String _formatValue(double value) {
    return switch (widget.activeTab) {
      MonitorTab.cpu || MonitorTab.memory || MonitorTab.gpu =>
        Formatters.pct(value),
      MonitorTab.disk || MonitorTab.network => Formatters.bps(value.round()),
    };
  }

  List<SystemSample> _visibleSamplesFor(double startMs, double endMs) {
    if (widget.samples.isEmpty) return const [];
    int? firstIdx;
    for (var i = 0; i < widget.samples.length; i++) {
      if (widget.samples[i].tsMs >= startMs) {
        firstIdx = math.max(0, i - 1);
        break;
      }
    }
    if (firstIdx == null) {
      return [widget.samples.last];
    }
    final out = <SystemSample>[];
    for (var i = firstIdx; i < widget.samples.length; i++) {
      final s = widget.samples[i];
      out.add(s);
      if (s.tsMs > endMs) break;
    }
    return out;
  }

  double _computeMaxY(List<SystemSample> visible) {
    var maxVal = 0.0;
    for (final s in visible) {
      final v = _valueFor(s);
      if (v > maxVal) maxVal = v;
    }
    if (widget.activeTab == MonitorTab.cpu ||
        widget.activeTab == MonitorTab.memory ||
        widget.activeTab == MonitorTab.gpu) {
      if (maxVal <= 12) return 20.0;
      if (maxVal <= 25) return 35.0;
      if (maxVal <= 45) return 55.0;
      if (maxVal <= 75) return 85.0;
      return 100.0;
    }
    if (maxVal <= 1024) return 1024.0;
    return maxVal * 1.18;
  }

  SystemSample? _nearestSample(
    double localX,
    double chartWidth,
    List<SystemSample> visible,
    double startMs,
    double endMs,
  ) {
    if (visible.isEmpty || chartWidth <= 0) return null;
    final span = math.max(1.0, endMs - startMs);
    final t = ((localX - _leftPad) / chartWidth).clamp(0.0, 1.0);
    final targetTs = startMs + span * t;

    SystemSample best = visible.first;
    var bestDist = (best.tsMs - targetTs).abs();
    for (final s in visible) {
      final d = (s.tsMs - targetTs).abs();
      if (d < bestDist) {
        best = s;
        bestDist = d;
      }
    }
    return best;
  }

  int _xToTsMs(double localX, double chartWidth, double startMs, double endMs) {
    final span = math.max(1.0, endMs - startMs);
    final t = ((localX - _leftPad) / chartWidth).clamp(0.0, 1.0);
    return (startMs + span * t).round();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    final ocColors = theme.extension<OpenControlColors>();
    final midHeat = ocColors?.chartMidHeat ?? const Color(0xFFF59E0B);
    final peakHeat = ocColors?.chartPeakHeat ?? const Color(0xFFF43F5E);
    final isPercentMetric = widget.activeTab == MonitorTab.cpu ||
        widget.activeTab == MonitorTab.memory ||
        widget.activeTab == MonitorTab.gpu;
    final (scrubberViewStart, scrubberViewEnd) = _liveWindow;
    final (rangeStart, rangeEnd) = _liveRange;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ListenableBuilder(
          listenable: Listenable.merge([_liveTick, _hoverPos, _hoverAppsTick]),
          builder: (context, _) {
            final (viewStart, viewEnd) = _liveWindow;
            final visible = _visibleSamplesFor(viewStart, viewEnd);
            final maxY = widget.isLive ? _animatedMaxY : _computeMaxY(visible);
            final hoverOffset = _hoverPos.value;

            return SizedBox(
              height: widget.height,
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final width = constraints.maxWidth;
                  final chartWidth =
                      math.max(1.0, width - _leftPad - _rightPad);
                  _lastChartWidth = chartWidth;
                  final hoveredSample = hoverOffset != null
                      ? _nearestSample(
                          hoverOffset.dx,
                          chartWidth,
                          visible,
                          viewStart,
                          viewEnd,
                        )
                      : null;

                  return MouseRegion(
                    cursor: SystemMouseCursors.precise,
                    onHover: (event) {
                      _hoverPos.value = event.localPosition;
                      final s = _nearestSample(
                        event.localPosition.dx,
                        chartWidth,
                        visible,
                        viewStart,
                        viewEnd,
                      );
                      widget.onSampleHovered?.call(s);
                      _scheduleHoverAppsFetch(s);
                    },
                    onExit: (_) {
                      _hoverPos.value = null;
                      _scheduleHoverAppsFetch(null);
                      widget.onSampleHovered?.call(null);
                    },
                    child: GestureDetector(
                      onTapUp: (details) {
                        final tapped = _nearestSample(
                          details.localPosition.dx,
                          chartWidth,
                          visible,
                          viewStart,
                          viewEnd,
                        );
                        final tsMs = tapped?.tsMs ??
                            _xToTsMs(
                              details.localPosition.dx,
                              chartWidth,
                              viewStart,
                              viewEnd,
                            );
                        widget.onMomentTapped?.call(
                          tsMs,
                          viewStart.round(),
                          viewEnd.round(),
                        );
                      },
                      onHorizontalDragStart: (details) {
                        setState(() {
                          _dragStartX = details.localPosition.dx
                              .clamp(_leftPad, _leftPad + chartWidth);
                          _dragCurrentX = _dragStartX;
                        });
                      },
                      onHorizontalDragUpdate: (details) {
                        setState(() {
                          _dragCurrentX = details.localPosition.dx
                              .clamp(_leftPad, _leftPad + chartWidth);
                        });
                      },
                      onHorizontalDragEnd: (_) {
                        if (_dragStartX != null && _dragCurrentX != null) {
                          if ((_dragCurrentX! - _dragStartX!).abs() > 12) {
                            final leftX = math.min(_dragStartX!, _dragCurrentX!);
                            final rightX = math.max(_dragStartX!, _dragCurrentX!);
                            final fromMs = _xToTsMs(
                              leftX,
                              chartWidth,
                              viewStart,
                              viewEnd,
                            );
                            final toMs = _xToTsMs(
                              rightX,
                              chartWidth,
                              viewStart,
                              viewEnd,
                            );
                            widget.onRangeSelected?.call(fromMs, toMs);
                          } else {
                            final tapped = _nearestSample(
                              _dragCurrentX!,
                              chartWidth,
                              visible,
                              viewStart,
                              viewEnd,
                            );
                            final tsMs = tapped?.tsMs ??
                                _xToTsMs(
                                  _dragCurrentX!,
                                  chartWidth,
                                  viewStart,
                                  viewEnd,
                                );
                            widget.onMomentTapped?.call(
                              tsMs,
                              viewStart.round(),
                              viewEnd.round(),
                            );
                          }
                        }
                        setState(() {
                          _dragStartX = null;
                          _dragCurrentX = null;
                        });
                      },
                      child: Stack(
                        clipBehavior: Clip.none,
                        children: [
                          RepaintBoundary(
                            child: CustomPaint(
                            size: Size(width, widget.height),
                            painter: _SteppedTimelinePainter(
                              samples: visible,
                              viewStartMs: viewStart,
                              viewEndMs: viewEnd,
                              isLive: widget.isLive,
                              selectedTimestampMs: widget.selectedTimestampMs,
                              animatedLiveVal: _hasAnimatedLiveVal
                                  ? _animatedLiveVal
                                  : null,
                              pins: widget.pins,
                              maxY: maxY,
                              accentColor: widget.accentColor,
                              midHeatColor: midHeat,
                              peakHeatColor: peakHeat,
                              isPercentMetric: isPercentMetric,
                              isDark: isDark,
                              surfaceColor: theme.cardTheme.color ??
                                  theme.colorScheme.surface,
                              textColor: theme.colorScheme.onSurfaceVariant,
                              gridColor:
                                  theme.dividerTheme.color ?? Colors.white12,
                              valueOf: _valueFor,
                              formatY: _formatValue,
                              hoverX: hoverOffset?.dx,
                              hoveredSample: hoveredSample,
                              dragStartX: _dragStartX,
                              dragCurrentX: _dragCurrentX,
                              leftPad: _leftPad,
                              rightPad: _rightPad,
                              topPad: _topPad,
                              bottomPad: _bottomPad,
                            ),
                            ),
                          ),
                          if (hoveredSample != null && hoverOffset != null)
                            _HoverTooltip(
                              sample: hoveredSample,
                              valueText:
                                  _formatValue(_valueFor(hoveredSample)),
                              activeTab: widget.activeTab,
                              isDeviceFiltered: widget.isDeviceFiltered,
                              etwActive: widget.etwActive,
                              hoverWindowSecs: widget.hoverWindowSecs,
                              apps: _hoverApps,
                              loadingApps: _loadingHoverApps,
                              hoverX: hoverOffset.dx,
                              totalWidth: width,
                              totalHeight: widget.height,
                              accentColor: widget.accentColor,
                            ),
                        ],
                      ),
                    ),
                  );
                },
              ),
            );
          },
        ),
        const SizedBox(height: 6),
        // Mini-timeline overview & scrubber bar (decoupled from _liveTick)
        Row(
          children: [
            Text(
              Formatters.timeMs(rangeStart.round()),
              style: theme.textTheme.labelSmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
                fontSize: 10,
              ),
            ),
            const SizedBox(width: 8),
            Expanded(
              child: SizedBox(
                height: 32,
                child: LayoutBuilder(
                  builder: (context, constraints) {
                    final width = constraints.maxWidth;
                    final rStart = rangeStart.round();
                    final rEnd = rangeEnd.round();
                    final vStart = scrubberViewStart.round();
                    final vEnd = scrubberViewEnd.round();
                    final rangeSpan = math.max(1, rEnd - rStart);
                    return GestureDetector(
                      onHorizontalDragStart: (details) {
                        _scrubberDragStartX = details.localPosition.dx;
                        _scrubberOrigFromMs = vStart;
                        _scrubberOrigToMs = vEnd;
                      },
                      onHorizontalDragUpdate: (details) {
                        if (_scrubberDragStartX == null ||
                            _scrubberOrigFromMs == null ||
                            _scrubberOrigToMs == null) {
                          return;
                        }
                        final dx =
                            details.localPosition.dx - _scrubberDragStartX!;
                        final deltaMs =
                            (dx / math.max(1.0, width) * rangeSpan).round();
                        final span =
                            _scrubberOrigToMs! - _scrubberOrigFromMs!;
                        var newFrom = _scrubberOrigFromMs! + deltaMs;
                        var newTo = newFrom + span;
                        if (newFrom < rStart) {
                          newFrom = rStart;
                          newTo = newFrom + span;
                        }
                        if (newTo > rEnd) {
                          newTo = rEnd;
                          newFrom = newTo - span;
                        }
                        widget.onViewportChanged?.call(newFrom, newTo);
                      },
                      onTapDown: (details) {
                        final t = (details.localPosition.dx /
                                math.max(1.0, width))
                            .clamp(0.0, 1.0);
                        final centerTs = rStart + (t * rangeSpan).round();
                        final halfSpan = ((vEnd - vStart) / 2).round();
                        var newFrom = centerTs - halfSpan;
                        var newTo = centerTs + halfSpan;
                        if (newFrom < rStart) {
                          newFrom = rStart;
                          newTo = newFrom + halfSpan * 2;
                        }
                        if (newTo > rEnd) {
                          newTo = rEnd;
                          newFrom = newTo - halfSpan * 2;
                        }
                        widget.onViewportChanged?.call(newFrom, newTo);
                      },
                      child: RepaintBoundary(
                        child: CustomPaint(
                          size: Size(width, 32),
                          painter: _MiniScrubberPainter(
                            samples: widget.samples,
                            rangeStartMs: rangeStart,
                            rangeEndMs: rangeEnd,
                            viewStartMs: scrubberViewStart,
                            viewEndMs: scrubberViewEnd,
                            accentColor: widget.accentColor,
                            isDark: isDark,
                            valueOf: _valueFor,
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
            ),
            const SizedBox(width: 8),
            Text(
              Formatters.timeMs(rangeEnd.round()),
              style: theme.textTheme.labelSmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
                fontSize: 10,
              ),
            ),
          ],
        ),
      ],
    );
  }
}

class _HoverTooltip extends StatelessWidget {
  const _HoverTooltip({
    required this.sample,
    required this.valueText,
    required this.activeTab,
    required this.isDeviceFiltered,
    required this.etwActive,
    this.hoverWindowSecs = 1,
    required this.apps,
    required this.loadingApps,
    required this.hoverX,
    required this.totalWidth,
    required this.totalHeight,
    required this.accentColor,
  });

  final SystemSample sample;
  final String valueText;
  final MonitorTab activeTab;
  final bool isDeviceFiltered;
  final bool etwActive;
  final int hoverWindowSecs;
  final List<AppAggregate> apps;
  final bool loadingApps;
  final double hoverX;
  final double totalWidth;
  final double totalHeight;
  final Color accentColor;

  String _formatAppValue(AppAggregate app) {
    final secs = math.max(1, hoverWindowSecs);
    return switch (activeTab) {
      MonitorTab.cpu => Formatters.pct(app.avgCpuPct),
      MonitorTab.gpu => app.avgGpuVramBytes > 0
          ? '${Formatters.pct(app.avgGpuPct)} · ${Formatters.bytes(app.avgGpuVramBytes)}'
          : Formatters.pct(app.avgGpuPct),
      MonitorTab.memory => Formatters.bytes(app.avgMemBytes),
      MonitorTab.disk => Formatters.bps((app.totalDiskBytes / secs).round()),
      MonitorTab.network => Formatters.bps((app.totalNetBytes / secs).round()),
    };
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final isDark = theme.brightness == Brightness.dark;
    final cardWidth = math.min(286.0, math.max(160.0, totalWidth - 16.0));
    final maxTooltipHeight = math.max(80.0, totalHeight - 20.0);
    final left = (hoverX + 14 > totalWidth - cardWidth - 10)
        ? hoverX - cardWidth - 14
        : hoverX + 14;

    final sortedApps = List<AppAggregate>.from(apps)
      ..sort((a, b) {
        final cmp = switch (activeTab) {
          MonitorTab.cpu => b.avgCpuPct.compareTo(a.avgCpuPct),
          MonitorTab.gpu => () {
              final c = b.avgGpuPct.compareTo(a.avgGpuPct);
              return c != 0
                  ? c
                  : b.avgGpuVramBytes.compareTo(a.avgGpuVramBytes);
            }(),
          MonitorTab.memory => b.avgMemBytes.compareTo(a.avgMemBytes),
          MonitorTab.disk => b.totalDiskBytes.compareTo(a.totalDiskBytes),
          MonitorTab.network => b.totalNetBytes.compareTo(a.totalNetBytes),
        };
        if (cmp != 0) return cmp;
        return a.name.toLowerCase().compareTo(b.name.toLowerCase());
      });
    final topApps = sortedApps.take(5).toList();
    final otherCount = math.max(0, sortedApps.length - topApps.length);

    return Positioned(
      left: left.clamp(8.0, math.max(8.0, totalWidth - cardWidth - 8.0)),
      top: 10,
      child: IgnorePointer(
        child: Container(
          width: cardWidth,
          constraints: BoxConstraints(maxHeight: maxTooltipHeight),
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
          decoration: BoxDecoration(
            color: theme.cardTheme.color ?? theme.colorScheme.surface,
            borderRadius: BorderRadius.circular(12),
            border: Border.all(
              color: theme.colorScheme.onSurface
                  .withValues(alpha: isDark ? 0.14 : 0.12),
            ),
            boxShadow: [
              BoxShadow(
                color: Colors.black.withValues(alpha: isDark ? 0.45 : 0.16),
                blurRadius: 18,
                offset: const Offset(0, 6),
              ),
            ],
          ),
          child: SingleChildScrollView(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
              Row(
                children: [
                  Expanded(
                    child: Text(
                      Formatters.dateTimeMs(sample.tsMs, full: true),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelSmall?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ),
                  Text(
                    valueText,
                    style: theme.textTheme.labelMedium?.copyWith(
                      fontWeight: FontWeight.w800,
                      color: accentColor,
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              if (activeTab == MonitorTab.gpu &&
                  (sample.tempGpuC != null ||
                      sample.gpuVramUsedBytes != null ||
                      sample.gpuPowerW != null)) ...[
                if (sample.tempGpuC != null)
                  _TooltipMetricRow(
                    label: 'GPU Temp',
                    value: '${sample.tempGpuC!.round()}°C',
                  ),
                if (sample.gpuVramUsedBytes != null)
                  _TooltipMetricRow(
                    label: 'VRAM',
                    value: (sample.gpuVramTotalBytes != null &&
                            sample.gpuVramTotalBytes! > 0)
                        ? '${Formatters.bytes(sample.gpuVramUsedBytes!)} / ${Formatters.bytes(sample.gpuVramTotalBytes!)}'
                        : Formatters.bytes(sample.gpuVramUsedBytes!),
                  ),
                if (sample.gpuPowerW != null)
                  _TooltipMetricRow(
                    label: 'Power',
                    value: '${sample.gpuPowerW!.toStringAsFixed(0)} W',
                  ),
                const SizedBox(height: 6),
                Divider(
                  height: 1,
                  color: theme.colorScheme.onSurface.withValues(alpha: 0.08),
                ),
                const SizedBox(height: 5),
              ],
              if (activeTab == MonitorTab.disk ||
                  activeTab == MonitorTab.network) ...[
                _TooltipMetricRow(
                  label: activeTab == MonitorTab.network ? 'Download' : 'Read',
                  value: activeTab == MonitorTab.network
                      ? Formatters.bps(sample.netRxBps)
                      : Formatters.bps(sample.diskReadBps),
                ),
                _TooltipMetricRow(
                  label: activeTab == MonitorTab.network ? 'Upload' : 'Write',
                  value: activeTab == MonitorTab.network
                      ? Formatters.bps(sample.netTxBps)
                      : Formatters.bps(sample.diskWriteBps),
                ),
                const SizedBox(height: 6),
                Divider(
                  height: 1,
                  color: theme.colorScheme.onSurface.withValues(alpha: 0.08),
                ),
                const SizedBox(height: 5),
                if (isDeviceFiltered && !etwActive)
                  Text(
                    'Enable Admin ETW in Settings for per-app I/O',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.labelSmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                      fontSize: 10.5,
                    ),
                  ),
              ],
              if (!isDeviceFiltered || etwActive) ...[
                if (topApps.isEmpty)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 4),
                    child: Text(
                      loadingApps
                          ? 'Loading top processes...'
                          : (isDeviceFiltered
                              ? 'No attributed process activity'
                              : 'Click graph to inspect moment'),
                      style: theme.textTheme.labelSmall?.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  )
                else ...[
                  for (final app in topApps)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 2.5),
                      child: Row(
                        children: [
                          AppIcon(
                            binaryId: app.binaryId,
                            size: 15,
                            isSigned: app.isSigned,
                          ),
                          const SizedBox(width: 8),
                          Expanded(
                            child: Text(
                              app.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.bodySmall?.copyWith(
                                fontWeight: FontWeight.w500,
                                fontSize: 12,
                              ),
                            ),
                          ),
                          const SizedBox(width: 8),
                          Text(
                            _formatAppValue(app),
                            style: theme.textTheme.labelSmall?.copyWith(
                              color: theme.colorScheme.onSurfaceVariant,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ],
                      ),
                    ),
                  const SizedBox(height: 6),
                  Divider(
                    height: 1,
                    color: theme.colorScheme.onSurface.withValues(alpha: 0.08),
                  ),
                  const SizedBox(height: 5),
                  Text(
                    otherCount > 0
                        ? 'Click here on graph to inspect ($otherCount more)'
                        : 'Click here on graph to inspect',
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.labelSmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                      fontSize: 10.5,
                    ),
                  ),
                ],
              ],
            ],
            ),
          ),
        ),
      ),
    );
  }
}

class _TooltipMetricRow extends StatelessWidget {
  const _TooltipMetricRow({
    required this.label,
    required this.value,
  });

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 2.5),
      child: Row(
        children: [
          Expanded(
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall?.copyWith(
                fontWeight: FontWeight.w500,
                fontSize: 12,
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          const SizedBox(width: 8),
          Text(
            value,
            style: theme.textTheme.labelSmall?.copyWith(
              color: theme.colorScheme.onSurface,
              fontWeight: FontWeight.w600,
            ),
          ),
        ],
      ),
    );
  }
}

/// Compacts dense sub-pixel chart points (`dx < minDx`) while preserving
/// vertical peaks/spikes (lowest `dy`, since `y = 0` is the top of the plot).
@visibleForTesting
List<Offset> decimateChartPoints(
  List<Offset> points, {
  double minDx = 1.0,
}) {
  if (points.length <= 2 || minDx <= 0) return points;
  final out = <Offset>[points.first];
  var bucketStartX = points.first.dx;
  var minYPoint = points.first;
  var maxYPoint = points.first;
  var lastPoint = points.first;

  void flushBucket() {
    if (minYPoint != out.last && (minYPoint.dy - out.last.dy).abs() > 0.25) {
      out.add(minYPoint);
    }
    if (maxYPoint != out.last &&
        maxYPoint != minYPoint &&
        (maxYPoint.dy - out.last.dy).abs() > 0.25) {
      out.add(maxYPoint);
    }
    if (lastPoint != out.last) {
      out.add(lastPoint);
    }
  }

  for (var i = 1; i < points.length; i++) {
    final p = points[i];
    if (p.dx - bucketStartX < minDx) {
      if (p.dy < minYPoint.dy) minYPoint = p;
      if (p.dy > maxYPoint.dy) maxYPoint = p;
      lastPoint = p;
    } else {
      flushBucket();
      bucketStartX = p.dx;
      minYPoint = p;
      maxYPoint = p;
      lastPoint = p;
    }
  }
  flushBucket();
  return out;
}

class _SteppedTimelinePainter extends CustomPainter {
  _SteppedTimelinePainter({
    required this.samples,
    required this.viewStartMs,
    required this.viewEndMs,
    required this.isLive,
    required this.selectedTimestampMs,
    required this.animatedLiveVal,
    required this.pins,
    required this.maxY,
    required this.accentColor,
    required this.midHeatColor,
    required this.peakHeatColor,
    required this.isPercentMetric,
    required this.isDark,
    required this.surfaceColor,
    required this.textColor,
    required this.gridColor,
    required this.valueOf,
    required this.formatY,
    required this.hoverX,
    required this.hoveredSample,
    required this.dragStartX,
    required this.dragCurrentX,
    required this.leftPad,
    required this.rightPad,
    required this.topPad,
    required this.bottomPad,
  });

  final List<SystemSample> samples;
  final double viewStartMs;
  final double viewEndMs;
  final bool isLive;
  final int? selectedTimestampMs;
  final double? animatedLiveVal;
  final List<TimelinePin> pins;
  final double maxY;
  final Color accentColor;
  final Color midHeatColor;
  final Color peakHeatColor;
  final bool isPercentMetric;
  final bool isDark;
  final Color surfaceColor;
  final Color textColor;
  final Color gridColor;
  final double Function(SystemSample) valueOf;
  final String Function(double) formatY;
  final double? hoverX;
  final SystemSample? hoveredSample;
  final double? dragStartX;
  final double? dragCurrentX;
  final double leftPad;
  final double rightPad;
  final double topPad;
  final double bottomPad;

  static final Map<String, TextPainter> _textCache = <String, TextPainter>{};
  static Rect? _cachedShaderRect;
  static double? _cachedMidFrac;
  static double? _cachedPeakFrac;
  static int? _cachedAccentArgb;
  static int? _cachedMidArgb;
  static int? _cachedPeakArgb;
  static Shader? _cachedFillShader;
  static Shader? _cachedStrokeShader;

  static TextPainter _cachedText(
    String text,
    Color color, {
    FontWeight fontWeight = FontWeight.w400,
  }) {
    final key = '$text|${color.toARGB32()}|${fontWeight.value}';
    final existing = _textCache[key];
    if (existing != null) return existing;
    if (_textCache.length >= 48) {
      _textCache.clear();
    }
    final tp = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(
          color: color,
          fontSize: 10,
          fontWeight: fontWeight,
        ),
      ),
      textDirection: TextDirection.ltr,
    )..layout();
    _textCache[key] = tp;
    return tp;
  }

  int _tickStepMs(double spanMs) {
    if (spanMs <= 45 * 1000) return 5 * 1000;
    if (spanMs <= 90 * 1000) return 10 * 1000;
    if (spanMs <= 5 * 60 * 1000) return 30 * 1000;
    if (spanMs <= 15 * 60 * 1000) return 60 * 1000;
    if (spanMs <= 60 * 60 * 1000) return 5 * 60 * 1000;
    if (spanMs <= 6 * 3600 * 1000) return 30 * 60 * 1000;
    if (spanMs <= 24 * 3600 * 1000) return 2 * 3600 * 1000;
    return 24 * 3600 * 1000;
  }

  /// Appends a stepped segment with subtle rounded corners for crisp, modern edges.
  void _appendRoundedStep(
    Path linePath,
    Path fillPath,
    double prevX,
    double prevY,
    double nextX,
    double nextY,
  ) {
    final dx = nextX - prevX;
    final dy = nextY - prevY;
    if (dx.abs() < 0.2 && dy.abs() < 0.2) {
      linePath.lineTo(nextX, nextY);
      fillPath.lineTo(nextX, nextY);
      return;
    }
    final r = math.min(3.5, math.min(dx.abs() * 0.35, dy.abs() * 0.45));
    if (dx.abs() < 4.0 || dy.abs() < 3.0 || r < 0.6) {
      linePath.lineTo(nextX, prevY);
      linePath.lineTo(nextX, nextY);
      fillPath.lineTo(nextX, prevY);
      fillPath.lineTo(nextX, nextY);
      return;
    }
    final dirY = dy >= 0 ? 1.0 : -1.0;
    // Horizontal run into first rounded corner, then vertical run, then second corner
    linePath.lineTo(nextX - r, prevY);
    linePath.quadraticBezierTo(nextX, prevY, nextX, prevY + dirY * r);
    linePath.lineTo(nextX, nextY - dirY * r);
    linePath.quadraticBezierTo(nextX, nextY, nextX + math.min(r, 0.5), nextY);

    fillPath.lineTo(nextX - r, prevY);
    fillPath.quadraticBezierTo(nextX, prevY, nextX, prevY + dirY * r);
    fillPath.lineTo(nextX, nextY - dirY * r);
    fillPath.quadraticBezierTo(nextX, nextY, nextX + math.min(r, 0.5), nextY);
  }

  @override
  void paint(Canvas canvas, Size size) {
    final chartW = math.max(1.0, size.width - leftPad - rightPad);
    final chartH = math.max(1.0, size.height - topPad - bottomPad);
    final bottomY = topPad + chartH;
    final rightEdgeX = leftPad + chartW;

    final span = math.max(1.0, viewEndMs - viewStartMs);
    double xForTs(num ts) => leftPad + ((ts - viewStartMs) / span) * chartW;
    double yForVal(double v) =>
        bottomY - (v / maxY).clamp(0.0, 1.0) * chartH;

    // Horizontal grid lines + right-aligned Y-axis labels
    final gridPaint = Paint()
      ..color = Formatters.withOpacityCompat(gridColor, isDark ? 0.25 : 0.45)
      ..strokeWidth = 1;

    const steps = 3;
    for (var i = 0; i <= steps; i++) {
      final frac = i / steps;
      final y = bottomY - frac * chartH;
      canvas.drawLine(
        Offset(leftPad, y),
        Offset(rightEdgeX, y),
        gridPaint,
      );

      final labelVal = maxY * frac;
      final tp = _cachedText(
        formatY(labelVal),
        textColor,
        fontWeight: FontWeight.w500,
      );
      tp.paint(canvas, Offset(rightEdgeX + 8, y - tp.height / 2));
    }

    // Round wall-clock sliding X-axis timestamps (clipped to plot width)
    canvas.save();
    canvas.clipRect(
      Rect.fromLTRB(leftPad, bottomY, rightEdgeX, size.height),
    );
    final tickStep = _tickStepMs(span);
    final firstTick = ((viewStartMs / tickStep).ceil()) * tickStep;
    for (var ts = firstTick; ts <= viewEndMs; ts += tickStep) {
      final x = xForTs(ts);
      final tp = _cachedText(Formatters.timeMs(ts), textColor);
      tp.paint(canvas, Offset(x - tp.width / 2, bottomY + 6));
    }
    canvas.restore();

    if (samples.isEmpty) return;

    // Plot area with lightweight left-edge surface-fade overlay (no offscreen FBO)
    final plotClip =
        Rect.fromLTRB(leftPad, topPad - 10, rightEdgeX + 10, bottomY + 2);
    canvas.save();
    canvas.clipRect(plotClip);

    final rawPoints = <Offset>[];
    for (var i = 0; i < samples.length; i++) {
      final isLast = i == samples.length - 1;
      final rawVal = valueOf(samples[i]);
      final val = (isLast && isLive && animatedLiveVal != null)
          ? animatedLiveVal!
          : rawVal;
      rawPoints.add(Offset(xForTs(samples[i].tsMs), yForVal(val)));
    }
    final plotPoints = decimateChartPoints(rawPoints, minDx: 1.0);

    final linePath = Path();
    final fillPath = Path();

    final firstPoint = plotPoints.first;
    var prevX = firstPoint.dx;
    var prevY = firstPoint.dy;
    linePath.moveTo(prevX, prevY);
    fillPath.moveTo(prevX, bottomY);
    fillPath.lineTo(prevX, prevY);

    var lastX = prevX;
    for (var i = 1; i < plotPoints.length; i++) {
      final p = plotPoints[i];
      _appendRoundedStep(linePath, fillPath, prevX, prevY, p.dx, p.dy);
      prevX = p.dx;
      prevY = p.dy;
      lastX = p.dx;
    }

    if (isLive && lastX < rightEdgeX) {
      linePath.lineTo(rightEdgeX, prevY);
      fillPath.lineTo(rightEdgeX, prevY);
      lastX = rightEdgeX;
    }

    fillPath.lineTo(lastX, bottomY);
    fillPath.close();

    final plotRect = Rect.fromLTWH(leftPad, topPad, chartW, chartH);

    // Usage-based vertical heat gradient anchored to real utilization thresholds
    final double midThreshold = isPercentMetric ? 45.0 : maxY * 0.55;
    final double peakThreshold = isPercentMetric ? 75.0 : maxY * 0.85;
    final double midFrac = (midThreshold / maxY).clamp(0.05, 0.96);
    final double peakFrac = (peakThreshold / maxY).clamp(midFrac + 0.02, 0.99);

    if (_cachedShaderRect != plotRect ||
        _cachedMidFrac != midFrac ||
        _cachedPeakFrac != peakFrac ||
        _cachedAccentArgb != accentColor.toARGB32() ||
        _cachedMidArgb != midHeatColor.toARGB32() ||
        _cachedPeakArgb != peakHeatColor.toARGB32()) {
      final heatStops = <double>[0.0, midFrac, peakFrac, 1.0];
      _cachedShaderRect = plotRect;
      _cachedMidFrac = midFrac;
      _cachedPeakFrac = peakFrac;
      _cachedAccentArgb = accentColor.toARGB32();
      _cachedMidArgb = midHeatColor.toARGB32();
      _cachedPeakArgb = peakHeatColor.toARGB32();
      _cachedFillShader = LinearGradient(
        begin: Alignment.bottomCenter,
        end: Alignment.topCenter,
        stops: heatStops,
        colors: [
          Formatters.withOpacityCompat(accentColor, 0.02),
          Formatters.withOpacityCompat(accentColor, 0.24),
          Formatters.withOpacityCompat(midHeatColor, 0.34),
          Formatters.withOpacityCompat(peakHeatColor, 0.44),
        ],
      ).createShader(plotRect);
      _cachedStrokeShader = LinearGradient(
        begin: Alignment.bottomCenter,
        end: Alignment.topCenter,
        stops: heatStops,
        colors: [
          accentColor,
          accentColor,
          midHeatColor,
          peakHeatColor,
        ],
      ).createShader(plotRect);
    }

    final fillPaint = Paint()
      ..isAntiAlias = true
      ..shader = _cachedFillShader;
    canvas.drawPath(fillPath, fillPaint);

    final strokePaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.75
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round
      ..isAntiAlias = true
      ..shader = _cachedStrokeShader;
    canvas.drawPath(linePath, strokePaint);

    // Soft left-edge fade overlay matching the card background (zero saveLayer)
    final fadeWidth = math.min(28.0, chartW * 0.08);
    final fadeRect =
        Rect.fromLTWH(leftPad, topPad - 10, fadeWidth, chartH + 12);
    final fadePaint = Paint()
      ..shader = LinearGradient(
        begin: Alignment.centerLeft,
        end: Alignment.centerRight,
        colors: [
          surfaceColor,
          surfaceColor.withValues(alpha: 0.0),
        ],
      ).createShader(fadeRect);
    canvas.drawRect(fadeRect, fadePaint);
    canvas.restore();

    // Live glowing dot at right edge (outside fade mask so it stays crisp)
    if (isLive) {
      final glowPaint = Paint()
        ..color = Formatters.withOpacityCompat(accentColor, 0.32)
        ..isAntiAlias = true;
      canvas.drawCircle(Offset(rightEdgeX, prevY), 6.5, glowPaint);
      canvas.drawCircle(
        Offset(rightEdgeX, prevY),
        3.1,
        Paint()
          ..color = Colors.white
          ..isAntiAlias = true,
      );
      canvas.drawCircle(
        Offset(rightEdgeX, prevY),
        2.1,
        Paint()
          ..color = accentColor
          ..isAntiAlias = true,
      );
    }

    // Timeline pin markers
    final pinPaint = Paint()
      ..color = Colors.amber
      ..strokeWidth = 1.5;
    for (final pin in pins) {
      if (pin.tsMs < viewStartMs || pin.tsMs > viewEndMs) continue;
      final px = xForTs(pin.tsMs);
      canvas.drawLine(Offset(px, topPad), Offset(px, bottomY), pinPaint);
      canvas.drawCircle(Offset(px, topPad + 4), 4, pinPaint);
    }

    // Drag-zoom selection overlay
    if (dragStartX != null && dragCurrentX != null) {
      final l = math.min(dragStartX!, dragCurrentX!);
      final r = math.max(dragStartX!, dragCurrentX!);
      final selRect = Rect.fromLTRB(l, topPad, r, bottomY);
      canvas.drawRect(
        selRect,
        Paint()..color = Formatters.withOpacityCompat(accentColor, 0.18),
      );
      canvas.drawRect(
        selRect,
        Paint()
          ..color = accentColor
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.2,
      );
    }

    // Selected moment vertical marker (click-to-inspect)
    if (selectedTimestampMs != null &&
        selectedTimestampMs! >= viewStartMs &&
        selectedTimestampMs! <= viewEndMs) {
      final sx = xForTs(selectedTimestampMs!);
      canvas.drawLine(
        Offset(sx, topPad),
        Offset(sx, bottomY),
        Paint()
          ..color = accentColor.withValues(alpha: 0.85)
          ..strokeWidth = 1.6,
      );
      SystemSample? nearest;
      var bestD = double.infinity;
      for (final s in samples) {
        final d = (s.tsMs - selectedTimestampMs!).abs().toDouble();
        if (d < bestD) {
          bestD = d;
          nearest = s;
        }
      }
      if (nearest != null) {
        final sy = yForVal(valueOf(nearest));
        canvas.drawCircle(
          Offset(sx, sy),
          6.0,
          Paint()
            ..color = accentColor.withValues(alpha: 0.3)
            ..isAntiAlias = true,
        );
        canvas.drawCircle(
          Offset(sx, sy),
          3.5,
          Paint()
            ..color = Colors.white
            ..isAntiAlias = true,
        );
        canvas.drawCircle(
          Offset(sx, sy),
          2.2,
          Paint()
            ..color = accentColor
            ..isAntiAlias = true,
        );
      }
    }

    // Hover crosshair + highlight dot
    if (hoverX != null &&
        hoveredSample != null &&
        hoverX! >= leftPad &&
        hoverX! <= rightEdgeX) {
      final hx = xForTs(hoveredSample!.tsMs);
      final hy = yForVal(valueOf(hoveredSample!));
      canvas.drawLine(
        Offset(hx, topPad),
        Offset(hx, bottomY),
        Paint()
          ..color = Formatters.withOpacityCompat(textColor, 0.45)
          ..strokeWidth = 1,
      );
      canvas.drawCircle(
        Offset(hx, hy),
        4.5,
        Paint()
          ..color = accentColor
          ..isAntiAlias = true,
      );
    }
  }

  @override
  bool shouldRepaint(covariant _SteppedTimelinePainter oldDelegate) {
    return oldDelegate.samples != samples ||
        oldDelegate.viewStartMs != viewStartMs ||
        oldDelegate.viewEndMs != viewEndMs ||
        oldDelegate.selectedTimestampMs != selectedTimestampMs ||
        oldDelegate.maxY != maxY ||
        oldDelegate.animatedLiveVal != animatedLiveVal ||
        oldDelegate.accentColor != accentColor ||
        oldDelegate.midHeatColor != midHeatColor ||
        oldDelegate.peakHeatColor != peakHeatColor ||
        oldDelegate.hoverX != hoverX ||
        oldDelegate.dragCurrentX != dragCurrentX ||
        oldDelegate.pins != pins ||
        oldDelegate.isDark != isDark ||
        oldDelegate.surfaceColor != surfaceColor;
  }
}

class _MiniScrubberPainter extends CustomPainter {
  _MiniScrubberPainter({
    required this.samples,
    required this.rangeStartMs,
    required this.rangeEndMs,
    required this.viewStartMs,
    required this.viewEndMs,
    required this.accentColor,
    required this.isDark,
    required this.valueOf,
  });

  final List<SystemSample> samples;
  final double rangeStartMs;
  final double rangeEndMs;
  final double viewStartMs;
  final double viewEndMs;
  final Color accentColor;
  final bool isDark;
  final double Function(SystemSample) valueOf;

  @override
  void paint(Canvas canvas, Size size) {
    final bgRect = RRect.fromRectAndRadius(
      Offset.zero & size,
      const Radius.circular(6),
    );
    canvas.drawRRect(
      bgRect,
      Paint()
        ..color = isDark
            ? Colors.white.withValues(alpha: 0.04)
            : Colors.black.withValues(alpha: 0.04),
    );

    final span = math.max(1.0, rangeEndMs - rangeStartMs);
    double xForTs(num ts) =>
        ((ts - rangeStartMs) / span).clamp(0.0, 1.0) * size.width;

    if (samples.isNotEmpty) {
      var maxVal = 1.0;
      for (final s in samples) {
        final v = valueOf(s);
        if (v > maxVal) maxVal = v;
      }

      final path = Path();
      final firstX = xForTs(samples.first.tsMs);
      path.moveTo(firstX, size.height);
      for (final s in samples) {
        final x = xForTs(s.tsMs);
        final y = size.height -
            (valueOf(s) / maxVal).clamp(0.0, 1.0) * (size.height - 6);
        path.lineTo(x, y);
      }
      path.lineTo(xForTs(samples.last.tsMs), size.height);
      path.close();

      canvas.drawPath(
        path,
        Paint()
          ..color = Formatters.withOpacityCompat(accentColor, 0.25)
          ..isAntiAlias = true,
      );
    }

    final vx1 = xForTs(viewStartMs);
    final vx2 = math.max(vx1 + 12, xForTs(viewEndMs)).clamp(0.0, size.width);
    final viewRect = RRect.fromRectAndRadius(
      Rect.fromLTRB(vx1, 1, vx2, size.height - 1),
      const Radius.circular(5),
    );
    canvas.drawRRect(
      viewRect,
      Paint()..color = Formatters.withOpacityCompat(accentColor, 0.16),
    );
    canvas.drawRRect(
      viewRect,
      Paint()
        ..color = Formatters.withOpacityCompat(accentColor, 0.75)
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1.4,
    );
  }

  @override
  bool shouldRepaint(covariant _MiniScrubberPainter oldDelegate) {
    return oldDelegate.samples != samples ||
        oldDelegate.rangeStartMs != rangeStartMs ||
        oldDelegate.rangeEndMs != rangeEndMs ||
        oldDelegate.viewStartMs != viewStartMs ||
        oldDelegate.viewEndMs != viewEndMs ||
        oldDelegate.accentColor != accentColor;
  }
}
