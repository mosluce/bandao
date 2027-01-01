import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/api/api_error.dart';
import '../../../core/api/models/attendance.dart';
import '../../../l10n/app_localizations.dart';
import '../data/attendance_repository.dart';
import '../state/attendance_provider.dart';
import 'punch_correction_form.dart';

/// `09:00 – 18:00`, marking a clock-out on a later date than [date].
String formatShift(
  AppLocalizations l10n, {
  required String date,
  required String clockIn,
  required String? clockOut,
  bool inProgress = false,
}) {
  final String end;
  if (clockOut == null) {
    end = inProgress ? l10n.punchInProgress : l10n.punchMissingOut;
  } else {
    end = localDate(clockOut) == date
        ? localTime(clockOut)
        : '${localTime(clockOut)}${l10n.punchNextDay}';
  }
  return '${localTime(clockIn)} – $end';
}

class PunchCorrectionsScreen extends ConsumerWidget {
  const PunchCorrectionsScreen({super.key});

  Future<void> _refresh(WidgetRef ref) async {
    ref.invalidate(attendanceProvider);
    try {
      await ref.read(attendanceProvider.future);
    } catch (_) {
      // Rendered from the provider's error state.
    }
  }

  Future<void> _openForm(
    BuildContext context,
    WidgetRef ref,
    AttendanceOverview overview, {
    AttendanceDayDto? day,
    AttendanceShiftDto? shift,
  }) async {
    final submitted = await Navigator.of(context).push<bool>(
      MaterialPageRoute<bool>(
        builder: (_) => PunchCorrectionForm(
          days: overview.days,
          initialDay: day,
          initialShift: shift,
        ),
      ),
    );
    if (submitted != true || !context.mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(AppLocalizations.of(context).punchFormSubmitted)),
    );
    await _refresh(ref);
  }

  Future<void> _withdraw(
    BuildContext context,
    WidgetRef ref,
    PunchCorrectionDto correction,
  ) async {
    final l10n = AppLocalizations.of(context);
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (dialogContext) => AlertDialog(
        content: Text(l10n.punchWithdrawConfirm),
        actions: <Widget>[
          TextButton(
            onPressed: () => Navigator.of(dialogContext).pop(false),
            child: Text(l10n.punchCancel),
          ),
          FilledButton(
            onPressed: () => Navigator.of(dialogContext).pop(true),
            child: Text(l10n.punchWithdraw),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    try {
      final repo = await ref.read(attendanceRepositoryProvider.future);
      await repo.withdraw(correction.id);
    } on ApiException catch (e) {
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(e.friendlyZh(context))),
        );
      }
    }
    await _refresh(ref);
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l10n = AppLocalizations.of(context);
    final state = ref.watch(attendanceProvider);
    final overview = state.valueOrNull;
    final error = state.error;
    return Scaffold(
      appBar: AppBar(title: Text(l10n.punchTitle)),
      body: SafeArea(
        child: RefreshIndicator(
          onRefresh: () => _refresh(ref),
          child: ListView(
            padding: const EdgeInsets.all(16),
            children: <Widget>[
              if (error != null && !state.isLoading) ...<Widget>[
                Text(
                  error is ApiException
                      ? error.friendlyZh(context)
                      : l10n.errorGeneric,
                  style: TextStyle(color: Theme.of(context).colorScheme.error),
                ),
                Align(
                  alignment: Alignment.centerLeft,
                  child: TextButton(
                    onPressed: () => _refresh(ref),
                    child: Text(l10n.punchReload),
                  ),
                ),
              ],
              if (overview == null && state.isLoading)
                const Padding(
                  padding: EdgeInsets.all(32),
                  child: Center(child: CircularProgressIndicator()),
                ),
              if (overview != null)
                ..._sections(context, ref, l10n, overview),
            ],
          ),
        ),
      ),
    );
  }

  List<Widget> _sections(
    BuildContext context,
    WidgetRef ref,
    AppLocalizations l10n,
    AttendanceOverview overview,
  ) {
    final heading = Theme.of(context).textTheme.titleMedium;
    final anomalies = overview.openAnomalies;
    return <Widget>[
      Text(l10n.punchAnomaliesHeading, style: heading),
      const SizedBox(height: 8),
      if (anomalies.isEmpty) Text(l10n.punchAnomaliesEmpty),
      for (final (day, shift) in anomalies)
        Card(
          child: ListTile(
            title: Text(day.date),
            subtitle: Text(
              formatShift(
                l10n,
                date: day.date,
                clockIn: shift.clockIn,
                clockOut: shift.clockOut,
              ),
            ),
            trailing: const Icon(Icons.chevron_right),
            onTap: () =>
                _openForm(context, ref, overview, day: day, shift: shift),
          ),
        ),
      const SizedBox(height: 12),
      OutlinedButton.icon(
        onPressed: () => _openForm(context, ref, overview),
        icon: const Icon(Icons.edit_calendar_outlined),
        label: Text(l10n.punchNewRequest),
      ),
      const SizedBox(height: 24),
      Text(l10n.punchRequestsHeading, style: heading),
      const SizedBox(height: 8),
      if (overview.corrections.isEmpty) Text(l10n.punchRequestsEmpty),
      for (final c in overview.corrections)
        Card(
          child: ListTile(
            title: Text('${c.date}　${_statusLabel(l10n, c.status)}'),
            subtitle: Text(
              <String>[
                formatShift(
                  l10n,
                  date: c.date,
                  clockIn: c.clockIn,
                  clockOut: c.clockOut,
                ),
                c.reason,
                if (c.decisionNote != null) l10n.punchNote(c.decisionNote!),
              ].join('\n'),
            ),
            trailing: c.status == PunchCorrectionStatus.pending
                ? TextButton(
                    onPressed: () => _withdraw(context, ref, c),
                    child: Text(l10n.punchWithdraw),
                  )
                : null,
          ),
        ),
    ];
  }

  String _statusLabel(AppLocalizations l10n, PunchCorrectionStatus status) =>
      switch (status) {
        PunchCorrectionStatus.pending => l10n.punchStatusPending,
        PunchCorrectionStatus.approved => l10n.punchStatusApproved,
        PunchCorrectionStatus.rejected => l10n.punchStatusRejected,
        PunchCorrectionStatus.withdrawn => l10n.punchStatusWithdrawn,
        PunchCorrectionStatus.revoked => l10n.punchStatusRevoked,
      };
}
