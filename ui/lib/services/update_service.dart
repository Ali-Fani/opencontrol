import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:http/http.dart' as http;

const String kAppVersion = '0.5.0';
const String kDefaultGithubRepo = 'Ali-Fani/opencontrol';

class UpdateInfo {
  const UpdateInfo({
    required this.latestVersion,
    required this.releaseUrl,
    required this.releaseNotes,
    required this.assetName,
    required this.assetDownloadUrl,
    required this.assetSizeBytes,
    required this.isInstaller,
  });

  final String latestVersion;
  final String releaseUrl;
  final String releaseNotes;
  final String assetName;
  final String assetDownloadUrl;
  final int assetSizeBytes;
  final bool isInstaller;
}

class UpdateCheckResult {
  const UpdateCheckResult({
    required this.hasUpdate,
    this.info,
    this.error,
  });

  final bool hasUpdate;
  final UpdateInfo? info;
  final String? error;
}

class UpdateService {
  UpdateService({http.Client? client}) : _client = client ?? http.Client();

  final http.Client _client;

  /// Compares semantic versions like `v0.2.0` vs `0.1.0+1`.
  static bool isNewerVersion(String latest, String current) {
    List<int> parse(String raw) {
      var clean = raw.trim();
      if (clean.startsWith('v') || clean.startsWith('V')) {
        clean = clean.substring(1);
      }
      final plusIdx = clean.indexOf('+');
      if (plusIdx >= 0) clean = clean.substring(0, plusIdx);
      final dashIdx = clean.indexOf('-');
      if (dashIdx >= 0) clean = clean.substring(0, dashIdx);
      return clean
          .split('.')
          .map((part) => int.tryParse(part.trim()) ?? 0)
          .toList();
    }

    final l = parse(latest);
    final c = parse(current);
    final len = l.length > c.length ? l.length : c.length;
    for (var i = 0; i < len; i++) {
      final lv = i < l.length ? l[i] : 0;
      final cv = i < c.length ? c[i] : 0;
      if (lv > cv) return true;
      if (lv < cv) return false;
    }
    return false;
  }

  Future<UpdateCheckResult> checkForUpdates({
    String repo = kDefaultGithubRepo,
  }) async {
    final trimmedRepo = repo.trim();
    if (!trimmedRepo.contains('/') || trimmedRepo.split('/').length != 2) {
      return const UpdateCheckResult(
        hasUpdate: false,
        error: 'Repository must be in "owner/repo" format.',
      );
    }

    try {
      final uri = Uri.parse(
        'https://api.github.com/repos/$trimmedRepo/releases/latest',
      );
      final res = await _client.get(
        uri,
        headers: const {
          'Accept': 'application/vnd.github+json',
          'User-Agent': 'OpenControl/$kAppVersion',
        },
      ).timeout(const Duration(seconds: 8));

      if (res.statusCode == 404) {
        return const UpdateCheckResult(
          hasUpdate: false,
          error: 'No published releases found for this repository yet.',
        );
      }
      if (res.statusCode < 200 || res.statusCode >= 300) {
        return UpdateCheckResult(
          hasUpdate: false,
          error: 'GitHub API returned HTTP ${res.statusCode}.',
        );
      }

      final json = jsonDecode(res.body) as Map<String, dynamic>;
      final tagName = (json['tag_name'] as String? ?? '').trim();
      final htmlUrl = json['html_url'] as String? ?? '';
      final body = json['body'] as String? ?? '';
      final assets = (json['assets'] as List<dynamic>? ?? const [])
          .whereType<Map<String, dynamic>>()
          .toList();

      Map<String, dynamic>? chosen;
      var isInstaller = false;
      for (final a in assets) {
        final name = (a['name'] as String? ?? '').toLowerCase();
        if (name.endsWith('.exe')) {
          chosen = a;
          isInstaller = true;
          break;
        }
      }
      if (chosen == null) {
        for (final a in assets) {
          final name = (a['name'] as String? ?? '').toLowerCase();
          if (name.endsWith('.zip')) {
            chosen = a;
            isInstaller = false;
            break;
          }
        }
      }

      final newer = tagName.isNotEmpty && isNewerVersion(tagName, kAppVersion);
      if (!newer) {
        return const UpdateCheckResult(hasUpdate: false);
      }

      return UpdateCheckResult(
        hasUpdate: true,
        info: UpdateInfo(
          latestVersion: tagName,
          releaseUrl: htmlUrl,
          releaseNotes: body,
          assetName: chosen?['name'] as String? ?? '',
          assetDownloadUrl: chosen?['browser_download_url'] as String? ?? '',
          assetSizeBytes: (chosen?['size'] as num?)?.toInt() ?? 0,
          isInstaller: isInstaller,
        ),
      );
    } catch (e) {
      return UpdateCheckResult(
        hasUpdate: false,
        error: e.toString(),
      );
    }
  }

  Future<void> downloadAndInstall(
    UpdateInfo info, {
    required ValueChanged<double> onProgress,
    Future<void> Function()? onBeforeInstall,
  }) async {
    if (info.assetDownloadUrl.isEmpty) {
      throw Exception('Release does not contain a downloadable Windows asset.');
    }

    final req = http.Request('GET', Uri.parse(info.assetDownloadUrl))
      ..headers['User-Agent'] = 'OpenControl/$kAppVersion';
    final streamed =
        await _client.send(req).timeout(const Duration(seconds: 30));
    if (streamed.statusCode < 200 || streamed.statusCode >= 300) {
      throw Exception('Download failed (HTTP ${streamed.statusCode}).');
    }

    final total = streamed.contentLength ?? info.assetSizeBytes;
    final outFile = File('${Directory.systemTemp.path}\\${info.assetName}');
    final sink = outFile.openWrite();
    var received = 0;

    try {
      await for (final chunk in streamed.stream) {
        sink.add(chunk);
        received += chunk.length;
        if (total > 0) {
          onProgress((received / total).clamp(0.0, 1.0));
        }
      }
      await sink.flush();
    } finally {
      await sink.close();
    }
    onProgress(1.0);

    if (Platform.isWindows) {
      if (info.isInstaller) {
        if (onBeforeInstall != null) {
          try {
            await onBeforeInstall().timeout(const Duration(seconds: 3));
          } catch (_) {}
          await Future<void>.delayed(const Duration(milliseconds: 500));
        }
        await Process.start(
          outFile.path,
          const ['/SILENT', '/CLOSEAPPLICATIONS', '/RESTARTAPPLICATIONS'],
          mode: ProcessStartMode.detached,
        );
        exit(0);
      } else {
        await Process.start(
          'explorer.exe',
          ['/select,${outFile.path}'],
          mode: ProcessStartMode.detached,
        );
      }
    }
  }

  void dispose() {
    _client.close();
  }
}
