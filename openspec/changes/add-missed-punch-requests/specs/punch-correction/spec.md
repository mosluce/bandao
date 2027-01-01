## ADDED Requirements

### Requirement: AppUser can review their own shifts and punch anomalies

The system SHALL provide `GET /app/attendance/days` returning, for the calling AppUser only, each date from the first day of the previous calendar month through today with its recorded shifts, each shift's `clock_in` event id, local start and end times, and state (`closed`, `in_progress`, or `missing_clock_out`), and any `pending` or `approved` correction for that date. Dates and times SHALL use the Org timezone, and these dates SHALL be the ones open to correction. A shift that is `missing_clock_out` and has no applied correction SHALL be a punch anomaly. A date without any punch SHALL NOT be reported as an anomaly. The state SHALL be determined by the same pairing and cutoff rules as the attendance sheet.

#### Scenario: Forgotten clock-out becomes an anomaly
- **WHEN** an AppUser clocks in on Monday, never clocks out, and the cutoff on Tuesday has passed
- **THEN** Monday is returned with a `missing_clock_out` shift

#### Scenario: Day without punches is not an anomaly
- **WHEN** an AppUser has no punches on a past workday
- **THEN** that date is returned without an anomaly

#### Scenario: Approved correction resolves the anomaly
- **WHEN** a correction for the `missing_clock_out` shift is approved
- **THEN** that shift is no longer an anomaly

### Requirement: AppUser punch-correction endpoints require the attendance feature

Every `/app/attendance/*` endpoint SHALL require an authenticated AppUser who has completed any forced password change, SHALL operate only on the caller's own data, and SHALL return `403 ATTENDANCE_DISABLED` while the Org's attendance feature is disabled. References to another AppUser's records SHALL return `NOT_FOUND`.

#### Scenario: Feature disabled
- **WHEN** an AppUser in an Org with attendance disabled calls any `/app/attendance/*` endpoint
- **THEN** the response is `403 ATTENDANCE_DISABLED`

#### Scenario: Another AppUser's request is hidden
- **WHEN** an AppUser withdraws a correction belonging to a colleague
- **THEN** the response is `404 NOT_FOUND`

### Requirement: AppUser can request a punch correction

The system SHALL provide `POST /app/attendance/corrections` accepting `date`, optional `target_event_id`, `clock_in` and `clock_out` in `HH:MM`, `clock_out_next_day` (default `false`), and a `reason` of 1 to 200 characters after trimming. With a target, the request SHALL correct the recorded shift started by that `clock_in` event; without one, it SHALL propose an additional shift. A successful request SHALL be stored as `pending` together with the recorded shift times at submission.

The system SHALL reject with `VALIDATION` any request where:

- the date is in the future or before the first day of the previous calendar month;
- the target is not the caller's own `clock_in` on that local date;
- the clock-out is not later than the clock-in, is in the future, or is not earlier than the shift cutoff for the requested clock-in.

The system SHALL reject with `409 CORRECTION_CONFLICT` any request where the target shift is still in progress, the target already has an approved correction, the requested shift overlaps another shift of the caller, or the caller already has a `pending` request for that date. At most one `pending` request per AppUser and date SHALL be enforced by a unique index.

#### Scenario: Forgotten clock-out
- **WHEN** an AppUser targets Monday's `missing_clock_out` shift with `09:00`–`18:00` and a reason
- **THEN** the response is `201` with a `pending` correction
- **AND** the attendance sheet is unchanged until it is approved

#### Scenario: Forgotten clock-in noticed later
- **WHEN** an AppUser arrived at 09:00, first clocked in at 14:00, clocked out at 18:00, and requests `09:00`–`18:00` targeting that shift
- **THEN** the request is accepted as a correction of the same shift

#### Scenario: Whole day forgotten
- **WHEN** an AppUser requests `09:00`–`18:00` without a target on a past date with no punches
- **THEN** the request is accepted as an additional shift

#### Scenario: Overlapping shift
- **WHEN** the requested shift overlaps another shift on that date
- **THEN** the response is `409 CORRECTION_CONFLICT`

#### Scenario: Duplicate request
- **WHEN** an AppUser submits two requests for the same date at the same time
- **THEN** exactly one is stored and the other returns `409 CORRECTION_CONFLICT`

#### Scenario: Too old
- **WHEN** today is 2027-03-10 and an AppUser requests a correction for 2027-01-31
- **THEN** the response is a `VALIDATION` error

