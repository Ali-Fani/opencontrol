import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';

import '../models/models.dart';
import '../services/api_client.dart';
import '../services/error_reporting_service.dart';

enum MonitorTab {
  cpu('CPU', '%'),
  memory('Memory', '%'),
  disk('Disk I/O', 'B/s'),
  network('Network', 'B/s'),
  gpu('GPU', '%');

  const MonitorTab(this.label, this.unit);

  final String label;
  final String unit;
}

enum TimeRangePreset {
  m1('1m', '1 minute', Duration(minutes: 1)),
  m5('5m', '5 minutes', Duration(minutes: 5)),
  m15('15m', '15 minutes', Duration(minutes: 15)),
  m30('30m', '30 minutes', Duration(minutes: 30)),
  h1('1h', '1 hour', Duration(hours: 1)),
  h3('3h', '3 hours', Duration(hours: 3)),
  h24('24h', '24 hours', Duration(hours: 24)),
  d7('7d', '7 days', Duration(days: 7)),
  d30('30d', '30 days', Duration(days: 30));

  const TimeRangePreset(this.label, this.longLabel, this.duration);

  final String label;
  final String longLabel;
  final Duration duration;
}

class MonitorController extends ChangeNotifier {
  MonitorController(this._api) {
    _wsSub = _api.messages.listen(_onWsMessage);
    _connSub = _api.connectionChanges.listen((status) {
      _connectionStatus = status;
      if (status == ConnectionStateStatus.connected) {
        refreshHealth();
        onConnectedResync?.call();
        if (_perDeviceMetricsEnabled || _selectedGpuId != null) {
          _fetchHistoryAndPins();
        }
      }
      notifyListeners();
    });
  }

  final OpenControlApiClient _api;
  StreamSubscription<WsMessage>? _wsSub;
  StreamSubscription<ConnectionStateStatus>? _connSub;
  Timer? _healthTimer;
  Timer? _appsRefreshTimer;
  Timer? _scrubberAppsDebounce;
  DateTime? _dndUntil;
  Timer? _dndTimer;
  Timer? _dndTickTimer;

  ConnectionStateStatus _connectionStatus = ConnectionStateStatus.disconnected;
  MonitorTab _activeTab = MonitorTab.cpu;
  TimeRangePreset _timeRange = TimeRangePreset.m5;
  int? _customRangeMinutes;
  bool _isLive = true;

  int? _customViewFromMs;
  int? _customViewToMs;

  List<SystemSample> _samples = [];
  List<RunningProcess> _liveProcesses = [];
  PerDeviceConfig _perDeviceConfig = const PerDeviceConfig();
  bool get _perDeviceMetricsEnabled => _perDeviceConfig.enabled;
  List<DiskSample> _liveDisks = [];
  List<NetIfSample> _liveInterfaces = [];
  List<GpuDeviceSample> _liveGpus = [];
  String? _selectedDiskId;
  String? _selectedIfId;
  String? _selectedGpuId;
  List<DiskSample> _selectedDiskHistory = [];
  List<NetIfSample> _selectedIfHistory = [];
  List<GpuDeviceSample> _selectedGpuHistory = [];
  final List<String> _knownDiskIds = [];
  final List<String> _knownIfIds = [];
  final List<String> _knownGpuIds = [];
  final Map<String, String> _diskLabels = {};
  final Map<String, String> _ifLabels = {};
  final Map<String, String> _gpuLabels = {};
  List<AppAggregate> _historicalApps = [];
  List<TimelinePin> _pins = [];
  List<AppRule> _rules = [];
  AlertConfig _alertConfig = AlertConfig.defaults();
  final StreamController<SecurityEvent> _alertToastController =
      StreamController<SecurityEvent>.broadcast();
  final List<SecurityEvent> _recentEvents = [];
  final Map<String, List<AppAggregate>> _hoverAppsCache = {};
  HealthStatus? _health;

  int? _selectedBinaryId;
  BinaryDetail? _selectedBinaryDetail;
  int? _eventsFilterBinaryId;
  int? _selectedTimestampMs;
  VoidCallback? onNavigateToEvents;
  VoidCallback? onConnectedResync;
  bool _loadingDetail = false;
  bool _loadingHistory = false;
  String? _lastError;
  int _diskHistoryGen = 0;
  int _ifHistoryGen = 0;
  int _gpuHistoryGen = 0;
  bool _loadingDiskHistory = false;
  bool _loadingIfHistory = false;
  bool _loadingGpuHistory = false;
  String? _diskHistoryError;
  String? _ifHistoryError;
  String? _gpuHistoryError;

  ConnectionStateStatus get connectionStatus => _connectionStatus;
  MonitorTab get activeTab => _activeTab;
  TimeRangePreset get timeRange => _timeRange;
  int? get customRangeMinutes => _customRangeMinutes;
  bool get isLive => _isLive;
  bool get hasCustomZoom =>
      _customViewFromMs != null && _customViewToMs != null;

  List<SystemSample> get samples => _samples;
  List<RunningProcess> get liveProcesses => _liveProcesses;
  bool get perDeviceMetricsEnabled => _perDeviceConfig.enabled;
  PerDeviceConfig get perDeviceConfig => _perDeviceConfig;
  List<DiskSample> get allLiveDisks => List.unmodifiable(_liveDisks);
  List<NetIfSample> get allLiveInterfaces => List.unmodifiable(_liveInterfaces);
  List<String> get allKnownDiskIds => List.unmodifiable(_knownDiskIds);
  List<String> get allKnownIfIds => List.unmodifiable(_knownIfIds);
  List<DiskSample> get liveDisks => _liveDisks
      .where((d) => !_perDeviceConfig.excludedDisks.contains(d.diskId))
      .toList();
  List<NetIfSample> get liveInterfaces => _liveInterfaces
      .where((n) => !_perDeviceConfig.excludedInterfaces.contains(n.ifId))
      .toList();
  List<GpuDeviceSample> get liveGpus => List.unmodifiable(_liveGpus);
  String? get selectedDiskId => _selectedDiskId;
  String? get selectedIfId => _selectedIfId;
  String? get selectedGpuId => _selectedGpuId;
  GpuDeviceSample? get selectedGpu {
    if (_selectedGpuId == null) return null;
    for (final g in _liveGpus) {
      if (g.gpuId == _selectedGpuId) return g;
    }
    return null;
  }

