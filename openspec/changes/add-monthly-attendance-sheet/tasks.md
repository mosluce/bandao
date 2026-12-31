## 1. Data model (api)

- [x] 1.1 Add `Org::attendance_enabled()` (default `false`), `attendance_enabled` on `PATCH /orgs/me/settings`, and the effective value in the settings and Org DTOs; keep it outside the on-duty state lock
- [x] 1.2 Add optional `attendance_from` / `attendance_until` to `AppUser`, tolerant of existing documents
- [x] 1.3 Add `WorkSchedule` versions and `db/work_schedules.rs`, with a unique index on `(org_id, app_user_id, effective_from)`
- [x] 1.4 Add `OrgCalendarDay` and `db/org_calendar_days.rs`, with a unique index on `(org_id, date)`
- [x] 1.5 Add `ATTENDANCE_DISABLED` (403) to `ApiError`

## 2. Attendance calculation (api)

- [x] 2.1 Add `chrono-tz`; implement local date boundaries and local-time-to-UTC conversion, including DST gaps and overlaps; unresolvable names return `INVALID_TIMEZONE`
- [x] 2.2 Create `services/attendance.rs` as pure functions over events, schedules, calendar, and current time
- [x] 2.3 Implement shift pairing and a reusable shift-cutoff function (next day's start minus `early_clock_in_minutes`, 16-hour fallback); unit-test month-end crossing, weekend, post-midnight overtime, missing schedule, next-morning clock-out, in-progress, consecutive clock-ins, and orphan clock-outs
- [x] 2.4 Implement schedule resolution and day classification; unit-test version boundaries, overrides, ended overrides, calendar entries, and attendance periods
- [x] 2.5 Implement worked time, outside-schedule time, lateness (both `late_count_from` modes), early leave, no-record, and forced checkout; unit-test every scenario in the spec
- [x] 2.6 Implement monthly totals

## 3. Endpoints (api)

- [x] 3.1 Add a shared guard for admin role and enabled feature
- [x] 3.2 Add schedule list, upsert, and delete endpoints with validation
- [x] 3.3 Add calendar list, upsert, and delete endpoints
- [x] 3.4 Add `GET /attendance/users` and `PATCH /attendance/users/{id}` for the attendance period
- [x] 3.5 Add `GET /attendance/sheet`, reusing the Org range event query extended 48 hours past month end
- [x] 3.6 Add `GET /attendance/sheet/export` with summary and detail worksheets
- [x] 3.7 Integration tests against real MongoDB for every endpoint: success, member rejection, disabled feature, cross-Org isolation, and validation
- [x] 3.8 Integration tests for sheet and export consistency, late-arriving events, disabled AppUsers, and formula-like names

## 4. admin-web

- [x] 4.1 Add API types and `composables/useAttendance.ts`
- [x] 4.2 Build `/settings/attendance`: toggle, Org schedule, AppUser overrides, calendar, and attendance periods; note that changing the Org timezone reinterprets past months
- [x] 4.3 Build `/attendance`: month selector, totals, daily details, export, disabled and first-use states, leave notice, and sharing reminder
- [x] 4.4 Update navigation for role and feature state
- [x] 4.5 Add tests for page states, redirects, and navigation visibility

## 5. Verification

- [x] 5.1 Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`
- [x] 5.2 Run admin-web `pnpm typecheck`, `pnpm test`, and `pnpm build`
- [ ] 5.3 Review whether `/privacy` needs to mention attendance summaries; update it if so
- [x] 5.4 Browser smoke on wide and narrow viewports: enable, configure, view a month, and export
- [ ] 5.5 Compare one real month against a manually prepared sheet with the user
