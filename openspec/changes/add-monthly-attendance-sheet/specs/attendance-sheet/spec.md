## ADDED Requirements

### Requirement: Clock events are paired into shifts

The system SHALL order an AppUser's `clock_in` and `clock_out` events by `occurred_at_client` and pair each `clock_in` with the next event when that event is a `clock_out` earlier than the shift cutoff. The cutoff SHALL be the scheduled `start` on the local date after the `clock_in` date, minus that schedule's `early_clock_in_minutes`, regardless of whether that date is a workday, and never earlier than local midnight. When no schedule is in effect on that following date, the cutoff SHALL be 16 hours after the `clock_in`. A shift SHALL belong to the local date of its `clock_in` in the Org timezone. An unpaired `clock_in` SHALL be marked `missing_clock_out` and contribute no worked time, except that it SHALL be `in_progress` when no later event exists and the cutoff has not been reached. An unpaired `clock_out` SHALL be ignored. Transfer events SHALL NOT affect pairing. Stored events SHALL NOT be modified.

#### Scenario: Shift crosses midnight at month end
- **WHEN** an AppUser clocks in at 18:00 on 31 January and out at 01:00 on 1 February
- **THEN** the shift belongs to 31 January
- **AND** it does not appear in February's sheet

#### Scenario: Forgotten clock-out is closed the next morning
- **WHEN** the schedule starts at `09:00` with `early_clock_in_minutes = 120`, and an AppUser clocks in at 09:00 and next clocks out at 08:55 the following day
- **THEN** the first day is marked `missing_clock_out` with no worked time from that shift

#### Scenario: Overtime past midnight is kept
- **WHEN** under the same schedule an AppUser clocks in at 09:00 and out at 02:00 the following day
- **THEN** the events form one shift belonging to the first day

#### Scenario: Friday shift is not held open over the weekend
- **WHEN** under a Monday–Friday schedule an AppUser clocks in on Friday and next clocks out on Saturday at 10:00
- **THEN** Friday is marked `missing_clock_out`

#### Scenario: Imported consecutive clock-ins
- **WHEN** two `clock_in` events occur without a `clock_out` between them
- **THEN** the first is marked `missing_clock_out`

### Requirement: Each day is classified before evaluation

Each date in the month SHALL be classified as exactly one of `workday`, `day_off`, `no_schedule`, or `not_tracked`. Dates outside the AppUser's attendance period SHALL be `not_tracked` unless a shift belongs to them. For a disabled AppUser without `attendance_until`, dates without a shift SHALL also be `not_tracked`. Other dates SHALL be `no_schedule` when no schedule is in effect, and otherwise follow the Org calendar and then the schedule's weekdays.

#### Scenario: Mid-month hire
- **WHEN** an AppUser's `attendance_from` is the 15th and they have no earlier shifts
- **THEN** the 1st through 14th are `not_tracked` and count toward no totals

#### Scenario: No schedule configured
- **WHEN** a shift belongs to a date with no schedule in effect
- **THEN** the day is `no_schedule`, its worked time is shown, and lateness is not evaluated

### Requirement: Worked time and exceptions are computed per day

Event times SHALL be truncated to the minute. Worked minutes SHALL be the sum of the day's paired shifts minus their overlap with the scheduled break. When a schedule is in effect, `outside_schedule_minutes` SHALL be the portion of worked minutes outside the scheduled working time, or all worked minutes on a `day_off`; under `no_schedule` it SHALL be `0`. On a `workday`, the system SHALL compute:

- `late_minutes`: when the first `clock_in` is later than `start` plus the grace period, the scheduled working minutes from `start` (when `late_count_from = start`) or from the end of the grace period (when `grace_end`) to that `clock_in`; otherwise `0`.
- `early_leave_minutes`: when the last shift is paired and ends before `end`, the scheduled working minutes between that `clock_out` and `end`; otherwise `0`.
- `no_record`: `true` when no shift belongs to the date and the date has ended in the Org timezone.

