import 'dart:convert';

enum EventType {
  processStart('process_start', 'Process Start'),
  processExit('process_exit', 'Process Exit'),
  binaryFirstSeen('binary_first_seen', 'New App Launch'),
  unsignedLaunch('unsigned_launch', 'Unsigned App Launch'),
  hashChanged('hash_changed', 'App Updated'),
  timelinePin('timeline_pin', 'Timeline Pin'),
  appKilled('app_killed', 'App Killed'),
  appDisabled('app_disabled', 'App Disabled'),
  networkBlocked('network_blocked', 'Network Blocked'),
  priorityChanged('priority_changed', 'CPU Priority'),
  cameraAccess('camera_access', 'Camera Access'),
  micAccess('mic_access', 'Mic Access'),
  locationAccess('location_access', 'Location Tracking'),
  hostsFileChanged('hosts_file_changed', 'Hosts File Changes'),
  newStartupApp('new_startup_app', 'New Startup App'),
  newBrowserExtension('new_browser_extension', 'New Browser Extension');

  const EventType(this.wireName, this.displayName);

  final String wireName;
  final String displayName;

  static EventType fromWire(String? value) {
    for (final item in EventType.values) {
      if (item.wireName == value) return item;
    }
    return EventType.processStart;
  }
}

enum Severity {
  info('info', 'Info'),
  notice('notice', 'Notice'),
  warning('warning', 'Warning'),
  critical('critical', 'Critical');

  const Severity(this.wireName, this.displayName);

  final String wireName;
  final String displayName;

  static Severity fromWire(String? value) {
    for (final item in Severity.values) {
      if (item.wireName == value) return item;
    }
    return Severity.info;
  }
}

enum SortMetric {
  cpu('cpu', 'CPU'),
  mem('mem', 'Memory'),
  disk('disk', 'Disk'),
  net('net', 'Network'),
  gpu('gpu', 'GPU'),
  gpuVram('gpu_vram', 'GPU VRAM');

  const SortMetric(this.wireName, this.displayName);

  final String wireName;
  final String displayName;
}

class SystemSample {
  const SystemSample({
    required this.tsMs,
    required this.cpuPct,
    required this.memUsedBytes,
    required this.memTotalBytes,
    required this.diskReadBps,
    required this.diskWriteBps,
    required this.netRxBps,
    required this.netTxBps,
    required this.gpuPct,
    required this.tempCpuC,
    required this.tempGpuC,
    this.gpuVramUsedBytes,
    this.gpuVramTotalBytes,
    this.gpuPowerW,
    required this.processCount,
  });

  final int tsMs;
  final double cpuPct;
  final int memUsedBytes;
  final int memTotalBytes;
  final int diskReadBps;
  final int diskWriteBps;
  final int netRxBps;
  final int netTxBps;
  final double? gpuPct;
  final double? tempCpuC;
  final double? tempGpuC;
  final int? gpuVramUsedBytes;
  final int? gpuVramTotalBytes;
  final double? gpuPowerW;
  final int processCount;

  double get memPct =>
      memTotalBytes > 0 ? (memUsedBytes / memTotalBytes) * 100.0 : 0.0;

  int get totalDiskBps => diskReadBps + diskWriteBps;
  int get totalNetBps => netRxBps + netTxBps;

  factory SystemSample.fromJson(Map<String, dynamic> json) {
    return SystemSample(
      tsMs: (json['ts_ms'] as num).toInt(),
      cpuPct: (json['cpu_pct'] as num).toDouble(),
      memUsedBytes: (json['mem_used_bytes'] as num).toInt(),
      memTotalBytes: (json['mem_total_bytes'] as num).toInt(),
      diskReadBps: (json['disk_read_bps'] as num).toInt(),
      diskWriteBps: (json['disk_write_bps'] as num).toInt(),
      netRxBps: (json['net_rx_bps'] as num).toInt(),
      netTxBps: (json['net_tx_bps'] as num).toInt(),
      gpuPct: (json['gpu_pct'] as num?)?.toDouble(),
      tempCpuC: (json['temp_cpu_c'] as num?)?.toDouble(),
      tempGpuC: (json['temp_gpu_c'] as num?)?.toDouble(),
      gpuVramUsedBytes: (json['gpu_vram_used_bytes'] as num?)?.toInt(),
      gpuVramTotalBytes: (json['gpu_vram_total_bytes'] as num?)?.toInt(),
      gpuPowerW: (json['gpu_power_w'] as num?)?.toDouble(),
      processCount: (json['process_count'] as num).toInt(),
    );
  }
}

class AppMetricSample {
  const AppMetricSample({
    required this.tsMs,
    required this.binaryId,
    required this.cpuPct,
    required this.memBytes,
    required this.diskReadBps,
    required this.diskWriteBps,
    required this.netRxBps,
    required this.netTxBps,
    required this.gpuPct,
    this.gpuVramBytes,
    required this.instanceCount,
  });

