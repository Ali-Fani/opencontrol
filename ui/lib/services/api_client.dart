import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:http/http.dart' as http;
import 'package:web_socket_channel/web_socket_channel.dart';

import '../models/models.dart';

enum ConnectionStateStatus {
  connecting,
  connected,
  reconnecting,
  disconnected,
}

class ApiException implements Exception {
  ApiException(this.message, [this.statusCode]);

  final String message;
  final int? statusCode;

  @override
  String toString() =>
      statusCode != null ? 'ApiException($statusCode): $message' : message;
}

class OpenControlApiClient {
  OpenControlApiClient({
    this.baseUrl = 'http://127.0.0.1:47621/api/v1',
    this.wsUrl = 'ws://127.0.0.1:47621/api/v1/ws',
    http.Client? httpClient,
  }) : _http = httpClient ?? http.Client() {
    reloadAuthToken();
  }

  static String? cachedAuthToken;

  final String baseUrl;
  final String wsUrl;
  final http.Client _http;
  String? _authToken;

  String? reloadAuthToken() {
    try {
      final candidates = <String>[
        if (Platform.environment['LOCALAPPDATA']?.isNotEmpty ?? false)
          '${Platform.environment['LOCALAPPDATA']}\\OpenControl\\auth.token',
        r'C:\ProgramData\OpenControl\auth.token',
      ];
      for (final path in candidates) {
        final f = File(path);
        if (f.existsSync()) {
          final tok = f.readAsStringSync().trim();
          if (tok.isNotEmpty) {
            _authToken = tok;
            cachedAuthToken = tok;
            return tok;
          }
        }
      }
    } catch (_) {}
    return _authToken;
  }

  Map<String, String> _headers({bool jsonBody = false}) {
    final headers = <String, String>{
      'Accept': 'application/json',
      if (jsonBody) 'Content-Type': 'application/json',
    };
    final tok = _authToken ?? reloadAuthToken();
    if (tok != null && tok.isNotEmpty) {
      headers['Authorization'] = 'Bearer $tok';
    }
    return headers;
  }

  WebSocketChannel? _channel;
  StreamSubscription<dynamic>? _wsSub;
  Timer? _reconnectTimer;
  int _reconnectAttempt = 0;
  bool _disposed = false;

  final StreamController<WsMessage> _messageController =
      StreamController<WsMessage>.broadcast();
  final StreamController<ConnectionStateStatus> _connectionController =
      StreamController<ConnectionStateStatus>.broadcast();

  ConnectionStateStatus _connectionStatus = ConnectionStateStatus.disconnected;

  Stream<WsMessage> get messages => _messageController.stream;
  Stream<ConnectionStateStatus> get connectionChanges =>
      _connectionController.stream;
  ConnectionStateStatus get connectionStatus => _connectionStatus;

  void _setStatus(ConnectionStateStatus next) {
    if (_connectionStatus == next) return;
    _connectionStatus = next;
    if (!_connectionController.isClosed) {
      _connectionController.add(next);
    }
  }

  void connectWebSocket() {
    if (_disposed) return;
    _reconnectTimer?.cancel();
    _closeWebSocketOnly();
    _setStatus(
      _reconnectAttempt == 0
          ? ConnectionStateStatus.connecting
          : ConnectionStateStatus.reconnecting,
    );

    try {
      final tok = reloadAuthToken();
      final uri = tok != null && tok.isNotEmpty
          ? Uri.parse(wsUrl).replace(queryParameters: {'token': tok})
          : Uri.parse(wsUrl);
      final channel = WebSocketChannel.connect(uri);
      _channel = channel;

      channel.ready.then((_) {
        if (_disposed || _channel != channel) return;
        _reconnectAttempt = 0;
        _setStatus(ConnectionStateStatus.connected);
      }).catchError((Object _) {
        if (_disposed || _channel != channel) return;
        _scheduleReconnect();
      });

      _wsSub = channel.stream.listen(
        (dynamic raw) {
          if (_disposed) return;
          if (_connectionStatus != ConnectionStateStatus.connected) {
            _reconnectAttempt = 0;
            _setStatus(ConnectionStateStatus.connected);
          }
          if (raw is String) {
            try {
              final decoded = jsonDecode(raw);
              if (decoded is Map<String, dynamic>) {
                final msg = WsMessage.fromJson(decoded);
                if (msg != null && !_messageController.isClosed) {
                  _messageController.add(msg);
                }
              }
            } catch (_) {
              // Ignore malformed frames without dropping the stream.
            }
          }
        },
        onError: (Object _) => _scheduleReconnect(),
        onDone: _scheduleReconnect,
        cancelOnError: true,
      );
    } catch (_) {
      _scheduleReconnect();
    }
  }

