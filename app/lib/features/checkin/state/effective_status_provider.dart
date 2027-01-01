import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/api/models/checkin_event.dart';
import '../../../core/api/models/checkin_status.dart';
import '../data/checkin_queue_db.dart';
import 'checkin_queue_provider.dart';
import 'checkin_status_provider.dart';

class EffectiveStatus {
  const EffectiveStatus({
    required this.status,
    this.currentShiftStartedAt,
    required this.hasPendingTransition,
  });

  final AppUserCheckinStatus status;
  final String? currentShiftStartedAt;
  final bool hasPendingTransition;

  static const EffectiveStatus offDuty = EffectiveStatus(
    status: AppUserCheckinStatus.offDuty,
    hasPendingTransition: false,
  );

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    return other is EffectiveStatus &&
        other.status == status &&
        other.currentShiftStartedAt == currentShiftStartedAt &&
        other.hasPendingTransition == hasPendingTransition;
  }

  @override
  int get hashCode =>
      Object.hash(status, currentShiftStartedAt, hasPendingTransition);
}

/// Pure state-machine transition; mirrors the server's
/// `apply_transition` in `api/src/domain/checkin.rs`. Returns null when the
/// transition is illegal — the caller treats that as "no change".
AppUserCheckinStatus? applyTransition(
  AppUserCheckinStatus from,
  CheckinEventType event,
) {
  switch (from) {
    case AppUserCheckinStatus.offDuty:
      if (event == CheckinEventType.clockIn) return AppUserCheckinStatus.onSite;
      return null;
    case AppUserCheckinStatus.onSite:
      if (event == CheckinEventType.clockOut) {
        return AppUserCheckinStatus.offDuty;
      }
      if (event == CheckinEventType.transferOut) {
        return AppUserCheckinStatus.inTransit;
      }
      return null;
    case AppUserCheckinStatus.inTransit:
      if (event == CheckinEventType.transferIn) {
        return AppUserCheckinStatus.onSite;
      }
      if (event == CheckinEventType.clockOut) {
        return AppUserCheckinStatus.offDuty;
      }
      return null;
  }
}

/// Pure reducer: replay non-`failed` queue rows over the server-confirmed
/// status. `pending` and `sending` rows contribute (optimistic); `failed`
/// rows are excluded so the status rolls back when the server rejects.
///
/// An open shift ends once `shiftExpiresAt` passes. Each row is judged at its
/// own time, and the result at [now], so this works without connectivity.
EffectiveStatus reduceEffectiveStatus({
  required CheckinUserStatusDto? serverStatus,
  required List<QueueRow> queue,
  required DateTime now,
}) {
  final base = serverStatus?.status ?? AppUserCheckinStatus.offDuty;
  String? shiftStart = serverStatus?.currentShiftStartedAt;

  final rows = [...queue]
    ..sort((a, b) => a.occurredAtClient.compareTo(b.occurredAtClient));

  bool hasPending = false;
  AppUserCheckinStatus current = base;
  DateTime? expiresAt = _parse(serverStatus?.shiftExpiresAt);

  void expire(DateTime? at) {
    final expiry = expiresAt;
    if (expiry == null || at == null || at.isBefore(expiry)) return;
    current = AppUserCheckinStatus.offDuty;
    shiftStart = null;
    expiresAt = null;
  }

  for (final row in rows) {
    if (row.status == 'failed') continue;
    if (row.status == 'pending' || row.status == 'sending') {
      hasPending = true;
    }
    final eventType = CheckinEventType.fromJson(row.eventType);
    expire(_parse(row.occurredAtClient));
    final next = applyTransition(current, eventType);
    if (next == null) continue;
    if (current == AppUserCheckinStatus.offDuty &&
        next == AppUserCheckinStatus.onSite) {
      shiftStart = row.occurredAtClient;
      // Only the server can work out the new shift's expiry.
      expiresAt = null;
    } else if (next == AppUserCheckinStatus.offDuty) {
      shiftStart = null;
    }
    current = next;
  }
  expire(now);

  return EffectiveStatus(
    status: current,
    currentShiftStartedAt: shiftStart,
    hasPendingTransition: hasPending,
  );
}

DateTime? _parse(String? raw) => raw == null ? null : DateTime.tryParse(raw);

/// Clock used to decide expiry; overridden in tests.
final nowProvider = Provider<DateTime Function()>((ref) => DateTime.now);

/// Riverpod-exposed effective status combining server + local queue.
final effectiveStatusProvider = Provider<EffectiveStatus>((ref) {
  final server = ref.watch(checkinStatusProvider).valueOrNull;
  final queue = ref.watch(checkinQueueProvider).valueOrNull ?? const [];
  final now = ref.watch(nowProvider)();

  final expiresAt = _parse(server?.shiftExpiresAt);
  if (expiresAt != null && expiresAt.isAfter(now)) {
    final timer = Timer(expiresAt.difference(now), ref.invalidateSelf);
    ref.onDispose(timer.cancel);
  }
  return reduceEffectiveStatus(serverStatus: server, queue: queue, now: now);
});
