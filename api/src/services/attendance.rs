//! Monthly attendance evaluation. Pure functions over already-loaded data:
//! no I/O and no ambient clock, so every rule is unit-testable.
//!
//! Instants are handled as whole minutes since the Unix epoch. Truncating
//! once at the boundary keeps every derived duration an exact minute count.
//! See `openspec/specs/attendance-sheet/spec.md` for the rules.

use std::collections::{HashMap, HashSet};

use bson::oid::ObjectId;
use chrono::{
    DateTime, Datelike, Days, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Utc,
};
use chrono_tz::Tz;
use serde::Serialize;

use crate::domain::{
    AppUser, AppUserStatus, CalendarDayKind, CheckinEvent, CheckinEventType, EventSource,
    FixedSchedule, HourMinute, LateCountFrom, OrgCalendarDay, PunchCorrection,
    PunchCorrectionStatus, WorkScheduleVersion,
};

/// Shift length limit when the following day has no schedule to derive a
/// cutoff from.
const FALLBACK_CUTOFF_MINUTES: i64 = 16 * 60;

/// How far past month end events must be loaded. A shift from the last day
/// closes before the next day's `start`, always within 48 hours of month end.
pub const LOOKAHEAD_HOURS: i64 = 48;

const MILLIS_PER_MINUTE: i64 = 60_000;

fn to_minute(at: bson::DateTime) -> i64 {
    at.timestamp_millis().div_euclid(MILLIS_PER_MINUTE)
}

fn from_minute(minute: i64) -> bson::DateTime {
    bson::DateTime::from_millis(minute * MILLIS_PER_MINUTE)
}

pub fn local_date(tz: Tz, at: bson::DateTime) -> NaiveDate {
    local_date_of_minute(tz, to_minute(at))
}

fn local_date_of_minute(tz: Tz, minute: i64) -> NaiveDate {
    local_datetime(tz, minute).date_naive()
}

fn local_datetime(tz: Tz, minute: i64) -> DateTime<Tz> {
    DateTime::<Utc>::from_timestamp(minute * 60, 0)
        .unwrap_or_default()
        .with_timezone(&tz)
}

/// Epoch minute of a local wall time. A time repeated by a clock change
/// resolves to its first occurrence; one skipped by a clock change resolves
/// to the first valid time after the gap.
fn local_to_minute(tz: Tz, date: NaiveDate, minute_of_day: i64) -> i64 {
    let wall = date.and_time(NaiveTime::MIN) + Duration::minutes(minute_of_day);
    // 26 hours covers zones that skipped a whole calendar day.
    for skipped in 0..=26 * 60 {
        match tz.from_local_datetime(&(wall + Duration::minutes(skipped))) {
            LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => {
                return at.timestamp().div_euclid(60);
            }
            LocalResult::None => {}
        }
    }
    wall.and_utc().timestamp().div_euclid(60)
}

pub fn local_midnight(tz: Tz, date: NaiveDate) -> bson::DateTime {
    from_minute(local_to_minute(tz, date, 0))
}

pub fn local_time(tz: Tz, date: NaiveDate, time: HourMinute) -> bson::DateTime {
    from_minute(local_to_minute(tz, date, time.minutes()))
}

/// Local wall time with offset, minute precision.
pub fn format_local(tz: Tz, at: bson::DateTime) -> String {
    format_minute(tz, to_minute(at))
}