  List<DiskSample> get selectedDiskHistory => _selectedDiskHistory;
  List<NetIfSample> get selectedIfHistory => _selectedIfHistory;
  List<GpuDeviceSample> get selectedGpuHistory =>
      List.unmodifiable(_selectedGpuHistory);
  List<String> get knownDiskIds => _knownDiskIds
      .where((id) => !_perDeviceConfig.excludedDisks.contains(id))
      .toList();
  List<String> get knownIfIds => _knownIfIds
      .where((id) => !_perDeviceConfig.excludedInterfaces.contains(id))
      .toList();
  List<String> get knownGpuIds => List.unmodifiable(_knownGpuIds);

  String diskLabelFor(String diskId) {
    final label = _diskLabels[diskId];
    return (label != null && label.isNotEmpty) ? label : diskId;
  }

  String ifLabelFor(String ifId) {
    final label = _ifLabels[ifId];
    return (label != null && label.isNotEmpty) ? label : ifId;
  }

  String gpuLabelFor(String gpuId) {
    final label = _gpuLabels[gpuId];
    return (label != null && label.isNotEmpty) ? label : gpuId;
  }

  List<SystemSample> get chartSamples {
    if (_activeTab == MonitorTab.gpu && _selectedGpuId != null) {
      if (_selectedGpuHistory.isEmpty) return const [];
      final out = <SystemSample>[];
      var sysIdx = 0;
      for (final g in _selectedGpuHistory) {
        SystemSample? base;
        if (_samples.isNotEmpty) {
          while (sysIdx + 1 < _samples.length &&
              (_samples[sysIdx + 1].tsMs - g.tsMs).abs() <=
                  (_samples[sysIdx].tsMs - g.tsMs).abs()) {
            sysIdx++;
          }
          base = _samples[sysIdx];
        }
        out.add(
          SystemSample(
            tsMs: g.tsMs,
            cpuPct: base?.cpuPct ?? 0.0,
            memUsedBytes: base?.memUsedBytes ?? 0,
            memTotalBytes: base?.memTotalBytes ?? 0,
            diskReadBps: base?.diskReadBps ?? 0,
            diskWriteBps: base?.diskWriteBps ?? 0,
            netRxBps: base?.netRxBps ?? 0,
            netTxBps: base?.netTxBps ?? 0,
            gpuPct: g.utilizationPct,
            tempCpuC: base?.tempCpuC,
            tempGpuC: g.tempC,
            gpuVramUsedBytes: g.vramUsedBytes,
            gpuVramTotalBytes: g.vramTotalBytes,
            gpuPowerW: g.powerW,
            processCount: base?.processCount ?? 0,
          ),
        );
      }
      return out;
    }

    if (!_perDeviceMetricsEnabled) return _samples;

    if (_activeTab == MonitorTab.disk && _selectedDiskId != null) {
      if (_selectedDiskHistory.isEmpty) return const [];
      final out = <SystemSample>[];
      var sysIdx = 0;
      for (final d in _selectedDiskHistory) {
        SystemSample? base;
        if (_samples.isNotEmpty) {
          while (sysIdx + 1 < _samples.length &&
              (_samples[sysIdx + 1].tsMs - d.tsMs).abs() <=
                  (_samples[sysIdx].tsMs - d.tsMs).abs()) {
            sysIdx++;
          }
          base = _samples[sysIdx];
        }
        out.add(
          SystemSample(
            tsMs: d.tsMs,
            cpuPct: base?.cpuPct ?? 0.0,
            memUsedBytes: base?.memUsedBytes ?? 0,
            memTotalBytes: base?.memTotalBytes ?? 0,
            diskReadBps: d.readBps,
            diskWriteBps: d.writeBps,
            netRxBps: base?.netRxBps ?? 0,
            netTxBps: base?.netTxBps ?? 0,
            gpuPct: base?.gpuPct,
            tempCpuC: base?.tempCpuC,
            tempGpuC: base?.tempGpuC,
            processCount: base?.processCount ?? 0,
          ),
        );
      }
      return out;
    }

    if (_activeTab == MonitorTab.network && _selectedIfId != null) {
      if (_selectedIfHistory.isEmpty) return const [];
      final out = <SystemSample>[];
      var sysIdx = 0;
      for (final n in _selectedIfHistory) {
        SystemSample? base;
        if (_samples.isNotEmpty) {
          while (sysIdx + 1 < _samples.length &&
              (_samples[sysIdx + 1].tsMs - n.tsMs).abs() <=
                  (_samples[sysIdx].tsMs - n.tsMs).abs()) {
            sysIdx++;
          }
          base = _samples[sysIdx];
        }
        out.add(
          SystemSample(
            tsMs: n.tsMs,
            cpuPct: base?.cpuPct ?? 0.0,
            memUsedBytes: base?.memUsedBytes ?? 0,
            memTotalBytes: base?.memTotalBytes ?? 0,
            diskReadBps: base?.diskReadBps ?? 0,
            diskWriteBps: base?.diskWriteBps ?? 0,
            netRxBps: n.rxBps,
            netTxBps: n.txBps,
            gpuPct: base?.gpuPct,
            tempCpuC: base?.tempCpuC,
            tempGpuC: base?.tempGpuC,
            processCount: base?.processCount ?? 0,
          ),
        );
      }
      return out;
    }

    return _samples;
  }

