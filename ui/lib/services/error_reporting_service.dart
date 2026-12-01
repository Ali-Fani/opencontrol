import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:sentry/sentry.dart';

import 'update_service.dart';

const String kSentryDsn = String.fromEnvironment(
  'SENTRY_DSN',
  defaultValue: '',
);

class ErrorReportingService {
  ErrorReportingService._();

  static final ErrorReportingService instance = ErrorReportingService._();

  static final RegExp _winUserPathPattern = RegExp(
    r'[A-Za-z]:\\Users\\[^\\\s"\x27]+',
    caseSensitive: false,
  );

  bool _enabled = false;
  bool _handlersInstalled = false;

  bool get isEnabled => _enabled;
  bool get isDsnConfigured => kSentryDsn.isNotEmpty;
  bool get isActive => _enabled && Sentry.isEnabled;

  /// Redacts Windows user profile paths such as `C:\Users\Alice\...`.
  static String scrubPii(String input) {
    return input.replaceAll(_winUserPathPattern, r'C:\Users\<redacted>');
  }

  static String samplePayloadJson() {
    const encoder = JsonEncoder.withIndent('  ');
    return encoder.convert({
      'level': 'error',
      'release': 'opencontrol@$kAppVersion',
      'tags': {
        'component': 'ui (or service)',
      },
      'contexts': {
        'os': {'name': 'Windows'},
        'device': {'arch': 'x64'},
      },
      'exception': {
        'type': 'StateError',
        'value':
            r'Failed to open C:\Users\<redacted>\AppData\Local\OpenControl\metrics.db',
      },
    });
  }

  Future<void> configure({required bool enabled}) async {
    _enabled = enabled;
    if (!enabled || kSentryDsn.isEmpty) {
      if (Sentry.isEnabled) {
        await Sentry.close();
      }
      return;
    }

    if (!Sentry.isEnabled) {
      await Sentry.init((options) {
        options.dsn = kSentryDsn;
        options.release = 'opencontrol@$kAppVersion';
        options.sendDefaultPii = false;
        options.tracesSampleRate = 0.0;
        options.maxBreadcrumbs = 0;
        options.attachStacktrace = true;
        options.beforeSend = (event, hint) {
          if (!_enabled) return null;

          final scrubbedExceptions = event.exceptions
              ?.map(
                (ex) => ex.copyWith(
                  value: ex.value != null ? scrubPii(ex.value!) : null,
                ),
              )
              .toList();

          final scrubbedMessage = event.message != null
              ? SentryMessage(
                  scrubPii(event.message!.formatted),
                  template: event.message!.template != null
                      ? scrubPii(event.message!.template!)
                      : null,
                )
              : null;

          final nextTags = Map<String, String>.from(event.tags ?? const {});
          nextTags['component'] = 'ui';

          return event.copyWith(
            user: null,
            serverName: null,
            request: null,
            breadcrumbs: const [],
            tags: nextTags,
            message: scrubbedMessage,
            exceptions: scrubbedExceptions,
          );
        };
      });
    }
  }

  void installGlobalHandlers() {
    if (_handlersInstalled) return;
    _handlersInstalled = true;

    final prevFlutterError = FlutterError.onError;
    FlutterError.onError = (details) {
      prevFlutterError?.call(details);
      if (_enabled && Sentry.isEnabled) {
        Sentry.captureException(details.exception, stackTrace: details.stack);
      }
    };

    final prevPlatformError = PlatformDispatcher.instance.onError;
    PlatformDispatcher.instance.onError = (error, stack) {
      if (_enabled && Sentry.isEnabled) {
        Sentry.captureException(error, stackTrace: stack);
      }
      return prevPlatformError?.call(error, stack) ?? false;
    };
  }

  Future<void> captureError(Object error, [StackTrace? stackTrace]) async {
    if (!_enabled || !Sentry.isEnabled) return;
    await Sentry.captureException(error, stackTrace: stackTrace);
  }

  Future<bool> sendTestReport() async {
    if (!isActive) return false;
    await Sentry.captureMessage(
      'OpenControl UI test error report',
      level: SentryLevel.error,
    );
    return true;
  }
}