fn format_minute(tz: Tz, minute: i64) -> String {
    local_datetime(tz, minute)
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

/// Calendar month, resolved to its first and last dates.
#[derive(Debug, Clone, Copy)]
pub struct Month {
    pub first: NaiveDate,
    pub last: NaiveDate,
}

impl Month {
    /// Strict `YYYY-MM`.
    pub fn parse(raw: &str) -> Option<Self> {
        let bytes = raw.as_bytes();
        if bytes.len() != 7
            || bytes[4] != b'-'
            || ![0, 1, 2, 3, 5, 6]
                .iter()
                .all(|&i| bytes[i].is_ascii_digit())
        {
            return None;
        }
        let year: i32 = raw[..4].parse().ok()?;
        let month: u32 = raw[5..].parse().ok()?;
        if year < 1970 {
            return None;
        }
        let first = NaiveDate::from_ymd_opt(year, month, 1)?;
        let next = first.checked_add_months(chrono::Months::new(1))?;
        Some(Self {
            first,
            last: next.pred_opt()?,
        })
    }

    fn days(self) -> impl Iterator<Item = NaiveDate> {
        self.first.iter_days().take_while(move |d| *d <= self.last)
    }
}

/// Schedule in effect for one AppUser on `date`. `versions` must be sorted by
/// `effective_from` ascending.
pub fn resolve_schedule(
    versions: &[WorkScheduleVersion],
    app_user_id: ObjectId,
    date: NaiveDate,
) -> Option<&FixedSchedule> {
    let latest = |target: Option<ObjectId>| {
        versions
            .iter()
            .rev()
            .find(|v| v.app_user_id == target && v.effective_from <= date)
            .and_then(|v| v.schedule.as_ref())
    };
    latest(Some(app_user_id)).or_else(|| latest(None))
}

/// Minute at which a shift started on `clock_in` stops being open: the next
/// local date's start less its early-arrival allowance, workday or not.
///
/// Without the allowance, someone arriving shortly before `start` would still
/// be inside yesterday's forgotten shift. The next date is used even on days
/// off so a Friday shift cannot stay open until Monday.
pub fn shift_cutoff(
    tz: Tz,
    versions: &[WorkScheduleVersion],
    app_user_id: ObjectId,
    clock_in: i64,
) -> i64 {
    let next = local_date_of_minute(tz, clock_in) + Days::new(1);
    match resolve_schedule(versions, app_user_id, next) {
        Some(s) => {
            let start = s.start.minutes();
            let lead = i64::from(s.early_clock_in_minutes).min(start);
            local_to_minute(tz, next, start - lead)
        }
        None => clock_in + FALLBACK_CUTOFF_MINUTES,
    }
}

/// [`shift_cutoff`] for callers holding stored instants.
pub fn shift_expires_at(
    tz: Tz,
    versions: &[WorkScheduleVersion],
    app_user_id: ObjectId,
    clock_in: bson::DateTime,
) -> bson::DateTime {
    from_minute(shift_cutoff(tz, versions, app_user_id, to_minute(clock_in)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShiftEnd {
    Closed { at: i64, forced: bool },
    InProgress,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shift {
    /// The recorded `clock_in`; absent for a shift added by a correction.
    event_id: Option<ObjectId>,
    clock_in: i64,
    end: ShiftEnd,
    corrected: bool,
}

impl Shift {
    fn overlaps(&self, from: i64, to: i64) -> bool {
        match self.end {
            ShiftEnd::Closed { at, .. } => self.clock_in < to && from < at,
            ShiftEnd::InProgress => self.clock_in < to,
            ShiftEnd::Missing => (from..to).contains(&self.clock_in),
        }
    }
}

/// `events` must be one AppUser's clock events in ascending client time.
fn pair_shifts(events: &[&CheckinEvent], now: i64, cutoff_for: impl Fn(i64) -> i64) -> Vec<Shift> {
    let mut shifts = Vec::new();
    for (i, event) in events.iter().enumerate() {
        if event.event_type != CheckinEventType::ClockIn {
            continue;
        }
        let clock_in = to_minute(event.occurred_at_client);
        let cutoff = cutoff_for(clock_in);
        let end = match events.get(i + 1) {
            Some(next)
                if next.event_type == CheckinEventType::ClockOut
                    && to_minute(next.occurred_at_client) < cutoff =>
            {
                ShiftEnd::Closed {
                    at: to_minute(next.occurred_at_client),
                    forced: next.source == EventSource::AdminForce,
                }
            }
            None if now < cutoff => ShiftEnd::InProgress,
            _ => ShiftEnd::Missing,
        };
        shifts.push(Shift {
            event_id: Some(event.id),
            clock_in,
            end,
            corrected: false,
        });
    }
    shifts
}

/// Apply approved corrections in decision order. One that would overlap
/// another shift is left out and its date returned, so a punch synced after
/// the approval can never be counted twice.
fn apply_corrections(
    shifts: &mut Vec<Shift>,
    corrections: &[&PunchCorrection],
) -> HashSet<NaiveDate> {
    let mut conflicts = HashSet::new();
    for c in corrections {
        if c.status != PunchCorrectionStatus::Approved {
            continue;
        }
        let (from, to) = (to_minute(c.clock_in), to_minute(c.clock_out));
        let target = c
            .target_event_id
            .map(|id| shifts.iter().position(|s| s.event_id == Some(id)));
        let blocked = shifts
            .iter()
            .enumerate()
            .any(|(i, s)| target != Some(Some(i)) && s.overlaps(from, to));
        if blocked || target == Some(None) {
            conflicts.insert(c.date);
            continue;
        }
        let corrected = Shift {
            event_id: c.target_event_id,
            clock_in: from,
            end: ShiftEnd::Closed {
                at: to,
                forced: false,
            },
            corrected: true,
        };
        match target.flatten() {
            Some(i) => shifts[i] = corrected,
            None => shifts.push(corrected),
        }
    }
    shifts.sort_by_key(|s| s.clock_in);
    conflicts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedShiftState {
    Closed,
    InProgress,
    MissingClockOut,
}

/// A shift as punched, before corrections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordedShift {
    pub clock_in_event_id: ObjectId,
    pub date: NaiveDate,
    pub clock_in: bson::DateTime,
    pub clock_out: Option<bson::DateTime>,
    pub state: RecordedShiftState,
    /// Replaced by an approved correction.
    pub corrected: bool,
}

/// One AppUser's punches and corrections over a period.
pub struct ShiftLog<'a> {
    pub tz: Tz,
    pub now: bson::DateTime,
    pub versions: &'a [WorkScheduleVersion],
    pub app_user_id: ObjectId,
    /// Ascending client time.
    pub events: &'a [&'a CheckinEvent],
    pub corrections: &'a [&'a PunchCorrection],
}

impl ShiftLog<'_> {
    fn pair(&self) -> Vec<Shift> {
        pair_shifts(self.events, to_minute(self.now), |clock_in| {
            shift_cutoff(self.tz, self.versions, self.app_user_id, clock_in)
        })
    }

    pub fn recorded(&self) -> Vec<RecordedShift> {
        let recorded = self.pair();
        let mut corrected = recorded.clone();
        apply_corrections(&mut corrected, self.corrections);
        recorded
            .iter()
            .filter_map(|shift| {
                let (clock_out, state) = match shift.end {
                    ShiftEnd::Closed { at, .. } => {
                        (Some(from_minute(at)), RecordedShiftState::Closed)
                    }
                    ShiftEnd::InProgress => (None, RecordedShiftState::InProgress),
                    ShiftEnd::Missing => (None, RecordedShiftState::MissingClockOut),
                };
                Some(RecordedShift {
                    clock_in_event_id: shift.event_id?,
                    date: local_date_of_minute(self.tz, shift.clock_in),
                    clock_in: from_minute(shift.clock_in),
                    clock_out,
                    state,
                    corrected: corrected
                        .iter()
                        .any(|s| s.corrected && s.event_id == shift.event_id),
                })
            })
            .collect()
    }

    /// Whether approving `candidate` now would take effect without touching
    /// another shift, an unfinished one, or one that is already corrected.
    pub fn accepts(&self, candidate: &PunchCorrection) -> bool {
        let mut shifts = self.pair();
        apply_corrections(&mut shifts, self.corrections);
        if let Some(id) = candidate.target_event_id {
            let replaceable = shifts
                .iter()
                .any(|s| s.event_id == Some(id) && !s.corrected && s.end != ShiftEnd::InProgress);
            if !replaceable {
                return false;
            }
        }
        let candidate = PunchCorrection {
            status: PunchCorrectionStatus::Approved,
            ..candidate.clone()
        };
        apply_corrections(&mut shifts, &[&candidate]).is_empty()
    }
}

fn overlap(a: (i64, i64), b: (i64, i64)) -> i64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0)
}