  List<AppAggregate> get historicalApps => _historicalApps;
  List<TimelinePin> get pins => _pins;
  List<AppRule> get rules => _rules;
  AlertConfig get alertConfig => _alertConfig;
  DateTime? get dndUntil => _dndUntil;
  bool get isSnoozed => _dndUntil != null && DateTime.now().isBefore(_dndUntil!);
  bool get isDndActive => _alertConfig.doNotDisturb || isSnoozed;
  String get dndRemainingLabel {
    if (!isSnoozed) {
      return _alertConfig.doNotDisturb ? 'ON' : '';
    }
    final remaining = _dndUntil!.difference(DateTime.now());
    if (remaining.inMinutes >= 60) {
      final mins = remaining.inMinutes % 60;
      return mins == 0 ? '${remaining.inHours}h' : '${remaining.inHours}h ${mins}m';
    }
    if (remaining.inMinutes >= 1) {
      return '${remaining.inMinutes}m';
    }
    return '<1m';
  }
  Stream<SecurityEvent> get alertToasts => _alertToastController.stream;
  List<SecurityEvent> get recentEvents => _recentEvents;
  HealthStatus? get health => _health;
  bool get etwActive => _health?.etwActive ?? false;

  int? get selectedBinaryId => _selectedBinaryId;
  BinaryDetail? get selectedBinaryDetail => _selectedBinaryDetail;
  int? get eventsFilterBinaryId => _eventsFilterBinaryId;
  int? get selectedTimestampMs => _selectedTimestampMs;
  bool get loadingDetail => _loadingDetail;
  bool get loadingHistory => _loadingHistory;
  String? get lastError => _lastError;
  bool get loadingDiskHistory => _loadingDiskHistory;
  bool get loadingIfHistory => _loadingIfHistory;
  bool get loadingGpuHistory => _loadingGpuHistory;
  String? get gpuHistoryError => _gpuHistoryError;
  String? get activeDeviceHistoryError {
    if (_activeTab == MonitorTab.gpu && _selectedGpuId != null) {
      return _gpuHistoryError;
    }
    if (!_perDeviceMetricsEnabled) return null;
    if (_activeTab == MonitorTab.disk && _selectedDiskId != null) {
      return _diskHistoryError;
    }
    if (_activeTab == MonitorTab.network && _selectedIfId != null) {
      return _ifHistoryError;
    }
    return null;
  }

  Future<void> retrySelectedDeviceHistory() async {
    if (_activeTab == MonitorTab.gpu && _selectedGpuId != null) {
      await _fetchSelectedGpuHistory(_selectedGpuId!);
    } else if (_activeTab == MonitorTab.disk && _selectedDiskId != null) {
      await _fetchSelectedDiskHistory(_selectedDiskId!);
    } else if (_activeTab == MonitorTab.network && _selectedIfId != null) {
      await _fetchSelectedIfHistory(_selectedIfId!);
    }
  }

  SystemSample? get latestSample =>
      _samples.isNotEmpty ? _samples.last : null;

  Duration get activeRangeDuration => _customRangeMinutes != null
      ? Duration(minutes: _customRangeMinutes!)
      : _timeRange.duration;

  int get momentWindowSecs {
    final ms = activeRangeDuration.inMilliseconds;
    if (ms <= 3600000) return 1;
    if (ms <= 24 * 3600000) return 10;
    return 60;
  }

  String get activeRangeLabel => _customRangeMinutes != null
      ? 'Last $_customRangeMinutes min'
      : _timeRange.longLabel;

  int get rangeEndMs {
    if (_isLive && _samples.isNotEmpty) {
      final now = DateTime.now().millisecondsSinceEpoch;
      return _samples.last.tsMs > now ? _samples.last.tsMs : now;
    }
    if (_samples.isNotEmpty && _customViewToMs != null) {
      return _samples.last.tsMs > _customViewToMs!
          ? _samples.last.tsMs
          : _customViewToMs!;
    }
    return DateTime.now().millisecondsSinceEpoch;
  }

  int get rangeStartMs => rangeEndMs - activeRangeDuration.inMilliseconds;

  int get defaultLiveViewportMs {
    final totalMs = activeRangeDuration.inMilliseconds;
    if (totalMs <= 90 * 1000) return totalMs;
    if (totalMs <= 15 * 60 * 1000) return 60 * 1000;
    if (totalMs <= 60 * 60 * 1000) return 5 * 60 * 1000;
    return (totalMs * 0.2).round();
  }

  (int, int) get activeViewportMs {
    if (_customViewFromMs != null && _customViewToMs != null) {
      return (_customViewFromMs!, _customViewToMs!);
    }
    final end = rangeEndMs;
    return (end - defaultLiveViewportMs, end);
  }

  (int, int) get activeWindowMs => activeViewportMs;

  Future<void> initialize() async {
    _api.connectWebSocket();
    await Future.wait([
      refreshHealth(),
      _loadInitialData(),
    ]);

    _healthTimer = Timer.periodic(
      const Duration(seconds: 15),
      (_) => refreshHealth(),
    );
    _appsRefreshTimer = Timer.periodic(
      const Duration(seconds: 10),
      (_) {
        if (_isLive && _connectionStatus == ConnectionStateStatus.connected) {
          _refreshHistoricalAppsForCurrentWindow();
        }
      },
    );
  }

  Future<void> _loadInitialData() async {
    await Future.wait([
      _fetchHistoryAndPins(),
      _fetchLiveFallback(),
      _fetchInitialEvents(),
      refreshRules(),
      refreshAlertConfig(),
    ]);
  }

  Future<void> refreshAlertConfig() async {
    try {
      _alertConfig = await _api.getAlertConfig();
      notifyListeners();
    } catch (_) {}
  }

  Future<void> _saveAlertConfig(AlertConfig next) async {
    _alertConfig = next;
    notifyListeners();
    try {
      _alertConfig = await _api.updateAlertConfig(next);
      notifyListeners();
    } catch (_) {}
  }