  final int tsMs;
  final int binaryId;
  final double cpuPct;
  final int memBytes;
  final int diskReadBps;
  final int diskWriteBps;
  final int netRxBps;
  final int netTxBps;
  final double? gpuPct;
  final int? gpuVramBytes;
  final int instanceCount;

  factory AppMetricSample.fromJson(Map<String, dynamic> json) {
    return AppMetricSample(
      tsMs: (json['ts_ms'] as num).toInt(),
      binaryId: (json['binary_id'] as num).toInt(),
      cpuPct: (json['cpu_pct'] as num).toDouble(),
      memBytes: (json['mem_bytes'] as num).toInt(),
      diskReadBps: (json['disk_read_bps'] as num).toInt(),
      diskWriteBps: (json['disk_write_bps'] as num).toInt(),
      netRxBps: (json['net_rx_bps'] as num).toInt(),
      netTxBps: (json['net_tx_bps'] as num).toInt(),
      gpuPct: (json['gpu_pct'] as num?)?.toDouble(),
      gpuVramBytes: (json['gpu_vram_bytes'] as num?)?.toInt(),
      instanceCount: (json['instance_count'] as num).toInt(),
    );
  }
}

class AppAggregate {
  const AppAggregate({
    required this.binaryId,
    required this.name,
    required this.path,
    required this.company,
    required this.signerCn,
    required this.isSigned,
    required this.avgCpuPct,
    required this.maxCpuPct,
    required this.avgMemBytes,
    required this.maxMemBytes,
    required this.totalDiskReadBytes,
    required this.totalDiskWriteBytes,
    required this.totalNetRxBytes,
    required this.totalNetTxBytes,
    this.avgGpuPct = 0.0,
    this.maxGpuPct = 0.0,
    this.avgGpuVramBytes = 0,
    this.maxGpuVramBytes = 0,
    required this.maxInstanceCount,
  });

  final int binaryId;
  final String name;
  final String path;
  final String? company;
  final String? signerCn;
  final bool isSigned;
  final double avgCpuPct;
  final double maxCpuPct;
  final int avgMemBytes;
  final int maxMemBytes;
  final int totalDiskReadBytes;
  final int totalDiskWriteBytes;
  final int totalNetRxBytes;
  final int totalNetTxBytes;
  final double avgGpuPct;
  final double maxGpuPct;
  final int avgGpuVramBytes;
  final int maxGpuVramBytes;
  final int maxInstanceCount;

  int get totalDiskBytes => totalDiskReadBytes + totalDiskWriteBytes;
  int get totalNetBytes => totalNetRxBytes + totalNetTxBytes;

  factory AppAggregate.fromJson(Map<String, dynamic> json) {
    return AppAggregate(
      binaryId: (json['binary_id'] as num).toInt(),
      name: json['name'] as String,
      path: json['path'] as String,
      company: json['company'] as String?,
      signerCn: json['signer_cn'] as String?,
      isSigned: json['is_signed'] as bool? ?? false,
      avgCpuPct: (json['avg_cpu_pct'] as num).toDouble(),
      maxCpuPct: (json['max_cpu_pct'] as num).toDouble(),
      avgMemBytes: (json['avg_mem_bytes'] as num).toInt(),
      maxMemBytes: (json['max_mem_bytes'] as num).toInt(),
      totalDiskReadBytes: (json['total_disk_read_bytes'] as num).toInt(),
      totalDiskWriteBytes: (json['total_disk_write_bytes'] as num).toInt(),
      totalNetRxBytes: (json['total_net_rx_bytes'] as num).toInt(),
      totalNetTxBytes: (json['total_net_tx_bytes'] as num).toInt(),
      avgGpuPct: (json['avg_gpu_pct'] as num? ?? 0).toDouble(),
      maxGpuPct: (json['max_gpu_pct'] as num? ?? 0).toDouble(),
      avgGpuVramBytes: (json['avg_gpu_vram_bytes'] as num? ?? 0).toInt(),
      maxGpuVramBytes: (json['max_gpu_vram_bytes'] as num? ?? 0).toInt(),
      maxInstanceCount: (json['max_instance_count'] as num).toInt(),
    );
  }
}

class BinaryInfo {
  const BinaryInfo({
    required this.id,
    required this.path,
    required this.name,
    required this.sha256,
    required this.fileSize,
    required this.company,
    required this.description,
    required this.fileVersion,
    required this.signerCn,
    required this.isSigned,
    required this.firstSeenMs,
    required this.lastSeenMs,
  });

  final int id;
  final String path;
  final String name;
  final String? sha256;
  final int? fileSize;
  final String? company;
  final String? description;
  final String? fileVersion;
  final String? signerCn;
  final bool isSigned;
  final int firstSeenMs;
  final int lastSeenMs;