/// A schedule's hours placed on one concrete date.
struct ScheduledDay {
    work: (i64, i64),
    rest: Option<(i64, i64)>,
}

impl ScheduledDay {
    fn new(tz: Tz, date: NaiveDate, schedule: &FixedSchedule) -> Self {
        let at = |t: crate::domain::HourMinute| local_to_minute(tz, date, t.minutes());
        Self {
            work: (at(schedule.start), at(schedule.end)),
            rest: schedule
                .break_start
                .zip(schedule.break_end)
                .map(|(from, to)| (at(from), at(to))),
        }
    }

    fn rest_within(&self, span: (i64, i64)) -> i64 {
        self.rest.map_or(0, |rest| overlap(span, rest))
    }

    /// Scheduled working minutes inside `span`, break excluded.
    fn work_within(&self, span: (i64, i64)) -> i64 {
        let clipped = (span.0.max(self.work.0), span.1.min(self.work.1));
        (clipped.1 - clipped.0).max(0) - self.rest_within(clipped)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DayKind {
    Workday,
    DayOff,
    NoSchedule,
    NotTracked,
}

#[derive(Debug, Clone, Serialize)]
pub struct AttendanceDay {
    pub date: NaiveDate,
    pub kind: DayKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calendar_name: Option<String>,
    /// Local wall time with offset, minute precision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_clock_in: Option<String>,
    /// Absent while the last shift is open or has no usable clock-out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_clock_out: Option<String>,
    pub scheduled_minutes: i64,
    pub worked_minutes: i64,
    pub outside_schedule_minutes: i64,
    pub late_minutes: i64,
    pub early_leave_minutes: i64,
    pub missing_clock_outs: u32,
    pub no_record: bool,
    pub forced_clock_out: bool,
    pub in_progress: bool,
    pub pending: bool,
    /// At least one shift comes from an approved correction.
    pub corrected: bool,
    /// An approved correction was left out because it overlaps other punches.
    pub correction_conflict: bool,
    #[serde(skip)]
    pub has_shift: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AttendanceTotals {
    pub scheduled_days: u32,
    pub scheduled_minutes: i64,
    pub attended_days: u32,
    pub worked_minutes: i64,
    pub outside_schedule_minutes: i64,
    pub late_count: u32,
    pub late_minutes: i64,
    pub early_leave_count: u32,
    pub early_leave_minutes: i64,
    pub missing_clock_outs: u32,
    pub no_record_days: u32,
}

impl AttendanceTotals {
    fn from_days(days: &[AttendanceDay]) -> Self {
        let mut t = Self::default();
        for d in days {
            t.scheduled_days += u32::from(d.kind == DayKind::Workday);
            t.scheduled_minutes += d.scheduled_minutes;
            t.attended_days += u32::from(d.has_shift);
            t.worked_minutes += d.worked_minutes;
            t.outside_schedule_minutes += d.outside_schedule_minutes;
            t.late_count += u32::from(d.late_minutes > 0);
            t.late_minutes += d.late_minutes;
            t.early_leave_count += u32::from(d.early_leave_minutes > 0);
            t.early_leave_minutes += d.early_leave_minutes;
            t.missing_clock_outs += d.missing_clock_outs;
            t.no_record_days += u32::from(d.no_record);
        }
        t
    }
}

#[derive(Debug, Clone)]
pub struct UserAttendance {
    pub days: Vec<AttendanceDay>,
    pub totals: AttendanceTotals,
}

impl UserAttendance {
    pub fn has_shifts(&self) -> bool {
        self.totals.attended_days > 0
    }
}

/// Org-wide inputs shared by every AppUser in the sheet.
pub struct MonthContext<'a> {
    pub month: Month,
    pub tz: Tz,
    pub now: bson::DateTime,
    /// Sorted by `effective_from` ascending.
    pub versions: &'a [WorkScheduleVersion],
    pub calendar: &'a HashMap<NaiveDate, OrgCalendarDay>,
}

/// Evaluate one AppUser's month. `events` must be that AppUser's clock events
/// in ascending client time, from month start through [`LOOKAHEAD_HOURS`]
/// past month end; `corrections` cover the same period in decision order.
pub fn evaluate_month(
    ctx: &MonthContext<'_>,
    user: &AppUser,
    events: &[&CheckinEvent],
    corrections: &[&PunchCorrection],
) -> UserAttendance {
    let mut shifts = ShiftLog {
        tz: ctx.tz,
        now: ctx.now,
        versions: ctx.versions,
        app_user_id: user.id,
        events,
        corrections,
    }
    .pair();
    let conflicts = apply_corrections(&mut shifts, corrections);
    let mut by_date: HashMap<NaiveDate, Vec<Shift>> = HashMap::new();
    for shift in shifts {
        by_date
            .entry(local_date_of_minute(ctx.tz, shift.clock_in))
            .or_default()
            .push(shift);
    }

    let days: Vec<AttendanceDay> = ctx
        .month
        .days()
        .map(|date| {
            let shifts = by_date.get(&date).map_or(&[][..], Vec::as_slice);
            AttendanceDay {
                correction_conflict: conflicts.contains(&date),
                ..evaluate_day(ctx, user, date, shifts)
            }
        })
        .collect();
    let totals = AttendanceTotals::from_days(&days);
    UserAttendance { days, totals }
}

fn is_tracked(ctx: &MonthContext<'_>, user: &AppUser, date: NaiveDate) -> bool {
    let from = user
        .attendance_from
        .unwrap_or_else(|| local_date(ctx.tz, user.created_at));
    if date < from {
        return false;
    }
    match user.attendance_until {
        Some(until) => date <= until,
        // Disabling an account records no date, so without an explicit end we
        // cannot tell absence from having left.
        None => user.status == AppUserStatus::Active,
    }
}

fn evaluate_day(
    ctx: &MonthContext<'_>,
    user: &AppUser,
    date: NaiveDate,
    shifts: &[Shift],
) -> AttendanceDay {
    let today = local_date(ctx.tz, ctx.now);
    let schedule = resolve_schedule(ctx.versions, user.id, date);
    let calendar = ctx.calendar.get(&date);

    let kind = if shifts.is_empty() && !is_tracked(ctx, user, date) {
        DayKind::NotTracked
    } else if let Some(s) = schedule {
        let is_workday = match calendar.map(|c| c.kind) {
            Some(CalendarDayKind::Workday) => true,
            Some(CalendarDayKind::DayOff) => false,
            None => s
                .weekdays
                .contains(&(date.weekday().number_from_monday() as u8)),
        };
        if is_workday {
            DayKind::Workday
        } else {
            DayKind::DayOff
        }
    } else {
        DayKind::NoSchedule
    };

    let scheduled = schedule.map(|s| ScheduledDay::new(ctx.tz, date, s));
    let format = |minute: i64| format_minute(ctx.tz, minute);

    let mut day = AttendanceDay {
        date,
        kind,
        calendar_name: calendar.and_then(|c| c.name.clone()),
        first_clock_in: shifts.first().map(|s| format(s.clock_in)),
        last_clock_out: match shifts.last().map(|s| s.end) {
            Some(ShiftEnd::Closed { at, .. }) => Some(format(at)),
            _ => None,
        },
        scheduled_minutes: 0,
        worked_minutes: 0,
        outside_schedule_minutes: 0,
        late_minutes: 0,
        early_leave_minutes: 0,
        missing_clock_outs: 0,
        no_record: false,
        forced_clock_out: false,
        in_progress: false,
        pending: date > today || (date == today && shifts.is_empty()),
        corrected: shifts.iter().any(|s| s.corrected),
        correction_conflict: false,
        has_shift: !shifts.is_empty(),
    };

    for shift in shifts {
        match shift.end {
            ShiftEnd::Closed { at, forced } => {
                let span = (shift.clock_in, at);
                let rest = scheduled.as_ref().map_or(0, |s| s.rest_within(span));
                let worked = at - shift.clock_in - rest;
                day.worked_minutes += worked;
                day.outside_schedule_minutes += match (kind, scheduled.as_ref()) {
                    (DayKind::Workday, Some(s)) => worked - s.work_within(span),
                    (DayKind::DayOff, _) => worked,
                    _ => 0,
                };
                day.forced_clock_out |= forced;
            }
            ShiftEnd::InProgress => day.in_progress = true,
            ShiftEnd::Missing => day.missing_clock_outs += 1,
        }
    }

    if let (DayKind::Workday, Some(rule), Some(hours)) = (kind, schedule, scheduled.as_ref()) {
        let (start, end) = hours.work;
        day.scheduled_minutes = hours.work_within(hours.work);
        day.no_record = shifts.is_empty() && date < today;

        if let Some(first) = shifts.first() {
            let grace_end = start + i64::from(rule.late_grace_minutes);
            if first.clock_in > grace_end {
                let counted_from = match rule.late_count_from {
                    LateCountFrom::Start => start,
                    LateCountFrom::GraceEnd => grace_end,
                };
                day.late_minutes = hours.work_within((counted_from, first.clock_in));
            }
        }
        if let Some(ShiftEnd::Closed { at, forced: false }) = shifts.last().map(|s| s.end)
            && at < end
        {
            day.early_leave_minutes = hours.work_within((at, end));
        }
    }
    day
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{AppUserAuthSource, EventInitiatorKind, EventLocation, GeoPoint};

    const TPE: Tz = chrono_tz::Asia::Taipei;

    fn d(raw: &str) -> NaiveDate {
        raw.parse().unwrap()
    }

    fn hm(raw: &str) -> HourMinute {
        raw.parse().unwrap()
    }

    /// `YYYY-MM-DD HH:MM:SS` in Taipei.
    fn at(raw: &str) -> bson::DateTime {
        let utc =
            DateTime::parse_from_str(&format!("{raw} +0800"), "%Y-%m-%d %H:%M:%S %z").unwrap();
        bson::DateTime::from_millis(utc.timestamp_millis())
    }

    fn schedule() -> FixedSchedule {
        FixedSchedule {
            weekdays: vec![1, 2, 3, 4, 5],
            start: hm("09:00"),
            end: hm("18:00"),
            break_start: Some(hm("12:00")),
            break_end: Some(hm("13:00")),
            late_grace_minutes: 0,
            late_count_from: LateCountFrom::Start,
            early_clock_in_minutes: 120,
        }
    }

    fn version(
        user: Option<ObjectId>,
        from: &str,
        schedule: Option<FixedSchedule>,
    ) -> WorkScheduleVersion {
        WorkScheduleVersion {
            id: ObjectId::new(),
            org_id: ObjectId::new(),
            app_user_id: user,
            effective_from: d(from),
            schedule,
            updated_at: at("2027-01-01 00:00:00"),
        }
    }

    fn user() -> AppUser {
        AppUser {
            id: ObjectId::new(),
            org_id: ObjectId::new(),
            username: Some("alice".into()),
            username_lower: Some("alice".into()),
            display_name: "Alice".into(),
            password_hash: None,
            auth_source: AppUserAuthSource::Internal,
            external_key: None,
            status: AppUserStatus::Active,
            needs_password_change: false,
            failed_login_attempts: 0,
            locked_until: None,
            last_login_at: None,
            created_by_dashboard_user_id: None,
            attendance_from: Some(d("2026-01-01")),
            attendance_until: None,
            created_at: at("2026-01-01 00:00:00"),
            updated_at: at("2026-01-01 00:00:00"),
        }
    }

    fn event(kind: CheckinEventType, when: &str, source: EventSource) -> CheckinEvent {
        CheckinEvent {
            id: ObjectId::new(),
            org_id: ObjectId::new(),
            app_user_id: ObjectId::new(),
            event_type: kind,
            occurred_at_client: at(when),
            occurred_at_server: at(when),
            source,
            initiated_by_kind: EventInitiatorKind::AppUser,
            initiated_by_id: ObjectId::new(),
            location: EventLocation {
                coordinates: GeoPoint { lat: 0.0, lng: 0.0 },
                accuracy_meters: None,
                region_name: None,
                manual_label: None,
            },
            reason: None,
            legacy_source_id: None,
        }
    }

    fn clock_in(when: &str) -> CheckinEvent {
        event(CheckinEventType::ClockIn, when, EventSource::App)
    }

    fn clock_out(when: &str) -> CheckinEvent {
        event(CheckinEventType::ClockOut, when, EventSource::App)
    }

    struct Case {
        month: &'static str,
        now: &'static str,
        user: AppUser,
        versions: Vec<WorkScheduleVersion>,
        calendar: Vec<(&'static str, CalendarDayKind)>,
        events: Vec<CheckinEvent>,
        corrections: Vec<PunchCorrection>,
    }

    impl Case {
        /// January 2027 seen from March. 2027-01-04 is a Monday.
        fn new(events: Vec<CheckinEvent>) -> Self {
            Self {
                month: "2027-01",
                now: "2027-03-01 12:00:00",
                user: user(),
                versions: vec![version(None, "2026-01-01", Some(schedule()))],
                calendar: vec![],
                events,
                corrections: vec![],
            }
        }

        fn with_schedule(mut self, edit: impl FnOnce(&mut FixedSchedule)) -> Self {
            edit(self.versions[0].schedule.as_mut().unwrap());
            self
        }

        fn run(&self) -> UserAttendance {
            let calendar = self
                .calendar
                .iter()
                .map(|(date, kind)| {
                    let entry = OrgCalendarDay {
                        id: ObjectId::new(),
                        org_id: ObjectId::new(),
                        date: d(date),
                        kind: *kind,
                        name: None,
                        updated_at: at("2027-01-01 00:00:00"),
                    };
                    (d(date), entry)
                })
                .collect();
            let ctx = MonthContext {
                month: Month::parse(self.month).unwrap(),
                tz: TPE,
                now: at(self.now),
                versions: &self.versions,
                calendar: &calendar,
            };
            evaluate_month(
                &ctx,
                &self.user,
                &self.events.iter().collect::<Vec<_>>(),
                &self.corrections.iter().collect::<Vec<_>>(),
            )
        }

        /// Whether `candidate` could be approved on top of this case.
        fn accepts(&self, candidate: &PunchCorrection) -> bool {
            ShiftLog {
                tz: TPE,
                now: at(self.now),
                versions: &self.versions,
                app_user_id: self.user.id,
                events: &self.events.iter().collect::<Vec<_>>(),
                corrections: &self.corrections.iter().collect::<Vec<_>>(),
            }
            .accepts(candidate)
        }

        fn day(&self, date: &str) -> AttendanceDay {
            self.run()
                .days
                .into_iter()
                .find(|x| x.date == d(date))
                .unwrap()
        }
    }

    // --- pairing ---

    #[test]
    fn month_end_shift_belongs_to_its_clock_in_date() {
        let mut case = Case::new(vec![
            clock_in("2027-01-31 18:00:00"),
            clock_out("2027-02-01 01:00:00"),
        ]);
        assert_eq!(case.day("2027-01-31").worked_minutes, 420);

        // February's query starts at its own midnight, so only the orphan
        // clock-out is visible there.
        case.month = "2027-02";
        case.events.remove(0);
        assert!(!case.run().has_shifts());
    }

    #[test]
    fn clock_out_next_morning_is_missing() {
        let case = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-05 08:55:00"),
            clock_in("2027-01-05 08:56:00"),
            clock_out("2027-01-05 18:00:00"),
        ]);
        let forgotten = case.day("2027-01-04");
        assert_eq!(forgotten.missing_clock_outs, 1);
        assert_eq!(forgotten.worked_minutes, 0);
        assert!(forgotten.last_clock_out.is_none());
        assert_eq!(case.day("2027-01-05").worked_minutes, 484);
    }

    #[test]
    fn cutoff_is_exclusive() {
        let case = |out| {
            Case::new(vec![clock_in("2027-01-04 09:00:00"), clock_out(out)]).day("2027-01-04")
        };
        assert_eq!(case("2027-01-05 06:59:00").missing_clock_outs, 0);
        assert_eq!(case("2027-01-05 07:00:00").missing_clock_outs, 1);
    }

    #[test]
    fn overtime_past_midnight_is_kept() {
        let day = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-05 02:00:00"),
        ])
        .day("2027-01-04");
        assert_eq!(day.worked_minutes, 960);
        assert_eq!(day.outside_schedule_minutes, 480);
    }

    #[test]
    fn friday_shift_is_not_held_open_over_the_weekend() {
        let day = Case::new(vec![
            clock_in("2027-01-08 09:00:00"),
            clock_out("2027-01-09 10:00:00"),
        ])
        .day("2027-01-08");
        assert_eq!(day.missing_clock_outs, 1);
    }

    #[test]
    fn cutoff_falls_back_to_sixteen_hours_without_a_schedule() {
        let run = |out| {
            let mut case = Case::new(vec![clock_in("2027-01-04 09:00:00"), clock_out(out)]);
            case.versions.clear();
            case.day("2027-01-04")
        };
        let kept = run("2027-01-05 00:59:00");
        assert_eq!(kept.kind, DayKind::NoSchedule);
        assert_eq!(kept.worked_minutes, 959);
        assert_eq!(kept.outside_schedule_minutes, 0);
        assert_eq!(run("2027-01-05 01:00:00").missing_clock_outs, 1);
    }

    #[test]
    fn cutoff_never_reaches_back_into_the_clock_in_date() {
        let case = Case::new(vec![
            clock_in("2027-01-04 22:30:00"),
            clock_out("2027-01-04 23:30:00"),
        ])
        .with_schedule(|s| {
            s.start = hm("01:00");
            s.early_clock_in_minutes = 240;
        });
        assert_eq!(case.day("2027-01-04").missing_clock_outs, 0);
    }

    #[test]
    fn open_shift_is_in_progress_until_the_cutoff() {
        let mut case = Case::new(vec![clock_in("2027-01-04 09:00:00")]);
        case.now = "2027-01-05 06:59:00";
        let open = case.day("2027-01-04");
        assert!(open.in_progress);
        assert_eq!(open.missing_clock_outs, 0);

        case.now = "2027-01-05 07:00:00";
        let closed = case.day("2027-01-04");
        assert!(!closed.in_progress);
        assert_eq!(closed.missing_clock_outs, 1);
    }

    #[test]
    fn consecutive_clock_ins_mark_the_first_missing() {
        let day = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_in("2027-01-04 13:00:00"),
            clock_out("2027-01-04 18:00:00"),
        ])
        .day("2027-01-04");
        assert_eq!(day.missing_clock_outs, 1);
        assert_eq!(day.worked_minutes, 300);
    }

    // --- classification ---

    #[test]
    fn schedule_versions_split_at_their_effective_date() {
        let mut later = schedule();
        later.start = hm("10:00");
        let versions = vec![
            version(None, "2027-01-01", Some(schedule())),
            version(None, "2027-02-01", Some(later)),
        ];
        let id = ObjectId::new();
        let start = |date| resolve_schedule(&versions, id, d(date)).map(|s| s.start);
        assert_eq!(start("2026-12-31"), None);
        assert_eq!(start("2027-01-31"), Some(hm("09:00")));
        assert_eq!(start("2027-02-01"), Some(hm("10:00")));
    }

    #[test]
    fn override_applies_to_one_user_until_ended() {
        let (alice, bob) = (ObjectId::new(), ObjectId::new());
        let mut early = schedule();
        early.start = hm("07:00");
        let versions = vec![
            version(None, "2027-01-01", Some(schedule())),
            version(Some(alice), "2027-01-01", Some(early)),
            version(Some(alice), "2027-03-01", None),
        ];
        let start = |id, date| resolve_schedule(&versions, id, d(date)).unwrap().start;
        assert_eq!(start(alice, "2027-02-28"), hm("07:00"));
        assert_eq!(start(bob, "2027-02-28"), hm("09:00"));
        assert_eq!(start(alice, "2027-03-01"), hm("09:00"));
    }

    #[test]
    fn calendar_overrides_weekdays() {
        let mut case = Case::new(vec![]);
        case.calendar = vec![
            ("2027-01-06", CalendarDayKind::DayOff),
            ("2027-01-09", CalendarDayKind::Workday),
        ];
        assert_eq!(case.day("2027-01-06").kind, DayKind::DayOff);
        assert!(!case.day("2027-01-06").no_record);
        let saturday = case.day("2027-01-09");
        assert_eq!(saturday.kind, DayKind::Workday);
        assert_eq!(saturday.scheduled_minutes, 480);
        assert!(saturday.no_record);
        assert_eq!(case.day("2027-01-10").kind, DayKind::DayOff);
    }

    #[test]
    fn mid_month_hire_is_not_absent_beforehand() {
        let mut case = Case::new(vec![]);
        case.user.attendance_from = Some(d("2027-01-15"));
        assert_eq!(case.day("2027-01-14").kind, DayKind::NotTracked);
        assert_eq!(case.day("2027-01-15").kind, DayKind::Workday);
        // 15th plus two full weeks: 11 weekdays.
        assert_eq!(case.run().totals.no_record_days, 11);
    }

    #[test]
    fn creation_date_is_the_default_start() {
        let mut case = Case::new(vec![]);
        case.user.attendance_from = None;
        case.user.created_at = at("2027-01-20 00:30:00");
        assert_eq!(case.day("2027-01-19").kind, DayKind::NotTracked);
        assert_eq!(case.day("2027-01-20").kind, DayKind::Workday);
    }

    #[test]
    fn a_shift_outside_the_period_is_still_evaluated() {
        let mut case = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-04 18:00:00"),
        ]);
        case.user.attendance_from = Some(d("2027-01-15"));
        assert_eq!(case.day("2027-01-04").kind, DayKind::Workday);
    }

    #[test]
    fn disabled_user_without_end_date_is_not_absent() {
        let mut case = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-04 18:00:00"),
        ]);
        case.user.status = AppUserStatus::Disabled;
        let totals = case.run().totals;
        assert_eq!((totals.scheduled_days, totals.no_record_days), (1, 0));

        case.user.attendance_until = Some(d("2027-01-05"));
        assert!(case.day("2027-01-05").no_record);
        assert_eq!(case.day("2027-01-06").kind, DayKind::NotTracked);
    }

    // --- daily rules ---

    #[test]
    fn normal_day() {
        let day = Case::new(vec![
            clock_in("2027-01-04 08:58:00"),
            clock_out("2027-01-04 18:03:00"),
        ])
        .day("2027-01-04");
        assert_eq!(day.worked_minutes, 485);
        assert_eq!(day.outside_schedule_minutes, 5);
        assert_eq!((day.late_minutes, day.early_leave_minutes), (0, 0));
        assert_eq!(
            day.first_clock_in.as_deref(),
            Some("2027-01-04T08:58:00+08:00")
        );
    }

    #[test]
    fn grace_and_late_count_modes() {
        let late = |when, mode| {
            Case::new(vec![clock_in(when), clock_out("2027-01-04 18:00:00")])
                .with_schedule(|s| {
                    s.late_grace_minutes = 5;
                    s.late_count_from = mode;
                })
                .day("2027-01-04")
                .late_minutes
        };
        assert_eq!(late("2027-01-04 09:05:40", LateCountFrom::Start), 0);
        assert_eq!(late("2027-01-04 09:06:00", LateCountFrom::Start), 6);
        assert_eq!(late("2027-01-04 09:06:00", LateCountFrom::GraceEnd), 1);
    }

    #[test]
    fn lateness_excludes_the_break_and_is_capped() {
        let late = |i, o| {
            Case::new(vec![clock_in(i), clock_out(o)])
                .day("2027-01-04")
                .late_minutes
        };
        assert_eq!(late("2027-01-04 13:30:00", "2027-01-04 18:00:00"), 210);
        assert_eq!(late("2027-01-04 20:00:00", "2027-01-04 21:00:00"), 480);
    }

    #[test]
    fn half_day_does_not_lose_a_full_break() {
        let day = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-04 12:00:00"),
        ])
        .day("2027-01-04");
        assert_eq!(day.worked_minutes, 180);
        assert_eq!(day.early_leave_minutes, 300);
    }

    #[test]
    fn day_off_work_is_shown_without_exceptions() {
        let day = Case::new(vec![
            clock_in("2027-01-09 10:00:00"),
            clock_out("2027-01-09 11:00:00"),
        ])
        .day("2027-01-09");
        assert_eq!(day.kind, DayKind::DayOff);
        assert_eq!((day.worked_minutes, day.outside_schedule_minutes), (60, 60));
        assert_eq!((day.late_minutes, day.early_leave_minutes), (0, 0));
    }

    #[test]
    fn forced_checkout_does_not_count_as_early_leave() {
        let day = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            event(
                CheckinEventType::ClockOut,
                "2027-01-04 17:00:00",
                EventSource::AdminForce,
            ),
        ])
        .day("2027-01-04");
        assert!(day.forced_clock_out);
        assert_eq!(day.early_leave_minutes, 0);
        assert_eq!(day.worked_minutes, 420);
    }

    #[test]
    fn today_and_future_are_pending_not_absent() {
        let mut case = Case::new(vec![]);
        case.now = "2027-01-06 23:59:00";
        assert!(case.day("2027-01-05").no_record);
        for date in ["2027-01-06", "2027-01-07"] {
            let day = case.day(date);
            assert!(day.pending && !day.no_record, "{date}");
        }
        // Pending workdays still count toward the scheduled total.
        assert_eq!(case.run().totals.scheduled_days, 21);
    }

    #[test]
    fn totals_add_up() {
        let totals = Case::new(vec![
            clock_in("2027-01-04 09:10:00"),
            clock_out("2027-01-04 17:30:00"),
            clock_in("2027-01-05 09:00:00"),
        ])
        .run()
        .totals;
        assert_eq!(
            totals,
            AttendanceTotals {
                scheduled_days: 21,
                scheduled_minutes: 21 * 480,
                attended_days: 2,
                worked_minutes: 440,
                outside_schedule_minutes: 0,
                late_count: 1,
                late_minutes: 10,
                early_leave_count: 1,
                early_leave_minutes: 30,
                missing_clock_outs: 1,
                no_record_days: 19,
            }
        );
    }

    // --- corrections ---

    fn correction(target: Option<&CheckinEvent>, from: &str, to: &str) -> PunchCorrection {
        PunchCorrection {
            id: ObjectId::new(),
            org_id: ObjectId::new(),
            app_user_id: ObjectId::new(),
            date: d(&from[..10]),
            target_event_id: target.map(|e| e.id),
            recorded_clock_in: None,
            recorded_clock_out: None,
            clock_in: at(from),
            clock_out: at(to),
            reason: "forgot".into(),
            status: PunchCorrectionStatus::Approved,
            decided_at: None,
            decided_by: None,
            decision_note: None,
            revoked_at: None,
            revoked_by: None,
            created_at: at(from),
            updated_at: at(from),
        }
    }

    #[test]
    fn correcting_a_missing_clock_out() {
        let mut case = Case::new(vec![clock_in("2027-01-04 09:00:00")]);
        let mut fix = correction(
            Some(&case.events[0]),
            "2027-01-04 09:00:00",
            "2027-01-04 18:00:00",
        );
        assert!(case.accepts(&fix));

        fix.status = PunchCorrectionStatus::Pending;
        case.corrections = vec![fix];
        let day = case.day("2027-01-04");
        assert_eq!((day.missing_clock_outs, day.corrected), (1, false));

        case.corrections[0].status = PunchCorrectionStatus::Approved;
        let day = case.day("2027-01-04");
        assert_eq!((day.worked_minutes, day.missing_clock_outs), (480, 0));
        assert!(day.corrected && !day.correction_conflict);

        // A corrected shift needs its approval revoked before another change.
        let again = correction(
            Some(&case.events[0]),
            "2027-01-04 09:00:00",
            "2027-01-04 17:00:00",
        );
        assert!(!case.accepts(&again));
    }

    #[test]
    fn correcting_a_late_clock_in() {
        let mut case = Case::new(vec![
            clock_in("2027-01-04 14:00:00"),
            clock_out("2027-01-04 18:00:00"),
        ]);
        case.corrections = vec![correction(
            Some(&case.events[0]),
            "2027-01-04 09:00:00",
            "2027-01-04 18:00:00",
        )];
        let day = case.day("2027-01-04");
        assert_eq!((day.late_minutes, day.worked_minutes), (0, 480));
        assert_eq!(day.missing_clock_outs, 0);
    }

    #[test]
    fn adding_a_shift_to_an_empty_day() {
        let mut case = Case::new(vec![]);
        assert!(case.day("2027-01-04").no_record);
        case.corrections = vec![correction(
            None,
            "2027-01-04 09:00:00",
            "2027-01-04 17:30:00",
        )];
        let day = case.day("2027-01-04");
        assert!(!day.no_record && day.corrected);
        assert_eq!((day.worked_minutes, day.early_leave_minutes), (450, 30));
    }

    #[test]
    fn a_correction_replaces_a_forced_clock_out() {
        let mut case = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            event(
                CheckinEventType::ClockOut,
                "2027-01-04 23:00:00",
                EventSource::AdminForce,
            ),
        ]);
        case.corrections = vec![correction(
            Some(&case.events[0]),
            "2027-01-04 09:00:00",
            "2027-01-04 17:00:00",
        )];
        let day = case.day("2027-01-04");
        assert!(!day.forced_clock_out);
        assert_eq!(day.early_leave_minutes, 60);
    }

    #[test]
    fn overlapping_corrections_are_never_counted_twice() {
        let add = |from, to| correction(None, from, to);
        let mut case = Case::new(vec![
            clock_in("2027-01-04 09:00:00"),
            clock_out("2027-01-04 12:00:00"),
        ]);
        assert!(!case.accepts(&add("2027-01-04 11:59:00", "2027-01-04 18:00:00")));
        // Touching the previous shift is not an overlap.
        assert!(case.accepts(&add("2027-01-04 12:00:00", "2027-01-04 18:00:00")));

        case.corrections = vec![add("2027-01-04 08:00:00", "2027-01-04 18:00:00")];
        let day = case.day("2027-01-04");
        assert_eq!(day.worked_minutes, 180);
        assert!(day.correction_conflict && !day.corrected);
    }

    #[test]
    fn open_and_unknown_shifts_cannot_be_corrected() {
        let mut case = Case::new(vec![clock_in("2027-01-04 14:00:00")]);
        case.now = "2027-01-04 19:00:00";
        let fix = |target| correction(target, "2027-01-04 09:00:00", "2027-01-04 18:00:00");
        assert!(!case.accepts(&fix(Some(&case.events[0]))));
        assert!(!case.accepts(&fix(None)));
        assert!(!case.accepts(&fix(Some(&clock_in("2027-01-04 09:00:00")))));
    }

    #[test]
    fn local_times_follow_daylight_saving() {
        let ny = chrono_tz::America::New_York;
        let hours = |date: &str| {
            let at = |t: &str| to_minute(local_time(ny, d(date), hm(t)));
            (at("09:00") - at("00:00")) / 60
        };
        assert_eq!(
            (
                hours("2027-03-14"),
                hours("2027-11-07"),
                hours("2027-06-01")
            ),
            (8, 10, 9)
        );
    }

    // --- time zones ---

    #[test]
    fn daylight_saving_days_have_their_real_length() {
        let ny = chrono_tz::America::New_York;
        let length = |date: &str| {
            local_to_minute(ny, d(date) + Days::new(1), 0) - local_to_minute(ny, d(date), 0)
        };
        assert_eq!(length("2027-03-14"), 23 * 60);
        assert_eq!(length("2027-11-07"), 25 * 60);
        assert_eq!(length("2027-06-01"), 24 * 60);
    }

    #[test]
    fn skipped_and_repeated_wall_times_resolve() {
        let ny = chrono_tz::America::New_York;
        let at = |date: &str, time: &str| local_to_minute(ny, d(date), hm(time).minutes());
        assert_eq!(at("2027-03-14", "02:30"), at("2027-03-14", "03:00"));
        assert_eq!(at("2027-11-07", "02:00") - at("2027-11-07", "01:30"), 90);
    }

    #[test]
    fn month_parsing_is_strict() {
        assert_eq!(Month::parse("2028-02").unwrap().last, d("2028-02-29"));
        for bad in [
            "2027-13",
            "2027-00",
            "2027-1",
            "27-01",
            "2027/01",
            "",
            "2027-01-01",
            "+027-01",
        ] {
            assert!(Month::parse(bad).is_none(), "{bad}");
        }
    }
}
