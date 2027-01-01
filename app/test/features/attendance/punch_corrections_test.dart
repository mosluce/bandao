import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';

import 'package:bandao_app/core/api/api_error.dart';
import 'package:bandao_app/core/api/models/app_user.dart';
import 'package:bandao_app/core/api/models/attendance.dart';
import 'package:bandao_app/core/api/models/org.dart';
import 'package:bandao_app/features/attendance/data/attendance_repository.dart';
import 'package:bandao_app/features/attendance/presentation/punch_corrections_entry.dart';
import 'package:bandao_app/features/attendance/presentation/punch_corrections_screen.dart';
import 'package:bandao_app/features/auth/state/auth_provider.dart';
import 'package:bandao_app/features/auth/state/auth_state.dart';
import 'package:bandao_app/l10n/app_localizations.dart';

import '../../helpers/fake_auth_notifier.dart';

const _forgotten = AttendanceShiftDto(
  clockInEventId: 'e1',
  clockIn: '2026-01-05T09:00:00+08:00',
  anomaly: true,
);

class _FakeRepository implements AttendanceRepository {
  List<AttendanceDayDto> dayList = const [
    AttendanceDayDto(date: '2026-01-05', shifts: [_forgotten]),
    AttendanceDayDto(date: '2026-01-06'),
  ];
  List<PunchCorrectionDto> correctionList = const [];
  ApiException? loadError;
  ApiException? submitError;
  final List<SubmitPunchCorrection> submitted = [];
  final List<String> withdrawn = [];

  @override
  Future<List<AttendanceDayDto>> days() async {
    final error = loadError;
    if (error != null) throw error;
    return dayList;
  }

  @override
  Future<List<PunchCorrectionDto>> corrections() async => correctionList;

  @override
  Future<void> submit(SubmitPunchCorrection request) async {
    submitted.add(request);
    final error = submitError;
    if (error != null) throw error;
  }

  @override
  Future<void> withdraw(String id) async => withdrawn.add(id);
}

PunchCorrectionDto _correction(PunchCorrectionStatus status, {String? note}) =>
    PunchCorrectionDto(
      id: 'c1',
      date: '2026-01-05',
      clockIn: '2026-01-05T19:00:00+08:00',
      clockOut: '2026-01-06T02:00:00+08:00',
      reason: '忘記打卡',
      status: status,
      decisionNote: note,
    );

Future<void> _pump(
  WidgetTester tester,
  _FakeRepository repo,
  Widget home, {
  bool enabled = true,
}) async {
  tester.view.physicalSize = const Size(1080, 2400);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  final auth = AuthState.authenticated(
    user: const AppUser(
      id: 'u1',
      username: 'alice',
      displayName: 'Alice',
      status: AppUserStatus.active,
      needsPasswordChange: false,
      createdAt: '2025-01-01T00:00:00Z',
    ),
    org: Org(
      id: 'o1',
      name: 'Acme',
      code: 'ABCDEFGHIJ',
      ownerId: 'd1',
      timezone: 'Asia/Taipei',
      checkin: const OrgCheckin(transferEnabled: true),
      attendanceEnabled: enabled,
    ),
    needsPasswordChange: false,
  );
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        authProvider.overrideWith(() => FakeAuthNotifier(AsyncData(auth))),
        attendanceRepositoryProvider.overrideWith((ref) async => repo),
      ],
      child: MaterialApp(
        locale: const Locale('zh', 'TW'),
        supportedLocales: AppLocalizations.supportedLocales,
        localizationsDelegates: const [
          AppLocalizations.delegate,
          GlobalMaterialLocalizations.delegate,
          GlobalWidgetsLocalizations.delegate,
          GlobalCupertinoLocalizations.delegate,
        ],
        home: home,
      ),
    ),
  );
  await tester.pumpAndSettle();
}

bool _canSubmit(WidgetTester tester) =>
    tester
        .widget<FilledButton>(find.widgetWithText(FilledButton, '送出申請'))
        .onPressed !=
    null;