  String get publisherLabel {
    if (signerCn != null && signerCn!.trim().isNotEmpty) return signerCn!.trim();
    if (company != null && company!.trim().isNotEmpty) return company!.trim();
    return isSigned ? 'Verified Publisher' : 'Unsigned / Unknown';
  }

  factory BinaryInfo.fromJson(Map<String, dynamic> json) {
    return BinaryInfo(
      id: (json['id'] as num).toInt(),
      path: json['path'] as String,
      name: json['name'] as String,
      sha256: json['sha256'] as String?,
      fileSize: (json['file_size'] as num?)?.toInt(),
      company: json['company'] as String?,
      description: json['description'] as String?,
      fileVersion: json['file_version'] as String?,
      signerCn: json['signer_cn'] as String?,
      isSigned: json['is_signed'] as bool? ?? false,
      firstSeenMs: (json['first_seen_ms'] as num).toInt(),
      lastSeenMs: (json['last_seen_ms'] as num).toInt(),
    );
  }
}

class RunningProcess {
  const RunningProcess({
    required this.pid,
    required this.parentPid,
    required this.binaryId,
    required this.name,
    required this.path,
    required this.user,
    required this.startTimeMs,
    required this.cpuPct,
    required this.memBytes,
    required this.diskReadBps,
    required this.diskWriteBps,
    this.netRxBps = 0,
    this.netTxBps = 0,
    this.gpuPct,
    this.gpuVramBytes,
    this.gpuSharedBytes,
    this.isApp = false,
    this.displayName,
    this.sigPending = false,
    required this.isSigned,
    required this.signerCn,
  });

  final int pid;
  final int? parentPid;
  final int binaryId;
  final String name;
  final String path;
  final String? user;
  final int startTimeMs;
  final double cpuPct;
  final int memBytes;
  final int diskReadBps;
  final int diskWriteBps;
  final int netRxBps;
  final int netTxBps;
  final double? gpuPct;
  final int? gpuVramBytes;
  final int? gpuSharedBytes;
  final bool isApp;
  final String? displayName;
  final bool sigPending;
  final bool isSigned;
  final String? signerCn;

  int get totalDiskBps => diskReadBps + diskWriteBps;
  int get totalNetBps => netRxBps + netTxBps;

  factory RunningProcess.fromJson(Map<String, dynamic> json) {
    return RunningProcess(
      pid: (json['pid'] as num).toInt(),
      parentPid: (json['parent_pid'] as num?)?.toInt(),
      binaryId: (json['binary_id'] as num).toInt(),
      name: json['name'] as String,
      path: json['path'] as String,
      user: json['user'] as String?,
      startTimeMs: (json['start_time_ms'] as num).toInt(),
      cpuPct: (json['cpu_pct'] as num).toDouble(),
      memBytes: (json['mem_bytes'] as num).toInt(),
      diskReadBps: (json['disk_read_bps'] as num).toInt(),
      diskWriteBps: (json['disk_write_bps'] as num).toInt(),
      netRxBps: (json['net_rx_bps'] as num?)?.toInt() ?? 0,
      netTxBps: (json['net_tx_bps'] as num?)?.toInt() ?? 0,
      gpuPct: (json['gpu_pct'] as num?)?.toDouble(),
      gpuVramBytes: (json['gpu_vram_bytes'] as num?)?.toInt(),
      gpuSharedBytes: (json['gpu_shared_bytes'] as num?)?.toInt(),
      isApp: json['is_app'] as bool? ?? false,
      displayName: json['display_name'] as String?,
      sigPending: json['sig_pending'] as bool? ?? false,
      isSigned: json['is_signed'] as bool? ?? false,
      signerCn: json['signer_cn'] as String?,
    );
  }
}

class SecurityEvent {
  const SecurityEvent({
    required this.id,
    required this.tsMs,
    required this.eventType,
    required this.binaryId,
    required this.pid,
    required this.parentPid,
    required this.severity,
    required this.summary,
    required this.detailsJson,
  });

  final int id;
  final int tsMs;
  final EventType eventType;
  final int? binaryId;
  final int? pid;
  final int? parentPid;
  final Severity severity;
  final String summary;
  final String detailsJson;

  Map<String, dynamic>? get parsedDetails {
    if (detailsJson.trim().isEmpty) return null;
    try {
      final decoded = jsonDecode(detailsJson);
      if (decoded is Map<String, dynamic>) return decoded;
    } catch (_) {}
    return null;
  }

  factory SecurityEvent.fromJson(Map<String, dynamic> json) {
    return SecurityEvent(
      id: (json['id'] as num).toInt(),
      tsMs: (json['ts_ms'] as num).toInt(),
      eventType: EventType.fromWire(json['event_type'] as String?),
      binaryId: (json['binary_id'] as num?)?.toInt(),
      pid: (json['pid'] as num?)?.toInt(),
      parentPid: (json['parent_pid'] as num?)?.toInt(),
      severity: Severity.fromWire(json['severity'] as String?),
      summary: json['summary'] as String? ?? '',
      detailsJson: json['details_json'] as String? ?? '{}',
    );
  }
}