  Future<void> setAlertsEnabled(bool enabled) =>
      _saveAlertConfig(_alertConfig.copyWith(enabled: enabled));

  Future<void> setDoNotDisturb(bool dnd) {
    if (!dnd) {
      cancelSnooze();
    }
    return _saveAlertConfig(_alertConfig.copyWith(doNotDisturb: dnd));
  }

  void snoozeAlerts(Duration duration) {
    _dndTimer?.cancel();
    _dndTickTimer?.cancel();
    _dndUntil = DateTime.now().add(duration);
    _dndTimer = Timer(duration, () {
      _dndUntil = null;
      _dndTickTimer?.cancel();
      _dndTickTimer = null;
      notifyListeners();
    });
    _dndTickTimer = Timer.periodic(const Duration(seconds: 30), (_) {
      if (!isSnoozed) {
        _dndUntil = null;
        _dndTickTimer?.cancel();
        _dndTickTimer = null;
      }
      notifyListeners();
    });
    notifyListeners();
  }

  void cancelSnooze() {
    _dndTimer?.cancel();
    _dndTimer = null;
    _dndTickTimer?.cancel();
    _dndTickTimer = null;
    if (_dndUntil != null) {
      _dndUntil = null;
      notifyListeners();
    }
  }

  Future<void> clearAllDnd() async {
    cancelSnooze();
    if (_alertConfig.doNotDisturb) {
      await setDoNotDisturb(false);
    }
  }

  Future<void> setAlertMode(String eventKey, AlertMode mode) {
    final nextModes = Map<String, AlertMode>.from(_alertConfig.modes);
    nextModes[eventKey] = mode;
    return _saveAlertConfig(_alertConfig.copyWith(modes: nextModes));
  }

  Future<void> resetAlertDefaults() =>
      _saveAlertConfig(AlertConfig.defaults());

  Future<void> addAlertExclusion(String path) {
    final trimmed = path.trim();
    if (trimmed.isEmpty) return Future.value();
    final next = List<String>.from(_alertConfig.excludedPaths);
    if (!next.any((p) => p.toLowerCase() == trimmed.toLowerCase())) {
      next.add(trimmed);
    }
    return _saveAlertConfig(_alertConfig.copyWith(excludedPaths: next));
  }

  Future<void> removeAlertExclusion(String path) {
    final next = _alertConfig.excludedPaths
        .where((p) => p.toLowerCase() != path.toLowerCase())
        .toList();
    return _saveAlertConfig(_alertConfig.copyWith(excludedPaths: next));
  }

  void emitTestAlert() {
    _alertToastController.add(
      SecurityEvent(
        id: 0,
        tsMs: DateTime.now().millisecondsSinceEpoch,
        eventType: EventType.cameraAccess,
        binaryId: null,
        pid: 4820,
        parentPid: null,
        severity: Severity.warning,
        summary: 'Webcam access detected by demo_app.exe',
        detailsJson: jsonEncode({
          'app_name': 'Demo Video Call',
          'path': r'C:\Program Files\DemoApp\demo_app.exe',
          'publisher': 'Demo Software Inc.',
          'signed': false,
          'capability': 'Webcam',
        }),
      ),
    );
  }

  Future<void> refreshRules() async {
    try {
      _rules = await _api.listRules();
      notifyListeners();
    } catch (_) {}
  }

  bool isBinaryDisabled(String path) {
    final target = path.toLowerCase();
    return _rules.any(
      (r) =>
          r.enabled &&
          r.action == 'disable' &&
          r.binaryPath?.toLowerCase() == target,
    );
  }

  bool isBinaryNetworkBlocked(String path) {
    final target = path.toLowerCase();
    return _rules.any(
      (r) =>
          r.enabled &&
          r.action == 'block_network' &&
          r.binaryPath?.toLowerCase() == target,
    );
  }

  String? pinnedPriorityFor(String path) {
    final target = path.toLowerCase();
    for (final r in _rules) {
      if (r.enabled &&
          r.binaryPath?.toLowerCase() == target &&
          r.action.startsWith('priority:')) {
        return r.action.substring('priority:'.length);
      }
    }
    return null;
  }

  Future<ControlActionResult> killBinary(int binaryId) async {
    try {
      final res = await _api.killBinary(binaryId);
      return res;
    } catch (e) {
      return ControlActionResult(
        ok: false,
        message: e.toString(),
        affectedPids: const [],
        elevationRequired: false,
      );
    }
  }

  Future<ControlActionResult> setBinaryDisabled(
    int binaryId,
    bool disabled,
  ) async {
    try {
      final res = await _api.setBinaryDisabled(binaryId, disabled);
      await refreshRules();
      return res;
    } catch (e) {
      return ControlActionResult(
        ok: false,
        message: e.toString(),
        affectedPids: const [],
        elevationRequired: false,
      );
    }
  }

  Future<ControlActionResult> setBinaryNetworkBlocked(
    int binaryId,
    bool blocked,
  ) async {
    try {
      final res = await _api.setBinaryNetworkBlocked(binaryId, blocked);
      await refreshRules();
      return res;
    } catch (e) {
      return ControlActionResult(
        ok: false,
        message: e.toString(),
        affectedPids: const [],
        elevationRequired: false,
      );
    }
  }

  Future<ControlActionResult> setBinaryPriority(
    int binaryId,
    String priority,
  ) async {
    try {
      final res = await _api.setBinaryPriority(binaryId, priority);
      await refreshRules();
      return res;
    } catch (e) {
      return ControlActionResult(
        ok: false,
        message: e.toString(),
        affectedPids: const [],
        elevationRequired: false,
      );
    }
  }

  /// Open file handles for every running process of a binary (or one [pid]).
  Future<OpenFilesResponse> fetchOpenFiles(int binaryId, {int? pid}) {
    return pid != null
        ? _api.getProcessOpenFiles(pid)
        : _api.getBinaryOpenFiles(binaryId);
  }

