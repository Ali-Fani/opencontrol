import 'package:flutter_test/flutter_test.dart';
import 'package:opencontrol_ui/services/error_reporting_service.dart';
import 'package:opencontrol_ui/services/update_service.dart';
import 'package:opencontrol_ui/utils/formatters.dart';

void main() {
  test('Formatters.bytes formats human readable sizes', () {
    expect(Formatters.bytes(512), '512 B');
    expect(Formatters.bytes(1024), '1.0 KB');
  });

  test('UpdateService.isNewerVersion compares semver tags', () {
    expect(UpdateService.isNewerVersion('v0.2.0', '0.1.0'), isTrue);
    expect(UpdateService.isNewerVersion('v0.1.1', '0.1.0+1'), isTrue);
    expect(UpdateService.isNewerVersion('v0.1.0', '0.1.0'), isFalse);
    expect(UpdateService.isNewerVersion('0.0.9', '0.1.0'), isFalse);
    expect(UpdateService.isNewerVersion('v1.0.0-rc1', '0.9.9'), isTrue);
  });

  test('ErrorReportingService.scrubPii redacts Windows user paths', () {
    const raw =
        r'SqliteFailure at C:\Users\Alice\AppData\Local\OpenControl\metrics.db and d:\users\Bob.Smith\temp.txt';
    final scrubbed = ErrorReportingService.scrubPii(raw);
    expect(scrubbed, isNot(contains('Alice')));
    expect(scrubbed, isNot(contains('Bob.Smith')));
    expect(
      scrubbed,
      contains(r'C:\Users\<redacted>\AppData\Local\OpenControl\metrics.db'),
    );
    expect(scrubbed, contains(r'C:\Users\<redacted>\temp.txt'));
  });
}
