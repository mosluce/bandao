## ADDED Requirements

### Requirement: Home returns to clock-in when the open shift expires

When the server-confirmed status carries `shift_expires_at`, the app SHALL treat that shift as `off_duty` from that instant onward when deriving the effective status, without requiring connectivity. While the home screen is visible the change SHALL occur without user action. A queued event SHALL be replayed against the status as of its own `occurred_at_client`. When `shift_expires_at` is absent, the effective status SHALL be derived as before. Location tracking SHALL stop when the effective status becomes `off_duty` through expiry.

#### Scenario: Next morning while offline
- **WHEN** the AppUser forgot to clock out, `shift_expires_at` has passed, and the device is offline
- **THEN** the home screen shows `[上班]`
- **AND** tapping it enqueues a `clock_in` and shows the on-site buttons

#### Scenario: Expiry while the screen is open
- **WHEN** the home screen is visible as `shift_expires_at` passes
- **THEN** the buttons change to `[上班]` without a refresh

#### Scenario: Clock-out queued before expiry
- **WHEN** a `clock_out` was enqueued before `shift_expires_at` and has not been sent
- **THEN** the effective status is `off_duty` because of that clock-out

#### Scenario: Older server
- **WHEN** the status response has no `shift_expires_at`
- **THEN** the buttons behave as they did before this change

### Requirement: App presents punch anomalies and correction requests

When the Org's attendance feature is enabled, the app SHALL show an entry on the home screen to a punch-anomaly page, with the number of anomalies in the current and previous calendar months that have no pending request. The page SHALL list those anomalies and the AppUser's 50 most recent requests with their status. Selecting an anomaly SHALL open a request form prefilled with the recorded clock-in; the page SHALL also allow choosing another date within the permitted range. The form SHALL show the shifts recorded on that date, require a reason, and state that the request needs approval. Submission SHALL require connectivity and SHALL NOT use the punch queue. The entry SHALL be hidden when the feature is disabled or its state is unknown.

#### Scenario: Request from an anomaly
- **WHEN** the AppUser selects a `missing_clock_out` day, enters `18:00` and a reason, and submits
- **THEN** the request is listed as `待簽核`

#### Scenario: Submission fails
- **WHEN** the submission fails because the device is offline
- **THEN** an error is shown and the entered values are kept

#### Scenario: Rejected request
- **WHEN** an admin rejects a request with a note
- **THEN** the page shows `已駁回` and the note after refreshing
- **AND** the AppUser can submit a new request for that date

#### Scenario: Feature disabled
- **WHEN** the Org has attendance disabled
- **THEN** the home screen shows no punch-anomaly entry