### Requirement: AppUser can track and withdraw requests

The system SHALL provide `GET /app/attendance/corrections` returning the caller's requests newest first with cursor pagination, including status, decision time, and rejection note, but not the approver's identity. The caller SHALL be able to withdraw a `pending` request. Withdrawing a request in any other status SHALL return `409 CORRECTION_CONFLICT`.

#### Scenario: Withdraw a pending request
- **WHEN** an AppUser withdraws their `pending` request
- **THEN** its status becomes `withdrawn` and a new request for that date is allowed

#### Scenario: Already decided
- **WHEN** an AppUser withdraws an approved request
- **THEN** the response is `409 CORRECTION_CONFLICT`

### Requirement: Admin can decide correction requests

The system SHALL provide admin-only endpoints under `/attendance/corrections` to list requests by status, count pending requests, approve, reject with an optional note of up to 200 characters, and revoke an approval. They SHALL follow the access and feature rules of the other `/attendance/*` endpoints. Only `pending` requests SHALL be approved or rejected, and only `approved` requests SHALL be revoked; any other transition SHALL return `409 CORRECTION_CONFLICT`. Approval SHALL re-check conflicts against current punches and corrections. Each decision SHALL record the deciding dashboard user and time. Requests SHALL NOT be deleted by any decision.

#### Scenario: Member is rejected
- **WHEN** a dashboard `member` calls any `/attendance/corrections` endpoint
- **THEN** the response is `403 FORBIDDEN`

#### Scenario: Two admins decide at once
- **WHEN** one admin approves and another rejects the same request concurrently
- **THEN** exactly one decision is stored and the other returns `409 CORRECTION_CONFLICT`

#### Scenario: Punch arrives before approval
- **WHEN** an offline punch synced after submission makes the requested shift overlap a recorded shift
- **THEN** approval returns `409 CORRECTION_CONFLICT` and the request stays `pending`

#### Scenario: Approval is revoked
- **WHEN** an admin revokes an approved correction
- **THEN** the attendance sheet returns to the values derived from recorded punches

### Requirement: Approved corrections are applied to attendance results

After pairing recorded events, the system SHALL apply each `approved` correction: one with a target replaces that shift's start and end, and one without adds a shift. All attendance rules SHALL then be evaluated on the corrected shifts, and a corrected shift SHALL NOT count as a forced clock-out. A correction whose shift overlaps another shift SHALL NOT be applied, and its day SHALL be marked `correction_conflict`. Corrections in any other status SHALL have no effect. Stored punch events SHALL NOT be modified, and the generic checkin-events export SHALL NOT include corrections.

The attendance sheet SHALL mark each day with an applied correction as `corrected` and report the number of `pending` corrections per AppUser for the month. The xlsx export SHALL include both.

#### Scenario: Corrected clock-out
- **WHEN** a `missing_clock_out` shift from 09:00 is corrected to end at 18:00 under a `09:00`–`18:00` schedule with break `12:00`–`13:00`
- **THEN** the day has 480 worked minutes, no missing clock-out, and `corrected = true`

#### Scenario: Corrected clock-in removes lateness
- **WHEN** a 14:00–18:00 shift is corrected to 09:00–18:00 under the same schedule
- **THEN** `late_minutes` is `0`

#### Scenario: Late punch after approval
- **WHEN** an additional shift was approved and an offline shift overlapping it is synced later
- **THEN** only the recorded shift counts and the day is marked `correction_conflict`

#### Scenario: Export agrees with the sheet
- **WHEN** an admin exports a month containing corrected days and pending requests
- **THEN** the export marks the same days and reports the same pending count as the sheet endpoint

### Requirement: Admin-web presents correction requests

Admin-web SHALL provide `/attendance/corrections`, showing pending requests by default with the AppUser, date, recorded times, requested times, and reason, and allowing approve, reject, and revoke. Revoking SHALL require confirmation. `/attendance` SHALL mark corrected and conflicting days and, when requests are pending for the month, show the count with a link to this page. Non-admins SHALL be redirected.

#### Scenario: Compare before approving
- **WHEN** an admin opens a pending request for a `missing_clock_out` shift
- **THEN** the recorded clock-in, the missing clock-out, and the requested times are shown together

#### Scenario: Pending requests affect the month
- **WHEN** an admin views a month with two pending requests
- **THEN** the page states that two requests are awaiting a decision
