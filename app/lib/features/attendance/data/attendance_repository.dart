import 'package:dio/dio.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/api/api_client.dart';
import '../../../core/api/api_error.dart';
import '../../../core/api/models/attendance.dart';

/// Wraps `/app/attendance/*`. Correction requests go straight to the server
/// rather than through the punch queue: the worker needs to see a rejection
/// while the form is still open.
class AttendanceRepository {
  AttendanceRepository(this._dio);

  final Dio _dio;

  /// Every date that may still be corrected, oldest first.
  Future<List<AttendanceDayDto>> days() => _list(
        '/app/attendance/days',
        AttendanceDayDto.fromJson,
      );

  /// The most recent requests, newest first.
  Future<List<PunchCorrectionDto>> corrections() => _list(
        '/app/attendance/corrections',
        PunchCorrectionDto.fromJson,
      );

  Future<void> submit(SubmitPunchCorrection request) => _guard(
        () => _dio.post<dynamic>(
          '/app/attendance/corrections',
          data: request.toJson(),
        ),
      );

  Future<void> withdraw(String id) => _guard(
        () => _dio.delete<dynamic>('/app/attendance/corrections/$id'),
      );

  Future<List<T>> _list<T>(
    String path,
    T Function(Map<String, dynamic>) fromJson,
  ) async {
    final res = await _guard(() => _dio.get<List<dynamic>>(path));
    return (res.data ?? const <dynamic>[])
        .map((e) => fromJson(e as Map<String, dynamic>))
        .toList(growable: false);
  }

  Future<T> _guard<T>(Future<T> Function() call) async {
    try {
      return await call();
    } on DioException catch (e) {
      final err = e.error;
      throw err is ApiException
          ? err
          : ApiException.network(e.message ?? 'network error');
    }
  }
}

final attendanceRepositoryProvider =
    FutureProvider<AttendanceRepository>((ref) async {
  final dio = await ref.watch(apiClientProvider.future);
  return AttendanceRepository(dio);
});
