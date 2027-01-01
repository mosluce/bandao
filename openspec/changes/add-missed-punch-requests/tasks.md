## 1. Shift expiry (api)

- [x] 1.1 Expose the cutoff for one AppUser's open shift from `services/attendance.rs`, and add an effective-status helper that takes the reference time
- [x] 1.2 Accept `clock_in` on an expired shift in `submit_event`, evaluated at `occurred_at_client`, resetting `current_shift_started_at`
- [x] 1.3 Make `update_to` conditional on `last_event_id` as well as status; update every caller, including force checkout and drift repair
- [x] 1.4 Report effective status and `shift_expires_at` from the app status and submission responses
- [x] 1.5 Apply effective status to the dashboard board, force checkout, and the settings state lock
- [x] 1.6 Integration tests for every `checkin-events` scenario, including concurrent clock-ins and attendance disabled

## 2. Corrections (api)

- [x] 2.1 Add `PunchCorrection` and `db/punch_corrections.rs`, with a partial unique index on `(org_id, app_user_id, date)` for `pending`, and indexes for status listing and month lookup
- [x] 2.2 Add `CORRECTION_CONFLICT` (409) to `ApiError`
- [x] 2.3 Apply approved corrections after pairing in `services/attendance.rs`, with `corrected` and `correction_conflict`; unit-test replacement, addition, overlap, forced clock-out, and DST days
- [x] 2.4 Add `GET /app/attendance/days` and the AppUser create, list, and withdraw endpoints
- [x] 2.5 Add the admin list, count, approve, reject, and revoke endpoints with conditional status updates
- [x] 2.6 Add corrected, conflict, and pending data to the sheet endpoint and xlsx export
- [x] 2.7 Integration tests against real MongoDB for every `punch-correction` scenario, including cross-Org isolation, member rejection, and concurrent decisions

## 3. admin-web

- [x] 3.1 Add types and a composable for corrections
- [x] 3.2 Build `/attendance/corrections` with pending and decided views, approve, reject, and confirmed revoke
- [x] 3.3 Mark corrected and conflicting days on `/attendance`, with the pending count and link
- [x] 3.4 Add the navigation child and pending badge
- [x] 3.5 Update `/privacy` to cover correction requests and reasons
- [x] 3.6 Add tests for page states, redirects, decisions, and navigation

## 4. App

- [x] 4.1 Parse `shift_expires_at` and the attendance flag, tolerating their absence
- [x] 4.2 Apply expiry in `reduceEffectiveStatus` with an explicit reference time; re-evaluate on a timer and on resume, and stop location tracking on expiry
- [x] 4.3 Add the attendance repository and state for days and corrections
- [x] 4.4 Build the anomaly page and request form, with the home entry and count
- [x] 4.5 Unit and widget tests for every `app-checkin` scenario
- [x] 4.6 Bump the app version and build number

## 5. Verification

- [x] 5.1 Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`
- [x] 5.2 Run admin-web `pnpm typecheck`, `pnpm test`, and `pnpm build`
- [x] 5.3 Run `flutter analyze` and `flutter test`
- [x] 5.4 Browser smoke on wide and narrow viewports: approve, reject, revoke, and check the sheet and export
- [ ] 5.5 Device smoke with the user on iOS and Android: forgotten clock-out, next-day clock-in online and offline, and a full request cycle
- [x] 5.6 Confirm the currently released app still punches normally against the new api
