import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../core/api/api_error.dart';
import '../../../core/api/models/attendance.dart';
import '../../../l10n/app_localizations.dart';
import '../data/attendance_repository.dart';
import 'punch_corrections_screen.dart' show formatShift;

const int _reasonMaxLength = 200;

/// Pops `true` once the request is stored. Input is kept on any failure.
class PunchCorrectionForm extends ConsumerStatefulWidget {
  const PunchCorrectionForm({
    super.key,
    required this.days,
    this.initialDay,
    this.initialShift,
  });

  /// Selectable dates, oldest first. Never empty: it includes today.
  final List<AttendanceDayDto> days;

  /// Set when correcting a known anomaly, which also fixes the date.
  final AttendanceDayDto? initialDay;
  final AttendanceShiftDto? initialShift;

  @override
  ConsumerState<PunchCorrectionForm> createState() =>
      _PunchCorrectionFormState();
}

class _PunchCorrectionFormState extends ConsumerState<PunchCorrectionForm> {
  final TextEditingController _reason = TextEditingController();
  late AttendanceDayDto _day;

  /// Null adds a shift.
  AttendanceShiftDto? _shift;
  TimeOfDay? _clockIn;
  TimeOfDay? _clockOut;
  bool _nextDay = false;
  bool _submitting = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    _selectDay(widget.initialDay ?? widget.days.last, widget.initialShift);
    _reason.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _reason.dispose();
    super.dispose();
  }

  void _selectDay(AttendanceDayDto day, [AttendanceShiftDto? shift]) {
    _day = day;
    _selectShift(
      shift ?? day.shifts.where((s) => s.canBeCorrected).firstOrNull,
    );
  }

  void _selectShift(AttendanceShiftDto? shift) {
    final out = shift?.clockOut;
    _shift = shift;
    _clockIn = _time(shift?.clockIn);
    _clockOut = _time(out);
    _nextDay = out != null && localDate(out) != _day.date;
    _error = null;
  }

  static TimeOfDay? _time(String? iso) {
    if (iso == null) return null;
    final parts = localTime(iso).split(':');
    return TimeOfDay(hour: int.parse(parts[0]), minute: int.parse(parts[1]));
  }

  static String _wire(TimeOfDay t) => '${t.hour.toString().padLeft(2, '0')}:'
      '${t.minute.toString().padLeft(2, '0')}';

  Future<void> _pickDate() async {
    final picked = await showDatePicker(
      context: context,
      initialDate: DateTime.parse(_day.date),
      firstDate: DateTime.parse(widget.days.first.date),
      lastDate: DateTime.parse(widget.days.last.date),
    );
    if (picked == null || !mounted) return;
    final date = picked.toIso8601String().substring(0, 10);
    final day = widget.days.where((d) => d.date == date).firstOrNull;
    if (day != null) setState(() => _selectDay(day));
  }

  Future<void> _pickTime({required bool clockIn}) async {
    final picked = await showTimePicker(
      context: context,
      initialTime: (clockIn ? _clockIn : _clockOut) ??
          TimeOfDay(hour: clockIn ? 9 : 18, minute: 0),
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(alwaysUse24HourFormat: true),
        child: child!,
      ),
    );
    if (picked == null || !mounted) return;
    setState(() {
      _error = null;
      if (clockIn) {
        _clockIn = picked;
      } else {
        _clockOut = picked;
      }
    });
  }

  bool get _complete =>
      _clockIn != null &&
      _clockOut != null &&
      _reason.text.trim().isNotEmpty &&
      !_day.hasPendingCorrection &&
      !_submitting;

  Future<void> _submit() async {
    setState(() {
      _submitting = true;
      _error = null;
    });
    try {
      final repo = await ref.read(attendanceRepositoryProvider.future);
      await repo.submit(
        SubmitPunchCorrection(
          date: _day.date,
          targetEventId: _shift?.clockInEventId,
          clockIn: _wire(_clockIn!),
          clockOut: _wire(_clockOut!),
          clockOutNextDay: _nextDay,
          reason: _reason.text.trim(),
        ),
      );
      if (mounted) Navigator.of(context).pop(true);
    } on ApiException catch (e) {
      if (!mounted) return;
      setState(() {
        _submitting = false;
        // The server's validation text is English and names wire fields.
        _error = e.code == ApiErrorCode.validation
            ? AppLocalizations.of(context).punchFormInvalid
            : e.friendlyZh(context);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = AppLocalizations.of(context);
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: Text(l10n.punchFormTitle)),
      body: SafeArea(
        child: ListView(
          padding: const EdgeInsets.all(16),
          children: <Widget>[
            Text(l10n.punchFormNotice),
            const SizedBox(height: 8),
            ListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(l10n.punchFormDate),
              trailing: Text(_day.date),
              onTap:
                  widget.initialDay == null && !_submitting ? _pickDate : null,
            ),
            if (_day.hasPendingCorrection)
              Text(l10n.punchFormPending, style: TextStyle(color: colors.error)),
            if (_day.shifts.isNotEmpty) ...<Widget>[
              const SizedBox(height: 8),
              Text(l10n.punchFormTarget),
              for (final shift in _day.shifts)
                _option(
                  shift,
                  formatShift(
                    l10n,
                    date: _day.date,
                    clockIn: shift.clockIn,
                    clockOut: shift.clockOut,
                    inProgress: shift.inProgress,
                  ),
                  enabled: shift.canBeCorrected,
                ),
              _option(null, l10n.punchFormNewShift),
            ],
            ListTile(
              key: const Key('punch-clock-in'),
              contentPadding: EdgeInsets.zero,
              title: Text(l10n.punchFormClockIn),
              trailing: Text(
                _clockIn == null ? l10n.punchFormPick : _wire(_clockIn!),
              ),
              onTap: _submitting ? null : () => _pickTime(clockIn: true),
            ),
            ListTile(
              key: const Key('punch-clock-out'),
              contentPadding: EdgeInsets.zero,
              title: Text(l10n.punchFormClockOut),
              trailing: Text(
                _clockOut == null ? l10n.punchFormPick : _wire(_clockOut!),
              ),
              onTap: _submitting ? null : () => _pickTime(clockIn: false),
            ),
            CheckboxListTile(
              contentPadding: EdgeInsets.zero,
              title: Text(l10n.punchFormNextDay),
              value: _nextDay,
              onChanged: _submitting
                  ? null
                  : (v) => setState(() {
                        _nextDay = v ?? false;
                        _error = null;
                      }),
            ),
            TextField(
              controller: _reason,
              enabled: !_submitting,
              maxLength: _reasonMaxLength,
              minLines: 1,
              maxLines: 4,
              decoration: InputDecoration(
                labelText: l10n.punchFormReason,
                border: const OutlineInputBorder(),
              ),
            ),
            if (_error != null)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 8),
                child: Text(_error!, style: TextStyle(color: colors.error)),
              ),
            const SizedBox(height: 8),
            FilledButton(
              onPressed: _complete ? _submit : null,
              child: Text(l10n.punchFormSubmit),
            ),
          ],
        ),
      ),
    );
  }

  Widget _option(
    AttendanceShiftDto? shift,
    String label, {
    bool enabled = true,
  }) {
    final selected = _shift == shift;
    return ListTile(
      contentPadding: EdgeInsets.zero,
      leading: Icon(
        selected ? Icons.radio_button_checked : Icons.radio_button_unchecked,
      ),
      title: Text(label),
      selected: selected,
      enabled: enabled && !_submitting,
      onTap: () => setState(() => _selectShift(shift)),
    );
  }
}