class TimelinePin {
  const TimelinePin({
    required this.id,
    required this.tsMs,
    required this.label,
    required this.note,
    required this.createdAtMs,
  });

  final int id;
  final int tsMs;
  final String label;
  final String note;
  final int createdAtMs;

  factory TimelinePin.fromJson(Map<String, dynamic> json) {
    return TimelinePin(
      id: (json['id'] as num).toInt(),
      tsMs: (json['ts_ms'] as num).toInt(),
      label: json['label'] as String? ?? '',
      note: json['note'] as String? ?? '',
      createdAtMs: (json['created_at_ms'] as num).toInt(),
    );
  }
}

class BinaryDetail {
  const BinaryDetail({
    required this.binary,
    required this.recentEvents,
    required this.recentMetrics,
  });

  final BinaryInfo binary;
  final List<SecurityEvent> recentEvents;
  final List<AppMetricSample> recentMetrics;

  factory BinaryDetail.fromJson(Map<String, dynamic> json) {
    return BinaryDetail(
      binary: BinaryInfo.fromJson(json['binary'] as Map<String, dynamic>),
      recentEvents: (json['recent_events'] as List<dynamic>? ?? const [])
          .map((e) => SecurityEvent.fromJson(e as Map<String, dynamic>))
          .toList(),
      recentMetrics: (json['recent_metrics'] as List<dynamic>? ?? const [])
          .map((e) => AppMetricSample.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

class HealthStatus {
  const HealthStatus({
    required this.version,
    required this.uptimeSecs,
    required this.dataDir,
    required this.sys1sRows,
    required this.app1sRows,
    required this.binaryCount,
    required this.eventCount,
    required this.activeModules,
    this.isElevated = false,
    this.etwActive = false,
    this.sentryConfigured = false,
  });

  final String version;
  final int uptimeSecs;
  final String dataDir;
  final int sys1sRows;
  final int app1sRows;
  final int binaryCount;
  final int eventCount;
  final List<String> activeModules;
  final bool isElevated;
  final bool etwActive;
  final bool sentryConfigured;

  factory HealthStatus.fromJson(Map<String, dynamic> json) {
    return HealthStatus(
      version: json['version'] as String? ?? '0.1.0',
      uptimeSecs: (json['uptime_secs'] as num? ?? 0).toInt(),
      dataDir: json['data_dir'] as String? ?? '',
      sys1sRows: (json['sys_1s_rows'] as num? ?? 0).toInt(),
      app1sRows: (json['app_1s_rows'] as num? ?? 0).toInt(),
      binaryCount: (json['binary_count'] as num? ?? 0).toInt(),
      eventCount: (json['event_count'] as num? ?? 0).toInt(),
      activeModules: (json['active_modules'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .toList(),
      isElevated: json['is_elevated'] as bool? ?? false,
      etwActive: json['etw_active'] as bool? ?? false,
      sentryConfigured: json['sentry_configured'] as bool? ?? false,
    );
  }
}

class DiskSample {
  const DiskSample({
    required this.tsMs,
    required this.diskId,
    required this.label,
    required this.readBps,
    required this.writeBps,
    this.raidGroup,
    this.isRaidVirtual = false,
  });

  final int tsMs;
  final String diskId;
  final String label;
  final int readBps;
  final int writeBps;
  final String? raidGroup;
  final bool isRaidVirtual;

  int get totalBps => readBps + writeBps;

  factory DiskSample.fromJson(Map<String, dynamic> json) {
    return DiskSample(
      tsMs: (json['ts_ms'] as num? ?? 0).toInt(),
      diskId: json['disk_id'] as String? ?? '',
      label: json['label'] as String? ?? '',
      readBps: (json['read_bps'] as num? ?? 0).toInt(),
      writeBps: (json['write_bps'] as num? ?? 0).toInt(),
      raidGroup: json['raid_group'] as String?,
      isRaidVirtual: json['is_raid_virtual'] as bool? ?? false,
    );
  }
}

class NetIfSample {
  const NetIfSample({
    required this.tsMs,
    required this.ifId,
    required this.label,
    required this.rxBps,
    required this.txBps,
    this.parentIfId,
    this.ifKind,
    this.description,
  });

  final int tsMs;
  final String ifId;
  final String label;
  final int rxBps;
  final int txBps;
  final String? parentIfId;
  final String? ifKind;
  final String? description;

  int get totalBps => rxBps + txBps;

  factory NetIfSample.fromJson(Map<String, dynamic> json) {
    return NetIfSample(
      tsMs: (json['ts_ms'] as num? ?? 0).toInt(),
      ifId: json['if_id'] as String? ?? '',
      label: json['label'] as String? ?? '',
      rxBps: (json['rx_bps'] as num? ?? 0).toInt(),
      txBps: (json['tx_bps'] as num? ?? 0).toInt(),
      parentIfId: json['parent_if_id'] as String?,
      ifKind: json['if_kind'] as String?,
      description: json['description'] as String?,
    );
  }
}

class PerDeviceConfig {
  const PerDeviceConfig({
    this.enabled = false,
    this.etwEnabled = false,
    this.excludedDisks = const [],
    this.excludedInterfaces = const [],
  });

  final bool enabled;
  final bool etwEnabled;
  final List<String> excludedDisks;
  final List<String> excludedInterfaces;

  PerDeviceConfig copyWith({
    bool? enabled,
    bool? etwEnabled,
    List<String>? excludedDisks,
    List<String>? excludedInterfaces,
  }) {
    return PerDeviceConfig(
      enabled: enabled ?? this.enabled,
      etwEnabled: etwEnabled ?? this.etwEnabled,
      excludedDisks: excludedDisks ?? this.excludedDisks,
      excludedInterfaces: excludedInterfaces ?? this.excludedInterfaces,
    );
  }

  Map<String, dynamic> toJson() {
    return {
      'enabled': enabled,
      'etw_enabled': etwEnabled,
      'excluded_disks': excludedDisks,
      'excluded_interfaces': excludedInterfaces,
    };
  }

  factory PerDeviceConfig.fromJson(Map<String, dynamic> json) {
    return PerDeviceConfig(
      enabled: json['enabled'] as bool? ?? false,
      etwEnabled: json['etw_enabled'] as bool? ?? false,
      excludedDisks: (json['excluded_disks'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .toList(),
      excludedInterfaces:
          (json['excluded_interfaces'] as List<dynamic>? ?? const [])
              .map((e) => e.toString())
              .toList(),
    );
  }
}

class GpuDeviceSample {
  const GpuDeviceSample({
    required this.tsMs,
    required this.gpuId,
    required this.name,
    required this.vendor,
    required this.utilizationPct,
    this.engine3dPct,
    this.engineCopyPct,
    this.engineVideoDecodePct,
    this.engineVideoEncodePct,
    this.engineComputePct,
    this.vramUsedBytes = 0,
    this.vramTotalBytes = 0,
    this.sharedMemUsedBytes = 0,
    this.sharedMemTotalBytes = 0,
    this.tempC,
    this.tempHotspotC,
    this.powerW,
    this.powerLimitW,
    this.clockCoreMhz,
    this.clockMemMhz,
    this.fanSpeedPct,
    this.fanRpm,
  });

  final int tsMs;
  final String gpuId;
  final String name;
  final String vendor;
  final double utilizationPct;
  final double? engine3dPct;
  final double? engineCopyPct;
  final double? engineVideoDecodePct;
  final double? engineVideoEncodePct;
  final double? engineComputePct;
  final int vramUsedBytes;
  final int vramTotalBytes;
  final int sharedMemUsedBytes;
  final int sharedMemTotalBytes;
  final double? tempC;
  final double? tempHotspotC;
  final double? powerW;
  final double? powerLimitW;
  final int? clockCoreMhz;
  final int? clockMemMhz;
  final double? fanSpeedPct;
  final int? fanRpm;

  double get vramPct =>
      vramTotalBytes > 0 ? (vramUsedBytes / vramTotalBytes) * 100.0 : 0.0;

  factory GpuDeviceSample.fromJson(Map<String, dynamic> json) {
    return GpuDeviceSample(
      tsMs: (json['ts_ms'] as num? ?? 0).toInt(),
      gpuId: json['gpu_id'] as String? ?? '',
      name: json['name'] as String? ?? '',
      vendor: json['vendor'] as String? ?? '',
      utilizationPct: (json['utilization_pct'] as num? ?? 0).toDouble(),
      engine3dPct: (json['engine_3d_pct'] as num?)?.toDouble(),
      engineCopyPct: (json['engine_copy_pct'] as num?)?.toDouble(),
      engineVideoDecodePct:
          (json['engine_video_decode_pct'] as num?)?.toDouble(),
      engineVideoEncodePct:
          (json['engine_video_encode_pct'] as num?)?.toDouble(),
      engineComputePct: (json['engine_compute_pct'] as num?)?.toDouble(),
      vramUsedBytes: (json['vram_used_bytes'] as num? ?? 0).toInt(),
      vramTotalBytes: (json['vram_total_bytes'] as num? ?? 0).toInt(),
      sharedMemUsedBytes: (json['shared_mem_used_bytes'] as num? ?? 0).toInt(),
      sharedMemTotalBytes:
          (json['shared_mem_total_bytes'] as num? ?? 0).toInt(),
      tempC: (json['temp_c'] as num?)?.toDouble(),
      tempHotspotC: (json['temp_hotspot_c'] as num?)?.toDouble(),
      powerW: (json['power_w'] as num?)?.toDouble(),
      powerLimitW: (json['power_limit_w'] as num?)?.toDouble(),
      clockCoreMhz: (json['clock_core_mhz'] as num?)?.toInt(),
      clockMemMhz: (json['clock_mem_mhz'] as num?)?.toInt(),
      fanSpeedPct: (json['fan_speed_pct'] as num?)?.toDouble(),
      fanRpm: (json['fan_rpm'] as num?)?.toInt(),
    );
  }
}

class LiveSnapshot {
  const LiveSnapshot({
    required this.system,
    required this.processes,
    this.disks = const [],
    this.interfaces = const [],
    this.gpus = const [],
  });

  final SystemSample system;
  final List<RunningProcess> processes;
  final List<DiskSample> disks;
  final List<NetIfSample> interfaces;
  final List<GpuDeviceSample> gpus;

  factory LiveSnapshot.fromJson(Map<String, dynamic> json) {
    return LiveSnapshot(
      system: SystemSample.fromJson(json['system'] as Map<String, dynamic>),
      processes: (json['processes'] as List<dynamic>? ?? const [])
          .map((e) => RunningProcess.fromJson(e as Map<String, dynamic>))
          .toList(),
      disks: (json['disks'] as List<dynamic>? ?? const [])
          .map((e) => DiskSample.fromJson(e as Map<String, dynamic>))
          .toList(),
      interfaces: (json['interfaces'] as List<dynamic>? ?? const [])
          .map((e) => NetIfSample.fromJson(e as Map<String, dynamic>))
          .toList(),
      gpus: (json['gpus'] as List<dynamic>? ?? const [])
          .map((e) => GpuDeviceSample.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

sealed class WsMessage {
  const WsMessage();

  static WsMessage? fromJson(Map<String, dynamic> json) {
    final kind = json['kind'] as String?;
    final payload = json['payload'];
    if (payload is! Map<String, dynamic>) return null;
    return switch (kind) {
      'snapshot' => WsSnapshotMessage(LiveSnapshot.fromJson(payload)),
      'event' => WsEventMessage(SecurityEvent.fromJson(payload)),
      _ => null,
    };
  }
}

class AppRule {
  const AppRule({
    required this.id,
    required this.name,
    required this.binaryPath,
    required this.signerCn,
    required this.action,
    required this.enabled,
    required this.createdAtMs,
  });

  final int id;
  final String name;
  final String? binaryPath;
  final String? signerCn;
  final String action;
  final bool enabled;
  final int createdAtMs;

  factory AppRule.fromJson(Map<String, dynamic> json) {
    return AppRule(
      id: (json['id'] as num).toInt(),
      name: json['name'] as String,
      binaryPath: json['binary_path'] as String?,
      signerCn: json['signer_cn'] as String?,
      action: json['action'] as String,
      enabled: json['enabled'] as bool? ?? true,
      createdAtMs: (json['created_at_ms'] as num).toInt(),
    );
  }
}

class ControlActionResult {
  const ControlActionResult({
    required this.ok,
    required this.message,
    required this.affectedPids,
    required this.elevationRequired,
  });

  final bool ok;
  final String message;
  final List<int> affectedPids;
  final bool elevationRequired;

  factory ControlActionResult.fromJson(Map<String, dynamic> json) {
    return ControlActionResult(
      ok: json['ok'] as bool? ?? false,
      message: json['message'] as String? ?? '',
      affectedPids: (json['affected_pids'] as List<dynamic>? ?? const [])
          .map((e) => (e as num).toInt())
          .toList(),
      elevationRequired: json['elevation_required'] as bool? ?? false,
    );
  }
}

enum AlertMode {
  showAlert('show_alert', 'Show Alert'),
  logOnly('log_only', "Don't Show Alert"),
  disabled('disabled', 'Disable Detection');

  const AlertMode(this.wireName, this.label);

  final String wireName;
  final String label;

  static AlertMode fromWire(String? value) {
    for (final m in AlertMode.values) {
      if (m.wireName == value) return m;
    }
    return AlertMode.logOnly;
  }
}

class AlertConfig {
  const AlertConfig({
    required this.enabled,
    required this.doNotDisturb,
    required this.nativeWindowsToasts,
    required this.modes,
    required this.excludedPaths,
  });

  final bool enabled;
  final bool doNotDisturb;
  final bool nativeWindowsToasts;
  final Map<String, AlertMode> modes;
  final List<String> excludedPaths;

  factory AlertConfig.defaults() {
    return const AlertConfig(
      enabled: true,
      doNotDisturb: false,
      nativeWindowsToasts: false,
      modes: {
        'binary_first_seen': AlertMode.showAlert,
        'hash_changed': AlertMode.showAlert,
        'camera_access': AlertMode.showAlert,
        'mic_access': AlertMode.showAlert,
        'hosts_file_changed': AlertMode.showAlert,
        'new_startup_app': AlertMode.showAlert,
        'new_browser_extension': AlertMode.showAlert,
        'unsigned_launch': AlertMode.logOnly,
        'location_access': AlertMode.logOnly,
        'timeline_pin': AlertMode.logOnly,
      },
      excludedPaths: [],
    );
  }

  AlertMode modeFor(String eventKey) => modes[eventKey] ?? AlertMode.logOnly;

  AlertConfig copyWith({
    bool? enabled,
    bool? doNotDisturb,
    bool? nativeWindowsToasts,
    Map<String, AlertMode>? modes,
    List<String>? excludedPaths,
  }) {
    return AlertConfig(
      enabled: enabled ?? this.enabled,
      doNotDisturb: doNotDisturb ?? this.doNotDisturb,
      nativeWindowsToasts: nativeWindowsToasts ?? this.nativeWindowsToasts,
      modes: modes ?? this.modes,
      excludedPaths: excludedPaths ?? this.excludedPaths,
    );
  }

  Map<String, dynamic> toJson() {
    return {
      'enabled': enabled,
      'do_not_disturb': doNotDisturb,
      'native_windows_toasts': nativeWindowsToasts,
      'modes': modes.map((k, v) => MapEntry(k, v.wireName)),
      'excluded_paths': excludedPaths,
    };
  }

  factory AlertConfig.fromJson(Map<String, dynamic> json) {
    final rawModes = json['modes'] as Map<String, dynamic>? ?? const {};
    final parsedModes = <String, AlertMode>{};
    for (final entry in rawModes.entries) {
      parsedModes[entry.key] = AlertMode.fromWire(entry.value?.toString());
    }
    return AlertConfig(
      enabled: json['enabled'] as bool? ?? true,
      doNotDisturb: json['do_not_disturb'] as bool? ?? false,
      nativeWindowsToasts: json['native_windows_toasts'] as bool? ?? false,
      modes: parsedModes,
      excludedPaths: (json['excluded_paths'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .toList(),
    );
  }
}

class WsSnapshotMessage extends WsMessage {
  const WsSnapshotMessage(this.snapshot);
  final LiveSnapshot snapshot;
}

class WsEventMessage extends WsMessage {
  const WsEventMessage(this.event);
  final SecurityEvent event;
}

/// One file (or directory) a process holds an open handle to.
class OpenFileEntry {
  const OpenFileEntry({
    required this.pid,
    required this.path,
    this.isDirectory = false,
    this.canRead = false,
    this.canWrite = false,
    this.canDelete = false,
    this.handleCount = 1,
    this.fileSize,
  });

  final int pid;
  final String path;
  final bool isDirectory;
  final bool canRead;
  final bool canWrite;
  final bool canDelete;
  final int handleCount;
  final int? fileSize;

  factory OpenFileEntry.fromJson(Map<String, dynamic> json) {
    return OpenFileEntry(
      pid: (json['pid'] as num?)?.toInt() ?? 0,
      path: json['path'] as String? ?? '',
      isDirectory: json['is_directory'] as bool? ?? false,
      canRead: json['can_read'] as bool? ?? false,
      canWrite: json['can_write'] as bool? ?? false,
      canDelete: json['can_delete'] as bool? ?? false,
      handleCount: (json['handle_count'] as num?)?.toInt() ?? 1,
      fileSize: (json['file_size'] as num?)?.toInt(),
    );
  }
}

/// Snapshot of open file handles for one PID or every PID of a binary.
class OpenFilesResponse {
  const OpenFilesResponse({
    this.pidsInspected = 0,
    this.accessDeniedPids = const [],
    this.files = const [],
    this.truncated = false,
    this.isElevated = false,
  });

  final int pidsInspected;
  final List<int> accessDeniedPids;
  final List<OpenFileEntry> files;
  final bool truncated;
  final bool isElevated;

  factory OpenFilesResponse.fromJson(Map<String, dynamic> json) {
    return OpenFilesResponse(
      pidsInspected: (json['pids_inspected'] as num?)?.toInt() ?? 0,
      accessDeniedPids: (json['access_denied_pids'] as List<dynamic>? ?? const [])
          .map((e) => (e as num).toInt())
          .toList(),
      files: (json['files'] as List<dynamic>? ?? const [])
          .map((e) => OpenFileEntry.fromJson(e as Map<String, dynamic>))
          .toList(),
      truncated: json['truncated'] as bool? ?? false,
      isElevated: json['is_elevated'] as bool? ?? false,
    );
  }
}

/// Aggregated live file activity of one process on one path (kernel ETW `FileIo`).
class FileActivityEntry {
  const FileActivityEntry({
    required this.pid,
    required this.path,
    this.ops = const [],
    this.readBytes = 0,
    this.writeBytes = 0,
    this.eventCount = 0,
    this.lastSeenMs = 0,
  });

  final int pid;
  final String path;
  final List<String> ops;
  final int readBytes;
  final int writeBytes;
  final int eventCount;
  final int lastSeenMs;

  factory FileActivityEntry.fromJson(Map<String, dynamic> json) {
    return FileActivityEntry(
      pid: (json['pid'] as num?)?.toInt() ?? 0,
      path: json['path'] as String? ?? '',
      ops: (json['ops'] as List<dynamic>? ?? const [])
          .map((e) => e as String)
          .toList(),
      readBytes: (json['read_bytes'] as num?)?.toInt() ?? 0,
      writeBytes: (json['write_bytes'] as num?)?.toInt() ?? 0,
      eventCount: (json['event_count'] as num?)?.toInt() ?? 0,
      lastSeenMs: (json['last_seen_ms'] as num?)?.toInt() ?? 0,
    );
  }
}

/// State of the on-demand live file trace and what it captured.
class FileTraceSnapshot {
  const FileTraceSnapshot({
    this.active = false,
    this.requiresElevation = false,
    this.targetPids = const [],
    this.startedAtMs = 0,
    this.droppedEvents = 0,
    this.unresolvedEvents = 0,
    this.entries = const [],
  });

  final bool active;
  final bool requiresElevation;
  final List<int> targetPids;
  final int startedAtMs;
  final int droppedEvents;
  final int unresolvedEvents;
  final List<FileActivityEntry> entries;

  factory FileTraceSnapshot.fromJson(Map<String, dynamic> json) {
    return FileTraceSnapshot(
      active: json['active'] as bool? ?? false,
      requiresElevation: json['requires_elevation'] as bool? ?? false,
      targetPids: (json['target_pids'] as List<dynamic>? ?? const [])
          .map((e) => (e as num).toInt())
          .toList(),
      startedAtMs: (json['started_at_ms'] as num?)?.toInt() ?? 0,
      droppedEvents: (json['dropped_events'] as num?)?.toInt() ?? 0,
      unresolvedEvents: (json['unresolved_events'] as num?)?.toInt() ?? 0,
      entries: (json['entries'] as List<dynamic>? ?? const [])
          .map((e) => FileActivityEntry.fromJson(e as Map<String, dynamic>))
          .toList(),
    );
  }
}

/// Opt-in background recording of file access (kernel ETW), as reported by the service.
class FileHistoryStatus {
  const FileHistoryStatus({
    this.enabled = false,
    this.active = false,
    this.requiresElevation = false,
    this.retentionDays = 7,
    this.rowCount = 0,
  });

  final bool enabled;

  /// `true` while the background recorder is really running.
  final bool active;

  /// Recording is enabled but the service lacks Administrator rights.
  final bool requiresElevation;
  final int retentionDays;
  final int rowCount;

  factory FileHistoryStatus.fromJson(Map<String, dynamic> json) {
    return FileHistoryStatus(
      enabled: json['enabled'] as bool? ?? false,
      active: json['active'] as bool? ?? false,
      requiresElevation: json['requires_elevation'] as bool? ?? false,
      retentionDays: (json['retention_days'] as num?)?.toInt() ?? 7,
      rowCount: (json['row_count'] as num?)?.toInt() ?? 0,
    );
  }
}

/// One app's recorded access to one path over a queried time window.
class FileHistoryEntry {
  const FileHistoryEntry({
    this.binaryId,
    this.processName = '',
    required this.path,
    this.ops = const [],
    this.readBytes = 0,
    this.writeBytes = 0,
    this.eventCount = 0,
    this.firstSeenMs = 0,
    this.lastSeenMs = 0,
  });

  final int? binaryId;
  final String processName;
  final String path;
  final List<String> ops;
  final int readBytes;
  final int writeBytes;
  final int eventCount;
  final int firstSeenMs;
  final int lastSeenMs;

  factory FileHistoryEntry.fromJson(Map<String, dynamic> json) {
    return FileHistoryEntry(
      binaryId: (json['binary_id'] as num?)?.toInt(),
      processName: json['process_name'] as String? ?? '',
      path: json['path'] as String? ?? '',
      ops: (json['ops'] as List<dynamic>? ?? const [])
          .map((e) => e.toString())
          .toList(),
      readBytes: (json['read_bytes'] as num?)?.toInt() ?? 0,
      writeBytes: (json['write_bytes'] as num?)?.toInt() ?? 0,
      eventCount: (json['event_count'] as num?)?.toInt() ?? 0,
      firstSeenMs: (json['first_seen_ms'] as num?)?.toInt() ?? 0,
      lastSeenMs: (json['last_seen_ms'] as num?)?.toInt() ?? 0,
    );
  }
}