  void _scheduleReconnect() {
    if (_disposed) return;
    _closeWebSocketOnly();
    _reconnectAttempt++;
    _setStatus(ConnectionStateStatus.reconnecting);
    final delaySecs = (_reconnectAttempt * 2).clamp(1, 15);
    _reconnectTimer?.cancel();
    _reconnectTimer = Timer(Duration(seconds: delaySecs), connectWebSocket);
  }

  void _closeWebSocketOnly() {
    _wsSub?.cancel();
    _wsSub = null;
    _channel?.sink.close();
    _channel = null;
  }

  Uri _uri(String path, [Map<String, String>? query]) {
    final base = Uri.parse('$baseUrl$path');
    if (query == null || query.isEmpty) return base;
    return base.replace(queryParameters: query);
  }

  Future<dynamic> _getJson(
    String path, [
    Map<String, String>? query,
    Duration timeout = const Duration(seconds: 6),
  ]) async {
    var response = await _http
        .get(_uri(path, query), headers: _headers())
        .timeout(timeout);
    if (response.statusCode == 401) {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      reloadAuthToken();
      response = await _http
          .get(_uri(path, query), headers: _headers())
          .timeout(timeout);
    }
    if (response.statusCode < 200 || response.statusCode >= 300) {
      throw ApiException(
        response.body.isNotEmpty ? response.body : 'Request failed',
        response.statusCode,
      );
    }
    return jsonDecode(response.body);
  }

  Future<dynamic> _postJson(String path, Map<String, dynamic> body) async {
    final encoded = jsonEncode(body);
    var response = await _http
        .post(_uri(path), headers: _headers(jsonBody: true), body: encoded)
        .timeout(const Duration(seconds: 6));
    if (response.statusCode == 401) {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      reloadAuthToken();
      response = await _http
          .post(_uri(path), headers: _headers(jsonBody: true), body: encoded)
          .timeout(const Duration(seconds: 6));
    }
    if (response.statusCode < 200 || response.statusCode >= 300) {
      throw ApiException(
        response.body.isNotEmpty ? response.body : 'Request failed',
        response.statusCode,
      );
    }
    return jsonDecode(response.body);
  }

  Future<dynamic> _putJson(String path, Map<String, dynamic> body) async {
    final encoded = jsonEncode(body);
    var response = await _http
        .put(_uri(path), headers: _headers(jsonBody: true), body: encoded)
        .timeout(const Duration(seconds: 6));
    if (response.statusCode == 401) {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      reloadAuthToken();
      response = await _http
          .put(_uri(path), headers: _headers(jsonBody: true), body: encoded)
          .timeout(const Duration(seconds: 6));
    }
    if (response.statusCode < 200 || response.statusCode >= 300) {
      throw ApiException(
        response.body.isNotEmpty ? response.body : 'Request failed',
        response.statusCode,
      );
    }
    return jsonDecode(response.body);
  }

  Future<HealthStatus> getHealth() async {
    final data = await _getJson('/health') as Map<String, dynamic>;
    return HealthStatus.fromJson(data);
  }

  Future<LiveSnapshot> getLiveSnapshot() async {
    final data = await _getJson('/live') as Map<String, dynamic>;
    return LiveSnapshot.fromJson(data);
  }

