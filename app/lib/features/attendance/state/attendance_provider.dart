import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/api/models/attendance.dart';
import '../../auth/state/auth_provider.dart';
import '../../auth/state/auth_state.dart';
import '../data/attendance_repository.dart';

class AttendanceOverview {
  const AttendanceOverview({required this.days, required this.corrections});

  final List<AttendanceDayDto> days;
  final List<PunchCorrectionDto> corrections;

  /// Anomalies the worker still has to act on, newest first.
  List<(AttendanceDayDto, AttendanceShiftDto)> get openAnomalies => [
        for (final day in days.reversed)
          if (!day.hasPendingCorrection)
            for (final shift in day.shifts)
              if (shift.anomaly) (day, shift),
      ];
}

/// The signed-in worker's id while their Org uses attendance, else null.
/// Keyed on the user so one worker's records never survive into another's
/// session on a shared phone.
final attendanceUserProvider = Provider<String?>((ref) {
  final auth = ref.watch(authProvider).valueOrNull;
  return auth is AuthAuthenticated &&
          !auth.needsPasswordChange &&
          auth.org.attendanceEnabled
      ? auth.user.id
      : null;
});

/// Null while attendance is not in use. Invalidate to refresh.
final attendanceProvider = FutureProvider<AttendanceOverview?>((ref) async {
  if (ref.watch(attendanceUserProvider) == null) return null;
  final repo = await ref.watch(attendanceRepositoryProvider.future);
  return AttendanceOverview(
    days: await repo.days(),
    corrections: await repo.corrections(),
  );
});