Scheduled working minutes SHALL exclude the break and SHALL NOT exceed the day's schedule. Today without a shift and future dates SHALL be `pending`. Lateness, early leave, and `no_record` SHALL NOT be evaluated on other day types. A shift closed by `admin_force` SHALL set `forced_clock_out`, and early leave SHALL NOT be evaluated when the last shift is forced. The system SHALL NOT label any time as overtime or absence without leave.

#### Scenario: Normal day
- **WHEN** the schedule is `09:00`–`18:00` with break `12:00`–`13:00` and the shift is 08:58–18:03
- **THEN** worked time is 485 minutes, of which 5 are `outside_schedule_minutes`, with no late or early-leave minutes

#### Scenario: Within grace
- **WHEN** grace is 5 minutes, start is `09:00`, and the first clock-in is 09:05:40
- **THEN** `late_minutes` is `0`

#### Scenario: Beyond grace
- **WHEN** grace is 5 minutes, start is `09:00`, and the first clock-in is 09:06
- **THEN** `late_minutes` is `6` when `late_count_from = start`
- **AND** `late_minutes` is `1` when `late_count_from = grace_end`

#### Scenario: Half day does not lose a full break
- **WHEN** the break is `12:00`–`13:00` and the only shift is 09:00–12:00
- **THEN** worked time is 180 minutes
- **AND** `early_leave_minutes` is `300` for an `18:00` end

#### Scenario: Work on a day off
- **WHEN** a paired shift belongs to a `day_off`
- **THEN** its worked time is shown and no exception is evaluated

#### Scenario: Forced checkout
- **WHEN** the day's last shift was closed by an admin before `end`
- **THEN** `forced_clock_out` is `true` and `early_leave_minutes` is `0`

### Requirement: Admin can view a monthly attendance sheet

The system SHALL provide `GET /attendance/sheet?month=YYYY-MM`, returning for each included AppUser the daily results and monthly totals: scheduled days, scheduled minutes, attended days, worked minutes, outside-schedule minutes, late count and minutes, early-leave count and minutes, missing clock-outs, and no-record days. Scheduled totals SHALL cover all tracked workdays in the month, including pending ones. Active AppUsers SHALL be included; disabled AppUsers SHALL be included only when a shift belongs to the month. A malformed month SHALL return `VALIDATION`. Date boundaries SHALL use the Org timezone, including daylight-saving transitions.

#### Scenario: Current month
- **WHEN** an admin requests the current month
- **THEN** future workdays are `pending` and do not count as no-record days

#### Scenario: Disabled AppUser with shifts
- **WHEN** an AppUser was disabled mid-month after working earlier that month
- **THEN** they appear in that month's sheet

#### Scenario: Late offline event
- **WHEN** an offline event for a past date is synced after the sheet was first viewed
- **THEN** the next request reflects it

### Requirement: Admin can export the monthly sheet as xlsx

The system SHALL provide `GET /attendance/sheet/export?month=YYYY-MM`, returning an xlsx file with a summary worksheet and a daily-detail worksheet whose values match the sheet endpoint. The file SHALL state the month, Org timezone, generation time, and that leave is not included. User-controlled text SHALL be written as strings, never formulas.

#### Scenario: Export matches the sheet
- **WHEN** an admin exports a month with no intervening data changes
- **THEN** the totals equal those returned by the sheet endpoint

#### Scenario: Name resembling a formula
- **WHEN** an AppUser's display name starts with `=`
- **THEN** the cell contains the literal text

### Requirement: Admin-web presents attendance pages

Admin-web SHALL provide `/attendance` with a month selector, per-AppUser totals, expandable daily details, and export; and `/settings/attendance` for the feature toggle, schedules, calendar, and attendance periods. `/attendance` SHALL state that leave is not included and remind the admin to confirm who may receive the export. When no Org schedule exists, it SHALL link to the settings page. Non-admins SHALL be redirected from both pages.

#### Scenario: First use
- **WHEN** an admin opens `/attendance` with the feature enabled and no Org schedule
- **THEN** the page prompts them to configure one and links to `/settings/attendance`

#### Scenario: Feature disabled
- **WHEN** an admin opens `/attendance` while the feature is disabled
- **THEN** the page explains that it is disabled and links to `/settings/attendance`