Future<void> _acceptDefaultTime(WidgetTester tester, String key) async {
  await tester.tap(find.byKey(Key(key)));
  await tester.pumpAndSettle();
  await tester.tap(
    find.descendant(
      of: find.byType(TimePickerDialog),
      matching: find.byType(TextButton).last,
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  group('home entry', () {
    const entry = Scaffold(body: PunchCorrectionsEntry());

    testWidgets('counts anomalies', (tester) async {
      await _pump(tester, _FakeRepository(), entry);
      expect(find.textContaining('1 天缺下班卡'), findsOneWidget);
    });

    testWidgets('skips dates that already have a pending request',
        (tester) async {
      final repo = _FakeRepository()
        ..dayList = const [
          AttendanceDayDto(
            date: '2026-01-05',
            shifts: [_forgotten],
            hasPendingCorrection: true,
          ),
        ];
      await _pump(tester, repo, entry);
      expect(find.textContaining('天缺下班卡'), findsNothing);
      expect(find.text('打卡異常'), findsOneWidget);
    });

    testWidgets('is hidden while attendance is off', (tester) async {
      await _pump(tester, _FakeRepository(), entry, enabled: false);
      expect(find.text('打卡異常'), findsNothing);
    });
  });

  group('corrections page', () {
    const page = PunchCorrectionsScreen();

    testWidgets('submits a request from an anomaly', (tester) async {
      final repo = _FakeRepository();
      await _pump(tester, repo, page);
      expect(find.text('09:00 – 缺下班卡'), findsOneWidget);
      await tester.tap(find.text('2026-01-05'));
      await tester.pumpAndSettle();

      // Clock-in is prefilled; the rest is still missing.
      expect(find.text('09:00'), findsOneWidget);
      expect(_canSubmit(tester), isFalse);
      await _acceptDefaultTime(tester, 'punch-clock-out');
      expect(find.text('18:00'), findsOneWidget);
      expect(_canSubmit(tester), isFalse);
      await tester.enterText(find.byType(TextField), ' 忘記打卡 ');
      await tester.pump();

      repo.correctionList = [_correction(PunchCorrectionStatus.pending)];
      await tester.tap(find.text('送出申請'));
      await tester.pumpAndSettle();
      expect(repo.submitted.single.toJson(), <String, dynamic>{
        'date': '2026-01-05',
        'target_event_id': 'e1',
        'clock_in': '09:00',
        'clock_out': '18:00',
        'clock_out_next_day': false,
        'reason': '忘記打卡',
      });
      expect(find.text('2026-01-05　待簽核'), findsOneWidget);
    });

    testWidgets('keeps the input when submission fails', (tester) async {
      final repo = _FakeRepository()..submitError = ApiException.network();
      await _pump(tester, repo, page);
      await tester.tap(find.text('2026-01-05'));
      await tester.pumpAndSettle();
      await _acceptDefaultTime(tester, 'punch-clock-out');
      await tester.enterText(find.byType(TextField), '忘記打卡');
      await tester.pump();
      await tester.tap(find.text('送出申請'));
      await tester.pumpAndSettle();
      expect(find.text('連線失敗，請確認網路'), findsOneWidget);
      expect(find.text('忘記打卡'), findsOneWidget);
      expect(find.text('18:00'), findsOneWidget);
      expect(_canSubmit(tester), isTrue);

      repo.submitError = ApiException.validation('clock_out must be later');
      await tester.tap(find.text('送出申請'));
      await tester.pumpAndSettle();
      expect(find.textContaining('時間不符合規則'), findsOneWidget);
      expect(find.textContaining('clock_out'), findsNothing);
    });

    testWidgets('requests a whole missed day', (tester) async {
      final repo = _FakeRepository();
      await _pump(tester, repo, page);
      await tester.tap(find.text('補其他日期'));
      await tester.pumpAndSettle();
      expect(find.text('2026-01-06'), findsOneWidget);
      await _acceptDefaultTime(tester, 'punch-clock-in');
      await _acceptDefaultTime(tester, 'punch-clock-out');
      await tester.enterText(find.byType(TextField), '整天忘記打卡');
      await tester.pump();
      await tester.tap(find.text('送出申請'));
      await tester.pumpAndSettle();
      expect(repo.submitted.single.targetEventId, isNull);
      expect(repo.submitted.single.date, '2026-01-06');
    });

    testWidgets('shows a rejection and its note', (tester) async {
      final repo = _FakeRepository()
        ..correctionList = [
          _correction(PunchCorrectionStatus.rejected, note: '當天請假'),
        ];
      await _pump(tester, repo, page);
      expect(find.textContaining('已駁回'), findsOneWidget);
      expect(find.textContaining('說明：當天請假'), findsOneWidget);
      expect(find.textContaining('02:00（隔日）'), findsOneWidget);
      expect(find.text('撤回'), findsNothing);
    });

    testWidgets('withdraws after confirmation', (tester) async {
      final repo = _FakeRepository()
        ..correctionList = [_correction(PunchCorrectionStatus.pending)];
      await _pump(tester, repo, page);
      await tester.tap(find.text('撤回'));
      await tester.pumpAndSettle();
      expect(repo.withdrawn, isEmpty);
      await tester.tap(find.widgetWithText(FilledButton, '撤回'));
      await tester.pumpAndSettle();
      expect(repo.withdrawn, ['c1']);
    });

    testWidgets('reports a load failure and recovers', (tester) async {
      final repo = _FakeRepository()..loadError = ApiException.network();
      await _pump(tester, repo, page);
      expect(find.text('連線失敗，請確認網路'), findsOneWidget);
      repo.loadError = null;
      await tester.tap(find.text('重新載入'));
      await tester.pumpAndSettle();
      expect(find.text('2026-01-05'), findsOneWidget);
    });
  });

  test('parses the server shapes and tolerates an older server', () {
    final day = AttendanceDayDto.fromJson(<String, dynamic>{
      'date': '2026-01-05',
      'shifts': <dynamic>[
        <String, dynamic>{
          'clock_in_event_id': 'e1',
          'clock_in': '2026-01-05T09:00:00+08:00',
          'clock_out': null,
          'state': 'missing_clock_out',
          'corrected': false,
          'anomaly': true,
        },
      ],
      'corrections': <dynamic>[
        <String, dynamic>{'status': 'approved'},
      ],
    });
    expect(day.shifts.single.anomaly, isTrue);
    expect(day.shifts.single.canBeCorrected, isTrue);
    expect(day.hasPendingCorrection, isFalse);

    final org = <String, dynamic>{
      'id': 'o1',
      'name': 'Acme',
      'code': 'ABCDEFGHIJ',
      'owner_id': 'd1',
      'timezone': 'Asia/Taipei',
      'checkin': <String, dynamic>{'transfer_enabled': true},
    };
    expect(Org.fromJson(org).attendanceEnabled, isFalse);
    org['attendance'] = <String, dynamic>{'enabled': true};
    expect(Org.fromJson(org).attendanceEnabled, isTrue);
  });
}