  /// Starts a live ETW file trace for one [pid] or every process of [binaryId].
  Future<FileTraceSnapshot> startFileTrace(int binaryId, {int? pid}) {
    return pid != null
        ? _api.startFileTrace(pids: [pid])
        : _api.startFileTrace(binaryId: binaryId);
  }

  Future<FileTraceSnapshot> pollFileTrace() => _api.getFileTrace();

  // ---- Persisted file access history (opt-in) ----

  Future<FileHistoryStatus> fetchFileHistoryStatus() =>
      _api.getFileHistoryStatus();

  Future<FileHistoryStatus> setFileHistory({
    required bool enabled,
    required int retentionDays,
  }) =>
      _api.updateFileHistoryConfig(
        enabled: enabled,
        retentionDays: retentionDays,
      );

  Future<List<FileHistoryEntry>> fetchFileHistory({
    int? binaryId,
    int? fromMs,
    int? toMs,
    String? query,
    int? limit,
  }) =>
      _api.getFileHistory(
        binaryId: binaryId,
        fromMs: fromMs,
        toMs: toMs,
        query: query,
        limit: limit ?? 1000,
      );

  Future<void> clearFileHistory() => _api.clearFileHistory();

  Future<FileTraceSnapshot> stopFileTrace() => _api.stopFileTrace();

  void openEventsForBinary(int binaryId) {
    _eventsFilterBinaryId = binaryId;
    notifyListeners();
    onNavigateToEvents?.call();
  }

  void clearEventsFilter() {
    if (_eventsFilterBinaryId != null) {
      _eventsFilterBinaryId = null;
      notifyListeners();
    }
  }

  void _updateKnownDevices(
    List<DiskSample> disks,
    List<NetIfSample> interfaces, [
    List<GpuDeviceSample> gpus = const [],
  ]) {
    _liveDisks = disks;
    _liveInterfaces = interfaces;
    _liveGpus = gpus;
    for (final d in disks) {
      if (d.diskId.isEmpty) continue;
      if (!_knownDiskIds.contains(d.diskId)) {
        _knownDiskIds.add(d.diskId);
      }
      if (d.label.isNotEmpty) {
        _diskLabels[d.diskId] = d.label;
      }
    }
    for (final n in interfaces) {
      if (n.ifId.isEmpty) continue;
      if (!_knownIfIds.contains(n.ifId)) {
        _knownIfIds.add(n.ifId);
      }
      if (n.label.isNotEmpty) {
        _ifLabels[n.ifId] = n.label;
      }
    }
    for (final g in gpus) {
      if (g.gpuId.isEmpty) continue;
      if (!_knownGpuIds.contains(g.gpuId)) {
        _knownGpuIds.add(g.gpuId);
      }
      if (g.name.isNotEmpty) {
        _gpuLabels[g.gpuId] = g.name;
      }
    }
  }

  void setPerDeviceConfig(PerDeviceConfig config) {
    _perDeviceConfig = config;
    if (!config.enabled) {
      _selectedDiskId = null;
      _selectedIfId = null;
      _selectedDiskHistory = [];
      _selectedIfHistory = [];
      _liveDisks = [];
      _liveInterfaces = [];
    } else {
      if (_selectedDiskId != null &&
          config.excludedDisks.contains(_selectedDiskId)) {
        _selectedDiskId = null;
        _selectedDiskHistory = [];
      }
      if (_selectedIfId != null &&
          config.excludedInterfaces.contains(_selectedIfId)) {
        _selectedIfId = null;
        _selectedIfHistory = [];
      }
    }
    notifyListeners();
  }

  void setPerDeviceMetricsEnabled(bool enabled) {
    if (_perDeviceConfig.enabled == enabled) return;
    setPerDeviceConfig(_perDeviceConfig.copyWith(enabled: enabled));
  }

  Future<void> setSelectedDiskId(String? diskId) async {
    if (_selectedDiskId == diskId) return;
    _diskHistoryGen++;
    _selectedDiskId = diskId;
    _selectedDiskHistory = [];
    _diskHistoryError = null;
    _loadingDiskHistory = false;
    notifyListeners();
    if (diskId != null && _perDeviceMetricsEnabled) {
      await _fetchSelectedDiskHistory(diskId);
    }
    if (!_isLive) {
      unawaited(_refreshHistoricalAppsForCurrentWindow());
    }
  }

  Future<void> setSelectedIfId(String? ifId) async {
    if (_selectedIfId == ifId) return;
    _ifHistoryGen++;
    _selectedIfId = ifId;
    _selectedIfHistory = [];
    _ifHistoryError = null;
    _loadingIfHistory = false;
    notifyListeners();
    if (ifId != null && _perDeviceMetricsEnabled) {
      await _fetchSelectedIfHistory(ifId);
    }
    if (!_isLive) {
      unawaited(_refreshHistoricalAppsForCurrentWindow());
    }
  }

  Future<void> setSelectedGpuId(String? gpuId) async {
    if (_selectedGpuId == gpuId) return;
    _gpuHistoryGen++;
    _selectedGpuId = gpuId;
    _selectedGpuHistory = [];
    _gpuHistoryError = null;
    _loadingGpuHistory = false;
    notifyListeners();
    if (gpuId != null) {
      await _fetchSelectedGpuHistory(gpuId);
    }
    if (!_isLive) {
      unawaited(_refreshHistoricalAppsForCurrentWindow());
    }
  }

