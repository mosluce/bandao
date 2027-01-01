## MODIFIED Requirements

### Requirement: AppUser checkin status is governed by a three-state machine

The system SHALL maintain a `checkin_user_status` row per AppUser containing `status: off_duty | on_site | in_transit`, `current_shift_started_at: DateTime | null`, and `last_event_id: ObjectId | null`. Newly created AppUsers SHALL start with `status = off_duty`, `current_shift_started_at = null`, `last_event_id = null`. Each successful event SHALL atomically update both the `checkin_events` row (insert) and the `checkin_user_status` row (update). The legal transitions are exactly:

| From | Event | To |
|---|---|---|
| `off_duty` | `clock_in` | `on_site` |
| `on_site` | `clock_out` | `off_duty` |
| `on_site` | `transfer_out` | `in_transit` |
| `in_transit` | `transfer_in` | `on_site` |
| `in_transit` | `clock_out` | `off_duty` |

When the AppUser's open shift has expired (see "Open shifts expire at the attendance cutoff"), `clock_in` SHALL additionally be accepted from `on_site` or `in_transit`; it SHALL move the status to `on_site` and set `current_shift_started_at` to the new event's `occurred_at_client`. The status update SHALL be conditional on both the prior status and the prior `last_event_id`, so that concurrent submissions cannot both succeed.

Any other (status, event) pair SHALL be rejected with `422 INVALID_TRANSITION`. The error body SHALL include the AppUser's current `status` and the attempted `event_type`.

#### Scenario: New AppUser starts off duty

- **WHEN** an admin creates a new AppUser
- **THEN** a `checkin_user_status` row is inserted with `app_user_id`, `org_id`, `status = off_duty`, `current_shift_started_at = null`, `last_event_id = null`

#### Scenario: Successful clock_in transitions off_duty to on_site

- **WHEN** an AppUser with `status = off_duty` submits a valid `clock_in` event
- **THEN** the event is recorded with `event_type = clock_in`
- **AND** the AppUser's status row is updated to `status = on_site`, `current_shift_started_at = event.occurred_at_client`, `last_event_id = new_event.id`

#### Scenario: Successful transfer_out from on_site

- **WHEN** an AppUser with `status = on_site` submits a `transfer_out` event
- **THEN** the AppUser's status becomes `in_transit`
- **AND** `current_shift_started_at` is unchanged (the shift continues across transfers)

#### Scenario: Successful transfer_in from in_transit

- **WHEN** an AppUser with `status = in_transit` submits a `transfer_in` event
- **THEN** the AppUser's status returns to `on_site`
- **AND** the event represents arrival at the next worksite (location captured per-event); the system does NOT compare the location against the original `clock_in` location

#### Scenario: Successful clock_out from in_transit

- **WHEN** an AppUser with `status = in_transit` submits a `clock_out` event
- **THEN** the AppUser's status becomes `off_duty`
- **AND** `current_shift_started_at` is reset to `null`

#### Scenario: Multi-site shift cycle is supported

- **WHEN** an AppUser performs `clock_in → transfer_out → transfer_in → transfer_out → transfer_in → clock_out` in chronological order
- **THEN** every transition is accepted (the AppUser visited 3 worksites in one shift)
- **AND** the final status is `off_duty`

#### Scenario: clock_in while already on shift rejected

- **WHEN** an AppUser with `status = on_site` or `status = in_transit` whose shift has not expired submits `clock_in`
- **THEN** the request is rejected with `INVALID_TRANSITION`
- **AND** no event is recorded and the status row is unchanged

#### Scenario: clock_out while off duty rejected

- **WHEN** an AppUser with `status = off_duty` submits `clock_out`
- **THEN** the request is rejected with `INVALID_TRANSITION`

#### Scenario: transfer_in from on_site rejected

- **WHEN** an AppUser with `status = on_site` submits `transfer_in`
- **THEN** the request is rejected with `INVALID_TRANSITION`

#### Scenario: transfer_out from in_transit rejected

- **WHEN** an AppUser with `status = in_transit` submits `transfer_out`
- **THEN** the request is rejected with `INVALID_TRANSITION`

#### Scenario: clock_in after a forgotten clock-out

- **WHEN** an AppUser's open shift expired at 07:00 and they submit `clock_in` with `occurred_at_client = 08:55`
- **THEN** the event is accepted without a preceding `clock_out`
- **AND** `current_shift_started_at` becomes 08:55

#### Scenario: Concurrent clock_in after expiry

- **WHEN** two `clock_in` requests for the same expired shift are processed concurrently
- **THEN** exactly one is recorded and the other is rejected

## ADDED Requirements

### Requirement: Open shifts expire at the attendance cutoff

While the Org's attendance feature is enabled, an open shift SHALL expire at the shift cutoff defined for the attendance sheet, computed from `current_shift_started_at`. Event submission SHALL evaluate expiry at the event's `occurred_at_client`; every other use SHALL evaluate it at the server's current time. An expired shift SHALL be reported as `off_duty` with `current_shift_started_at = null` by `GET /app/checkin/status` and the dashboard status board, SHALL NOT be counted by the Org settings state lock, and SHALL be treated as not on duty by force checkout. Expiry SHALL NOT create or modify any event. While a shift is open and unexpired, `GET /app/checkin/status` and event submission responses SHALL include `shift_expires_at`. A `clock_out` or transfer submitted after expiry SHALL still be recorded under the existing transition rules. When attendance is disabled, shifts SHALL never expire and `shift_expires_at` SHALL be absent.

#### Scenario: Status after the cutoff

- **WHEN** an AppUser clocked in on Monday at 09:00, the cutoff is Tuesday 07:00, and they fetch their status at Tuesday 07:00
- **THEN** the status is `off_duty`
- **AND** no `clock_out` event exists

#### Scenario: Offline clock-in submitted late

- **WHEN** a `clock_in` with `occurred_at_client` after the cutoff is synced hours later
- **THEN** it is accepted

#### Scenario: Offline clock-in before the cutoff

- **WHEN** a `clock_in` with `occurred_at_client` before the cutoff of an open shift is synced after that cutoff
- **THEN** it is rejected with `INVALID_TRANSITION`

#### Scenario: Older app sends a clock-out after expiry

- **WHEN** an app that still shows `[下班]` submits `clock_out` after the cutoff
- **THEN** the event is recorded and the status becomes `off_duty`
- **AND** the attendance sheet still marks the earlier day `missing_clock_out`

#### Scenario: Expired shift does not lock settings

- **WHEN** the only AppUser with an open shift has passed the cutoff and an admin changes `transfer_enabled`
- **THEN** the update succeeds

#### Scenario: Attendance disabled

- **WHEN** an AppUser in an Org with attendance disabled forgets to clock out for two days
- **THEN** their status remains on shift and `clock_in` is rejected, as before
