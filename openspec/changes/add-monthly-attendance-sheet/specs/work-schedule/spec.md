## ADDED Requirements

### Requirement: Attendance is an opt-in Org feature

The system SHALL store `settings.attendance.enabled` per Org and treat an absent value as `false`. An admin SHALL be able to change it through `PATCH /orgs/me/settings` using `attendance_enabled`, regardless of whether AppUsers are on shift. Every `/attendance/*` endpoint SHALL return `403 ATTENDANCE_DISABLED` while it is `false`. Disabling the feature SHALL NOT delete stored attendance configuration. The settings response SHALL include the effective value.

#### Scenario: Existing Org is unaffected
- **WHEN** an Org has no `settings.attendance` value and its admin calls an `/attendance/*` endpoint
- **THEN** the response is `403 ATTENDANCE_DISABLED`

#### Scenario: Enable while workers are on shift
- **WHEN** an admin sets `attendance_enabled = true` while an AppUser is `on_site`
- **THEN** the update succeeds

#### Scenario: Configuration survives a toggle
- **WHEN** an admin disables and then re-enables attendance
- **THEN** previously stored schedules and calendar days are still present

### Requirement: Attendance endpoints are admin-only and Org-scoped

Every `/attendance/*` endpoint SHALL require the `admin` role in `current_org`. References to another Org's records SHALL return `NOT_FOUND`.

#### Scenario: Member is rejected
- **WHEN** a dashboard `member` calls any `/attendance/*` endpoint
- **THEN** the response is `403 FORBIDDEN`

#### Scenario: Cross-Org AppUser is hidden
- **WHEN** an admin references an AppUser belonging to another Org
- **THEN** the response is `404 NOT_FOUND`

### Requirement: Admin can define fixed work schedules

A schedule SHALL contain a non-empty set of ISO weekdays (`1`–`7`), `start` and `end` in `HH:MM`, an optional break with `break_start` and `break_end`, `late_grace_minutes` from `0` to `60` (default `0`), `late_count_from` as `start` or `grace_end` (default `start`), and `early_clock_in_minutes` from `0` to `240` (default `120`). `end` SHALL be later than `start`. A break SHALL have both bounds, end after it starts, lie within working hours, and leave positive scheduled time. Invalid schedules SHALL be rejected with `VALIDATION`.

#### Scenario: Valid schedule
- **WHEN** an admin submits weekdays 1–5, `09:00`–`18:00`, break `12:00`–`13:00`
- **THEN** the schedule is stored with 480 scheduled minutes per workday

#### Scenario: Overnight schedule is rejected
- **WHEN** an admin submits `22:00`–`06:00`
- **THEN** the response is a `VALIDATION` error

### Requirement: Schedules are versioned by effective date

Each schedule version SHALL have an `effective_from` local date and apply either to the Org or to one AppUser. At most one version SHALL exist per target and effective date; submitting the same pair again SHALL replace it. An AppUser version MAY carry no schedule, meaning a return to the Org default. For any date, the system SHALL use the latest AppUser version effective on or before that date, falling back to the latest such Org version when none exists or it carries no schedule. Admins SHALL be able to list and delete versions.

#### Scenario: Change does not rewrite earlier dates
- **WHEN** the Org schedule starts at `09:00` from 2027-01-01 and at `10:00` from 2027-02-01
- **THEN** 2027-01-31 is evaluated against `09:00` and 2027-02-01 against `10:00`

#### Scenario: AppUser override wins
- **WHEN** an AppUser version and an Org version are both effective on a date
- **THEN** the AppUser schedule is used for that AppUser only

#### Scenario: Override is ended
- **WHEN** an AppUser version without a schedule becomes effective on 2027-03-01
- **THEN** the Org schedule applies to that AppUser from 2027-03-01

### Requirement: Admin can maintain an Org calendar

An admin SHALL be able to mark a local date as `day_off` or `workday` with an optional name of up to 60 characters, list entries by year, and remove an entry. At most one entry SHALL exist per Org and date. An entry SHALL override the schedule's weekdays for that date. A `workday` entry SHALL use the hours of the schedule in effect. The system SHALL NOT pre-populate public holidays.

#### Scenario: Weekday marked as day off
- **WHEN** a Wednesday in a Monday–Friday schedule is marked `day_off`
- **THEN** that date is evaluated as a day off

#### Scenario: Saturday marked as workday
- **WHEN** a Saturday is marked `workday` under a Monday–Friday schedule
- **THEN** that date is evaluated as a workday using the schedule's hours

### Requirement: Admin can bound an AppUser's attendance period

An admin SHALL be able to list AppUsers with their attendance periods, and to set or clear `attendance_from` and `attendance_until` local dates for an AppUser, including AppUsers with external authentication. `attendance_until` SHALL NOT precede `attendance_from`. When `attendance_from` is unset, the AppUser's creation date in the Org timezone SHALL be used.

#### Scenario: Externally authenticated AppUser
- **WHEN** an admin sets `attendance_from` for an AppUser in an Org using external authentication
- **THEN** the update succeeds

#### Scenario: Inverted period is rejected
- **WHEN** an admin sets `attendance_until` earlier than `attendance_from`
- **THEN** the response is a `VALIDATION` error