  Future<void> _fetchSelectedDiskHistory(String diskId) async {
    final gen = ++_diskHistoryGen;
    final fromMs = rangeStartMs;
    final toMs = rangeEndMs;
    _loadingDiskHistory = true;
    _diskHistoryError = null;
    notifyListeners();
    try {
      final hist = await _api.getDiskHistory(
        fromMs: fromMs,
        toMs: toMs,
        diskId: diskId,
        maxPoints: 1200,
      );
      if (gen != _diskHistoryGen || _selectedDiskId != diskId) return;
      final merged = <int, DiskSample>{
        for (final s in hist) s.tsMs: s,
        for (final s in _selectedDiskHistory)
          if (s.tsMs > toMs && s.tsMs >= fromMs) s.tsMs: s,
      };
      var list = merged.values.toList()
        ..sort((a, b) => a.tsMs.compareTo(b.tsMs));
      if (list.length > 1500) {
        list = list.sublist(list.length - 1500);
      }
      _selectedDiskHistory = list;
      _diskHistoryError = null;
    } catch (e, st) {
      if (gen != _diskHistoryGen || _selectedDiskId != diskId) return;
      _diskHistoryError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      if (gen == _diskHistoryGen && _selectedDiskId == diskId) {
        _loadingDiskHistory = false;
        notifyListeners();
      }
    }
  }

  Future<void> _fetchSelectedIfHistory(String ifId) async {
    final gen = ++_ifHistoryGen;
    final fromMs = rangeStartMs;
    final toMs = rangeEndMs;
    _loadingIfHistory = true;
    _ifHistoryError = null;
    notifyListeners();
    try {
      final hist = await _api.getNetIfHistory(
        fromMs: fromMs,
        toMs: toMs,
        ifId: ifId,
        maxPoints: 1200,
      );
      if (gen != _ifHistoryGen || _selectedIfId != ifId) return;
      final merged = <int, NetIfSample>{
        for (final s in hist) s.tsMs: s,
        for (final s in _selectedIfHistory)
          if (s.tsMs > toMs && s.tsMs >= fromMs) s.tsMs: s,
      };
      var list = merged.values.toList()
        ..sort((a, b) => a.tsMs.compareTo(b.tsMs));
      if (list.length > 1500) {
        list = list.sublist(list.length - 1500);
      }
      _selectedIfHistory = list;
      _ifHistoryError = null;
    } catch (e, st) {
      if (gen != _ifHistoryGen || _selectedIfId != ifId) return;
      _ifHistoryError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      if (gen == _ifHistoryGen && _selectedIfId == ifId) {
        _loadingIfHistory = false;
        notifyListeners();
      }
    }
  }

  Future<void> _fetchSelectedGpuHistory(String gpuId) async {
    final gen = ++_gpuHistoryGen;
    final fromMs = rangeStartMs;
    final toMs = rangeEndMs;
    _loadingGpuHistory = true;
    _gpuHistoryError = null;
    notifyListeners();
    try {
      final hist = await _api.getGpuHistory(
        fromMs: fromMs,
        toMs: toMs,
        gpuId: gpuId,
        maxPoints: 1200,
      );
      if (gen != _gpuHistoryGen || _selectedGpuId != gpuId) return;
      final merged = <int, GpuDeviceSample>{
        for (final s in hist) s.tsMs: s,
        for (final s in _selectedGpuHistory)
          if (s.tsMs > toMs && s.tsMs >= fromMs) s.tsMs: s,
      };
      var list = merged.values.toList()
        ..sort((a, b) => a.tsMs.compareTo(b.tsMs));
      if (list.length > 1500) {
        list = list.sublist(list.length - 1500);
      }
      _selectedGpuHistory = list;
      _gpuHistoryError = null;
    } catch (e, st) {
      if (gen != _gpuHistoryGen || _selectedGpuId != gpuId) return;
      _gpuHistoryError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      if (gen == _gpuHistoryGen && _selectedGpuId == gpuId) {
        _loadingGpuHistory = false;
        notifyListeners();
      }
    }
  }

  Future<void> _fetchLiveFallback() async {
    try {
      final snapshot = await _api.getLiveSnapshot();
      _liveProcesses = snapshot.processes;
      _updateKnownDevices(snapshot.disks, snapshot.interfaces, snapshot.gpus);
      if (_isLive && _samples.isEmpty) {
        _samples = [snapshot.system];
      }
      _lastError = null;
      notifyListeners();
    } catch (e) {
      _lastError = e.toString();
      notifyListeners();
    }
  }

  Future<void> _fetchInitialEvents() async {
    try {
      final events = await _api.getEvents(limit: 120);
      _recentEvents
        ..clear()
        ..addAll(events);
      notifyListeners();
    } catch (_) {}
  }

  Future<void> refreshHealth() async {
    try {
      _health = await _api.getHealth();
      _lastError = null;
      notifyListeners();
    } catch (e) {
      _lastError = e.toString();
      notifyListeners();
    }
  }

  void reconnect() {
    _api.connectWebSocket();
  }

  void setActiveTab(MonitorTab tab) {
    if (_activeTab == tab) return;
    _activeTab = tab;
    notifyListeners();
    if (!_isLive) {
      if (_selectedTimestampMs != null) {
        inspectMoment(
          _selectedTimestampMs!,
          activeViewportMs.$1,
          activeViewportMs.$2,
        );
      } else {
        _refreshHistoricalAppsForCurrentWindow();
      }
    }
  }

  Future<void> setTimeRange(TimeRangePreset preset) async {
    _timeRange = preset;
    _customRangeMinutes = null;
    _customViewFromMs = null;
    _customViewToMs = null;
    _selectedTimestampMs = null;
    _isLive = true;
    notifyListeners();
    await _fetchHistoryAndPins();
  }

  Future<void> setCustomLastMinutes(int minutes) async {
    final clamped = minutes.clamp(1, 43200);
    _customRangeMinutes = clamped;
    _customViewFromMs = null;
    _customViewToMs = null;
    _selectedTimestampMs = null;
    _isLive = true;
    notifyListeners();
    await _fetchHistoryAndPins();
  }