  Future<List<SystemSample>> getSystemHistory({
    required int fromMs,
    required int toMs,
    int maxPoints = 360,
  }) async {
    final data = await _getJson(
      '/history/system',
      {
        'from_ms': '$fromMs',
        'to_ms': '$toMs',
        'max_points': '$maxPoints',
      },
      const Duration(seconds: 20),
    ) as List<dynamic>;
    return data
        .map((e) => SystemSample.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<DiskSample>> getDiskHistory({
    required int fromMs,
    required int toMs,
    String? diskId,
    int maxPoints = 360,
  }) async {
    final query = <String, String>{
      'from_ms': '$fromMs',
      'to_ms': '$toMs',
      'max_points': '$maxPoints',
      if (diskId != null && diskId.isNotEmpty) 'disk_id': diskId,
    };
    final data = await _getJson(
      '/history/disks',
      query,
      const Duration(seconds: 20),
    ) as List<dynamic>;
    return data
        .map((e) => DiskSample.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<NetIfSample>> getNetIfHistory({
    required int fromMs,
    required int toMs,
    String? ifId,
    int maxPoints = 360,
  }) async {
    final query = <String, String>{
      'from_ms': '$fromMs',
      'to_ms': '$toMs',
      'max_points': '$maxPoints',
      if (ifId != null && ifId.isNotEmpty) 'if_id': ifId,
    };
    final data = await _getJson(
      '/history/network-interfaces',
      query,
      const Duration(seconds: 20),
    ) as List<dynamic>;
    return data
        .map((e) => NetIfSample.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<GpuDeviceSample>> getGpuHistory({
    required int fromMs,
    required int toMs,
    String? gpuId,
    int maxPoints = 600,
  }) async {
    final query = <String, String>{
      'from_ms': '$fromMs',
      'to_ms': '$toMs',
      'max_points': '$maxPoints',
      if (gpuId != null && gpuId.isNotEmpty) 'gpu_id': gpuId,
    };
    final data = await _getJson(
      '/history/gpus',
      query,
      const Duration(seconds: 20),
    ) as List<dynamic>;
    return data
        .map((e) => GpuDeviceSample.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<AppAggregate>> getTopApps({
    required int fromMs,
    required int toMs,
    SortMetric sortBy = SortMetric.cpu,
    String? diskId,
    String? ifId,
    int limit = 100,
  }) async {
    final data = await _getJson(
      '/history/apps',
      {
        'from_ms': '$fromMs',
        'to_ms': '$toMs',
        'sort': sortBy.wireName,
        if (diskId != null && diskId.isNotEmpty) 'disk_id': diskId,
        if (ifId != null && ifId.isNotEmpty) 'if_id': ifId,
        'limit': '$limit',
      },
      const Duration(seconds: 20),
    ) as List<dynamic>;
    return data
        .map((e) => AppAggregate.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<void> shutdownService() async {
    await _postJson('/service/shutdown', const {});
  }

  Future<List<BinaryInfo>> listBinaries({
    String? search,
    bool unsignedOnly = false,
    int limit = 500,
  }) async {
    final query = <String, String>{
      'limit': '$limit',
      if (unsignedOnly) 'unsigned_only': 'true',
      if (search != null && search.trim().isNotEmpty) 'search': search.trim(),
    };
    final data = await _getJson('/binaries', query) as List<dynamic>;
    return data
        .map((e) => BinaryInfo.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<BinaryDetail> getBinaryDetail(int binaryId) async {
    final data = await _getJson('/binaries/$binaryId') as Map<String, dynamic>;
    return BinaryDetail.fromJson(data);
  }

  Future<OpenFilesResponse> getBinaryOpenFiles(
    int binaryId, {
    int limit = 5000,
  }) async {
    final data = await _getJson(
      '/binaries/$binaryId/files',
      {'limit': '$limit'},
      const Duration(seconds: 20),
    ) as Map<String, dynamic>;
    return OpenFilesResponse.fromJson(data);
  }

  Future<OpenFilesResponse> getProcessOpenFiles(
    int pid, {
    int limit = 5000,
  }) async {
    final data = await _getJson(
      '/processes/$pid/files',
      {'limit': '$limit'},
      const Duration(seconds: 20),
    ) as Map<String, dynamic>;
    return OpenFilesResponse.fromJson(data);
  }

  Future<FileTraceSnapshot> startFileTrace({
    List<int> pids = const [],
    int? binaryId,
  }) async {
    final data = await _postJson('/file-trace/start', {
      'pids': pids,
      if (binaryId != null) 'binary_id': binaryId,
    }) as Map<String, dynamic>;
    return FileTraceSnapshot.fromJson(data);
  }

  Future<FileTraceSnapshot> getFileTrace() async {
    final data = await _getJson('/file-trace') as Map<String, dynamic>;
    return FileTraceSnapshot.fromJson(data);
  }

  Future<FileTraceSnapshot> stopFileTrace() async {
    final data = await _postJson('/file-trace/stop', const {})
        as Map<String, dynamic>;
    return FileTraceSnapshot.fromJson(data);
  }

  Future<FileHistoryStatus> getFileHistoryStatus() async {
    final data = await _getJson('/file-history/status') as Map<String, dynamic>;
    return FileHistoryStatus.fromJson(data);
  }

  Future<FileHistoryStatus> updateFileHistoryConfig({
    required bool enabled,
    required int retentionDays,
  }) async {
    final data = await _putJson('/file-history/config', {
      'enabled': enabled,
      'retention_days': retentionDays,
    }) as Map<String, dynamic>;
    return FileHistoryStatus.fromJson(data);
  }

  Future<List<FileHistoryEntry>> getFileHistory({
    int? binaryId,
    int? fromMs,
    int? toMs,
    String? query,
    int limit = 1000,
  }) async {
    final data = await _getJson(
      '/file-history',
      {
        'limit': '$limit',
        if (binaryId != null) 'binary_id': '$binaryId',
        if (fromMs != null) 'from_ms': '$fromMs',
        if (toMs != null) 'to_ms': '$toMs',
        if (query != null && query.trim().isNotEmpty) 'q': query.trim(),
      },
      const Duration(seconds: 15),
    ) as Map<String, dynamic>;
    return (data['entries'] as List<dynamic>? ?? const [])
        .map((e) => FileHistoryEntry.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<void> clearFileHistory() async {
    var response = await _http
        .delete(_uri('/file-history'), headers: _headers())
        .timeout(const Duration(seconds: 15));
    if (response.statusCode == 401) {
      await Future<void>.delayed(const Duration(milliseconds: 150));
      reloadAuthToken();
      response = await _http
          .delete(_uri('/file-history'), headers: _headers())
          .timeout(const Duration(seconds: 15));
    }
    if (response.statusCode < 200 || response.statusCode >= 300) {
      throw ApiException(
        response.body.isNotEmpty ? response.body : 'Request failed',
        response.statusCode,
      );
    }
  }

  Future<List<SecurityEvent>> getEvents({
    int? fromMs,
    int? toMs,
    EventType? eventType,
    int? binaryId,
    int limit = 250,
  }) async {
    final query = <String, String>{
      'limit': '$limit',
      if (fromMs != null) 'from_ms': '$fromMs',
      if (toMs != null) 'to_ms': '$toMs',
      if (eventType != null) 'event_type': eventType.wireName,
      if (binaryId != null) 'binary_id': '$binaryId',
    };
    final data = await _getJson('/events', query) as List<dynamic>;
    return data
        .map((e) => SecurityEvent.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<List<TimelinePin>> listPins({int? fromMs, int? toMs}) async {
    final query = <String, String>{
      if (fromMs != null) 'from_ms': '$fromMs',
      if (toMs != null) 'to_ms': '$toMs',
    };
    final data = await _getJson('/pins', query) as List<dynamic>;
    return data
        .map((e) => TimelinePin.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<TimelinePin> createPin({
    required int tsMs,
    required String label,
    String note = '',
  }) async {
    final data = await _postJson('/pins', {
      'ts_ms': tsMs,
      'label': label,
      'note': note,
    }) as Map<String, dynamic>;
    return TimelinePin.fromJson(data);
  }

  Future<List<AppRule>> listRules() async {
    final data = await _getJson('/rules') as List<dynamic>;
    return data
        .map((e) => AppRule.fromJson(e as Map<String, dynamic>))
        .toList();
  }

  Future<ControlActionResult> killBinary(int binaryId) async {
    final data = await _postJson('/controls/kill', {'binary_id': binaryId})
        as Map<String, dynamic>;
    return ControlActionResult.fromJson(data);
  }

  Future<ControlActionResult> setBinaryDisabled(
    int binaryId,
    bool disabled,
  ) async {
    final data = await _postJson('/controls/disable', {
      'binary_id': binaryId,
      'disabled': disabled,
    }) as Map<String, dynamic>;
    return ControlActionResult.fromJson(data);
  }

  Future<ControlActionResult> setBinaryNetworkBlocked(
    int binaryId,
    bool blocked,
  ) async {
    final data = await _postJson('/controls/network', {
      'binary_id': binaryId,
      'blocked': blocked,
    }) as Map<String, dynamic>;
    return ControlActionResult.fromJson(data);
  }

  Future<ControlActionResult> setBinaryPriority(
    int binaryId,
    String priority,
  ) async {
    final data = await _postJson('/controls/priority', {
      'binary_id': binaryId,
      'priority': priority,
    }) as Map<String, dynamic>;
    return ControlActionResult.fromJson(data);
  }

  Future<AlertConfig> getAlertConfig() async {
    final data = await _getJson('/alerts/config') as Map<String, dynamic>;
    return AlertConfig.fromJson(data);
  }

  Future<AlertConfig> updateAlertConfig(AlertConfig config) async {
    final data = await _putJson('/alerts/config', config.toJson())
        as Map<String, dynamic>;
    return AlertConfig.fromJson(data);
  }

  Future<void> setTelemetryEnabled(bool enabled) async {
    await _putJson('/telemetry/config', {'enabled': enabled});
  }

  Future<bool> sendTestTelemetryReport() async {
    try {
      await _postJson('/telemetry/test', const {});
      return true;
    } catch (_) {
      return false;
    }
  }

  Future<PerDeviceConfig> getPerDeviceConfig() async {
    final data =
        await _getJson('/settings/per-device-metrics') as Map<String, dynamic>;
    return PerDeviceConfig.fromJson(data);
  }

  Future<PerDeviceConfig> updatePerDeviceConfig(PerDeviceConfig config) async {
    final data = await _putJson(
      '/settings/per-device-metrics',
      config.toJson(),
    ) as Map<String, dynamic>;
    return PerDeviceConfig.fromJson(data);
  }

  void dispose() {
    _disposed = true;
    _reconnectTimer?.cancel();
    _closeWebSocketOnly();
    _messageController.close();
    _connectionController.close();
    _http.close();
  }
}
