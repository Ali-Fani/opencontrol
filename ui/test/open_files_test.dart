import 'package:flutter_test/flutter_test.dart';
import 'package:opencontrol_ui/models/models.dart';
import 'package:opencontrol_ui/widgets/process_files_dialog.dart';

void main() {
  test('OpenFilesResponse parses and tolerates missing fields', () {
    final full = OpenFilesResponse.fromJson({
      'pids_inspected': 2,
      'access_denied_pids': [4, 8],
      'truncated': true,
      'is_elevated': true,
      'files': [
        {
          'pid': 10,
          'path': r'C:\a\b.txt',
          'can_read': true,
          'can_write': true,
          'handle_count': 3,
          'file_size': 42,
        },
      ],
    });
    expect(full.pidsInspected, 2);
    expect(full.accessDeniedPids, [4, 8]);
    expect(full.files.single.fileSize, 42);
    expect(full.files.single.canDelete, false);

    final empty = OpenFilesResponse.fromJson({});
    expect(empty.files, isEmpty);
    expect(empty.isElevated, false);
  });

  test('filterOpenFiles applies search and toggles', () {
    const files = [
      OpenFileEntry(pid: 1, path: r'C:\Users\me\notes.txt'),
      OpenFileEntry(pid: 1, path: r'C:\Windows\System32\x.dll'),
      OpenFileEntry(pid: 1, path: r'C:\Users\me', isDirectory: true),
    ];
    expect(filterOpenFiles(files).map((f) => f.path), [r'C:\Users\me\notes.txt']);
    expect(
      filterOpenFiles(files, hideDirectories: false, hideSystem: false).length,
      3,
    );
    expect(filterOpenFiles(files, query: 'NOTES').length, 1);
  });
}