  void setViewportWindow(int fromMs, int toMs) {
    if (toMs - fromMs < 5000) return;
    final rStart = rangeStartMs;
    final rEnd = rangeEndMs;
    final clampedFrom = fromMs.clamp(rStart, rEnd - 5000);
    final clampedTo = toMs.clamp(clampedFrom + 5000, rEnd);

    _selectedTimestampMs = null;
    _customViewFromMs = clampedFrom;
    _customViewToMs = clampedTo;
    _isLive = clampedTo >= rEnd - 1500;
    notifyListeners();

    _scrubberAppsDebounce?.cancel();
    _scrubberAppsDebounce = Timer(
      const Duration(milliseconds: 180),
      _refreshHistoricalAppsForCurrentWindow,
    );
  }

  Future<void> inspectMoment(int tsMs, int viewFromMs, int viewToMs) async {
    _customViewFromMs = viewFromMs;
    _customViewToMs = viewToMs;
    _selectedTimestampMs = tsMs;
    _isLive = false;
    _loadingHistory = true;
    notifyListeners();

    Future<List<AppAggregate>> fetchApps() async {
      final halfMs = momentWindowSecs * 500;
      final sortMetric = _sortMetricForTab(_activeTab);
      final diskId = _activeEtwDiskId();
      final ifId = _activeEtwIfId();
      var apps = await _api.getTopApps(
        fromMs: tsMs - halfMs,
        toMs: tsMs + halfMs,
        sortBy: sortMetric,
        diskId: diskId,
        ifId: ifId,
        limit: 100,
      );
      if (apps.isEmpty) {
        apps = await _api.getTopApps(
          fromMs: tsMs - 3000,
          toMs: tsMs + 3000,
          sortBy: sortMetric,
          diskId: diskId,
          ifId: ifId,
          limit: 100,
        );
      }
      return apps;
    }

    try {
      List<AppAggregate> apps;
      try {
        apps = await fetchApps();
      } on TimeoutException {
        await Future<void>.delayed(const Duration(milliseconds: 600));
        apps = await fetchApps();
      }
      _historicalApps = apps;
      _lastError = null;
    } catch (e, st) {
      _lastError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      _loadingHistory = false;
      notifyListeners();
    }
  }

  Future<void> setCustomZoomWindow(int fromMs, int toMs) async {
    if (toMs - fromMs < 2000) return;
    _customViewFromMs = fromMs;
    _customViewToMs = toMs;
    _selectedTimestampMs = null;
    _isLive = false;
    notifyListeners();
    await _refreshHistoricalAppsForCurrentWindow();
  }

  Future<void> returnToLive() async {
    _customViewFromMs = null;
    _customViewToMs = null;
    _selectedTimestampMs = null;
    _isLive = true;
    notifyListeners();
    await _fetchHistoryAndPins();
  }

  Future<void> _fetchHistoryAndPins() async {
    _loadingHistory = true;
    notifyListeners();

    final fromMs = rangeStartMs;
    final toMs = rangeEndMs;
    final (viewFrom, viewTo) = activeViewportMs;
    final diskId = _perDeviceMetricsEnabled ? _selectedDiskId : null;
    final ifId = _perDeviceMetricsEnabled ? _selectedIfId : null;

    if (diskId != null) {
      unawaited(_fetchSelectedDiskHistory(diskId));
    }
    if (ifId != null) {
      unawaited(_fetchSelectedIfHistory(ifId));
    }
    if (_selectedGpuId != null) {
      unawaited(_fetchSelectedGpuHistory(_selectedGpuId!));
    }

    Future<List<dynamic>> fetchAll() => Future.wait([
          _api.getSystemHistory(fromMs: fromMs, toMs: toMs, maxPoints: 1200),
          _api.getTopApps(
            fromMs: viewFrom,
            toMs: viewTo,
            sortBy: _sortMetricForTab(_activeTab),
            diskId: _activeEtwDiskId(),
            ifId: _activeEtwIfId(),
            limit: 100,
          ),
          _api.listPins(fromMs: fromMs, toMs: toMs),
        ]);

    try {
      List<dynamic> results;
      try {
        results = await fetchAll();
      } on TimeoutException {
        await Future<void>.delayed(const Duration(milliseconds: 800));
        results = await fetchAll();
      }
      _samples = results[0] as List<SystemSample>;
      _historicalApps = results[1] as List<AppAggregate>;
      _pins = results[2] as List<TimelinePin>;
      _lastError = null;
    } catch (e, st) {
      _lastError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      _loadingHistory = false;
      notifyListeners();
    }
  }

  String? _activeEtwDiskId() {
    if (!etwActive || !_perDeviceMetricsEnabled) return null;
    return _activeTab == MonitorTab.disk ? _selectedDiskId : null;
  }

  String? _activeEtwIfId() {
    if (!etwActive || !_perDeviceMetricsEnabled) return null;
    return _activeTab == MonitorTab.network ? _selectedIfId : null;
  }

  Future<void> _refreshHistoricalAppsForCurrentWindow() async {
    final (fromMs, toMs) = activeViewportMs;
    try {
      _historicalApps = await _api.getTopApps(
        fromMs: fromMs,
        toMs: toMs,
        sortBy: _sortMetricForTab(_activeTab),
        diskId: _activeEtwDiskId(),
        ifId: _activeEtwIfId(),
        limit: 100,
      );
      notifyListeners();
    } catch (_) {}
  }

  Future<List<AppAggregate>> getAppsAtMoment(int tsMs) async {
    final diskId = _activeEtwDiskId();
    final ifId = _activeEtwIfId();
    final devKey = diskId ?? ifId ?? 'all';
    final winSecs = momentWindowSecs;
    final key = '${_activeTab.name}_${devKey}_${tsMs ~/ (winSecs * 1000)}';
    final cached = _hoverAppsCache[key];
    if (cached != null) return cached;

    try {
      final halfMs = winSecs * 500;
      final apps = await _api.getTopApps(
        fromMs: tsMs - halfMs,
        toMs: tsMs + halfMs,
        sortBy: _sortMetricForTab(_activeTab),
        diskId: diskId,
        ifId: ifId,
        limit: 150,
      );
      if (_hoverAppsCache.length >= 60) {
        _hoverAppsCache.remove(_hoverAppsCache.keys.first);
      }
      _hoverAppsCache[key] = apps;
      return apps;
    } catch (_) {
      return const [];
    }
  }

