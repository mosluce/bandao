/// Mirrors the DTOs in `api/src/handlers/punch_corrections.rs`.
///
/// Timestamps already carry the Org's offset. Read the wall time out of the
/// text instead of converting: the phone may be in another time zone.
library;

enum PunchCorrectionStatus {
  pending,
  approved,
  rejected,
  withdrawn,
  revoked;

  static PunchCorrectionStatus fromJson(String wire) => values.byName(wire);
}

/// `HH:MM` of an Org-local timestamp.
String localTime(String iso) => iso.substring(11, 16);

/// `YYYY-MM-DD` of an Org-local timestamp.
String localDate(String iso) => iso.substring(0, 10);

class PunchCorrectionDto {
  const PunchCorrectionDto({
    required this.id,
    required this.date,
    required this.clockIn,
    required this.clockOut,
    required this.reason,
    required this.status,
    this.decisionNote,
  });

  final String id;
  final String date;
  final String clockIn;
  final String clockOut;
  final String reason;
  final PunchCorrectionStatus status;
  final String? decisionNote;

  factory PunchCorrectionDto.fromJson(Map<String, dynamic> json) =>
      PunchCorrectionDto(
        id: json['id'] as String,
        date: json['date'] as String,
        clockIn: json['clock_in'] as String,
        clockOut: json['clock_out'] as String,
        reason: json['reason'] as String,
        status: PunchCorrectionStatus.fromJson(json['status'] as String),
        decisionNote: json['decision_note'] as String?,
      );
}

class AttendanceShiftDto {
  const AttendanceShiftDto({
    required this.clockInEventId,
    required this.clockIn,
    this.clockOut,
    this.inProgress = false,
    this.corrected = false,
    this.anomaly = false,
  });

  final String clockInEventId;
  final String clockIn;
  final String? clockOut;
  final bool inProgress;
  final bool corrected;

  /// Missing its clock-out and not yet corrected.
  final bool anomaly;

  bool get canBeCorrected => !inProgress && !corrected;

  factory AttendanceShiftDto.fromJson(Map<String, dynamic> json) =>
      AttendanceShiftDto(
        clockInEventId: json['clock_in_event_id'] as String,
        clockIn: json['clock_in'] as String,
        clockOut: json['clock_out'] as String?,
        inProgress: json['state'] == 'in_progress',
        corrected: json['corrected'] as bool,
        anomaly: json['anomaly'] as bool,
      );
}

class AttendanceDayDto {
  const AttendanceDayDto({
    required this.date,
    this.shifts = const [],
    this.hasPendingCorrection = false,
  });

  final String date;
  final List<AttendanceShiftDto> shifts;
  final bool hasPendingCorrection;

  factory AttendanceDayDto.fromJson(Map<String, dynamic> json) =>
      AttendanceDayDto(
        date: json['date'] as String,
        shifts: (json['shifts'] as List<dynamic>)
            .map((e) => AttendanceShiftDto.fromJson(e as Map<String, dynamic>))
            .toList(growable: false),
        hasPendingCorrection: (json['corrections'] as List<dynamic>).any(
          (e) => (e as Map<String, dynamic>)['status'] == 'pending',
        ),
      );
}

class SubmitPunchCorrection {
  const SubmitPunchCorrection({
    required this.date,
    this.targetEventId,
    required this.clockIn,
    required this.clockOut,
    required this.clockOutNextDay,
    required this.reason,
  });

  final String date;

  /// The `clock_in` event to correct; null adds a shift.
  final String? targetEventId;

  /// Org-local `HH:MM`.
  final String clockIn;
  final String clockOut;
  final bool clockOutNextDay;
  final String reason;

  Map<String, dynamic> toJson() => <String, dynamic>{
        'date': date,
        if (targetEventId != null) 'target_event_id': targetEventId,
        'clock_in': clockIn,
        'clock_out': clockOut,
        'clock_out_next_day': clockOutNextDay,
        'reason': reason,
      };
}