  SortMetric _sortMetricForTab(MonitorTab tab) {
    return switch (tab) {
      MonitorTab.cpu => SortMetric.cpu,
      MonitorTab.memory => SortMetric.mem,
      MonitorTab.disk => SortMetric.disk,
      MonitorTab.network => SortMetric.net,
      MonitorTab.gpu => SortMetric.gpu,
    };
  }

  void _onWsMessage(WsMessage message) {
    switch (message) {
      case WsSnapshotMessage(:final snapshot):
        _liveProcesses = snapshot.processes;
        _updateKnownDevices(snapshot.disks, snapshot.interfaces, snapshot.gpus);
        if (_isLive) {
          final cutoff =
              snapshot.system.tsMs - activeRangeDuration.inMilliseconds;
          if (_samples.isEmpty || snapshot.system.tsMs > _samples.last.tsMs) {
            _samples = [..._samples, snapshot.system]
                .where((s) => s.tsMs >= cutoff)
                .toList();
            if (_samples.length > 1500) {
              _samples = _samples.sublist(_samples.length - 1500);
            }
          }
          if (_perDeviceMetricsEnabled && _selectedDiskId != null) {
            for (final d in snapshot.disks) {
              if (d.diskId == _selectedDiskId) {
                if (_selectedDiskHistory.isEmpty ||
                    d.tsMs > _selectedDiskHistory.last.tsMs) {
                  _selectedDiskHistory = [..._selectedDiskHistory, d]
                      .where((s) => s.tsMs >= cutoff)
                      .toList();
                  if (_selectedDiskHistory.length > 1500) {
                    _selectedDiskHistory = _selectedDiskHistory
                        .sublist(_selectedDiskHistory.length - 1500);
                  }
                }
                break;
              }
            }
          }
          if (_perDeviceMetricsEnabled && _selectedIfId != null) {
            for (final n in snapshot.interfaces) {
              if (n.ifId == _selectedIfId) {
                if (_selectedIfHistory.isEmpty ||
                    n.tsMs > _selectedIfHistory.last.tsMs) {
                  _selectedIfHistory = [..._selectedIfHistory, n]
                      .where((s) => s.tsMs >= cutoff)
                      .toList();
                  if (_selectedIfHistory.length > 1500) {
                    _selectedIfHistory = _selectedIfHistory
                        .sublist(_selectedIfHistory.length - 1500);
                  }
                }
                break;
              }
            }
          }
          if (_selectedGpuId != null) {
            for (final g in snapshot.gpus) {
              if (g.gpuId == _selectedGpuId) {
                if (_selectedGpuHistory.isEmpty ||
                    g.tsMs > _selectedGpuHistory.last.tsMs) {
                  _selectedGpuHistory = [..._selectedGpuHistory, g]
                      .where((s) => s.tsMs >= cutoff)
                      .toList();
                  if (_selectedGpuHistory.length > 1500) {
                    _selectedGpuHistory = _selectedGpuHistory
                        .sublist(_selectedGpuHistory.length - 1500);
                  }
                }
                break;
              }
            }
          }
          if (_customViewFromMs != null && _customViewToMs != null) {
            final span = _customViewToMs! - _customViewFromMs!;
            _customViewToMs = snapshot.system.tsMs;
            _customViewFromMs = snapshot.system.tsMs - span;
          }
        }
        notifyListeners();
      case WsEventMessage(:final event):
        _recentEvents.insert(0, event);
        if (_recentEvents.length > 250) {
          _recentEvents.removeLast();
        }
        if (_shouldTriggerToast(event)) {
          _alertToastController.add(event);
        }
        notifyListeners();
    }
  }

  bool _shouldTriggerToast(SecurityEvent event) {
    if (!_alertConfig.enabled || isDndActive) return false;
    final mode = _alertConfig.modeFor(event.eventType.wireName);
    if (mode != AlertMode.showAlert) return false;
    final details = event.parsedDetails;
    final path = details?['path']?.toString().toLowerCase();
    if (path != null &&
        _alertConfig.excludedPaths.any((e) => e.toLowerCase() == path)) {
      return false;
    }
    return true;
  }

  Future<TimelinePin?> addPin({
    required int tsMs,
    required String label,
    String note = '',
  }) async {
    try {
      final pin = await _api.createPin(tsMs: tsMs, label: label, note: note);
      _pins = [..._pins, pin]..sort((a, b) => a.tsMs.compareTo(b.tsMs));
      notifyListeners();
      return pin;
    } catch (e) {
      _lastError = e.toString();
      notifyListeners();
      return null;
    }
  }

  Future<void> selectBinary(int binaryId) async {
    _selectedBinaryId = binaryId;
    _loadingDetail = true;
    notifyListeners();
    try {
      _selectedBinaryDetail = await _api.getBinaryDetail(binaryId);
    } catch (e, st) {
      _lastError = e.toString();
      ErrorReportingService.instance.captureError(e, st);
    } finally {
      _loadingDetail = false;
      notifyListeners();
    }
  }

  void clearSelectedBinary() {
    _selectedBinaryId = null;
    _selectedBinaryDetail = null;
    notifyListeners();
  }

  @override
  void dispose() {
    _healthTimer?.cancel();
    _appsRefreshTimer?.cancel();
    _scrubberAppsDebounce?.cancel();
    _dndTimer?.cancel();
    _dndTickTimer?.cancel();
    _wsSub?.cancel();
    _connSub?.cancel();
    _alertToastController.close();
    super.dispose();
  }
}
