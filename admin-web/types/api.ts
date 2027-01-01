// Mirrors Rust DTOs in api/src/handlers/. OpenAPI codegen → ROADMAP.

export type Role = 'admin' | 'member'

export interface UserDto {
  id: string
  email: string
}

export type OrgAuthSource = 'internal' | 'external_db'

/** Password-free view of an Org's external-auth config (mirrors the server;
 * the connection password is never sent to the client). */
export type EncryptMode = 'off' | 'optional' | 'required'

/** A column plus its MSSQL base type name (e.g. `nvarchar`). */
export interface ColumnRef {
  name: string
  data_type: string
}

export type FilterOp =
  | 'eq' | 'ne' | 'gt' | 'gte' | 'lt' | 'lte'
  | 'contains' | 'starts_with' | 'in' | 'is_null' | 'is_not_null'

/** `values`: none for the null checks, one or more for `in`, otherwise one. */
export interface QueryFilter {
  column: ColumnRef
  op: FilterOp
  values: string[]
}

/** Point-and-click selection the server generates the login/sync SQL from. */
export interface QueryBuilder {
  schema: string
  table: string
  account: ColumnRef
  password: ColumnRef
  key: ColumnRef
  display: ColumnRef
  password_case_sensitive: boolean
  filters: QueryFilter[]
}

export interface ExternalAuthSummaryDto {
  driver: string
  host: string
  port: number
  database: string
  username: string
  query: string
  key_col: string
  display_col: string
  password_set: boolean
  encrypt: EncryptMode
  trust_server_certificate: boolean
  /** Unparameterized "list everyone" query for manual sync. Absent → sync unavailable. */
  list_query?: string
  /** Absent when the queries were written by hand. */
  query_builder?: QueryBuilder
}

export interface OrgDto {
  id: string
  name: string
  code: string
  owner_id: string
  timezone: string
  checkin: { transfer_enabled: boolean, location_tracking_enabled: boolean }
  attendance: { enabled: boolean }
  auth_source: OrgAuthSource
  external_auth?: ExternalAuthSummaryDto
  slug?: string
  slug_changed_at?: string
}

/** Connection settings as submitted by an admin. `password` is write-only: omit
 * it to keep the stored one, which only works while host, port, and username
 * are unchanged. */
export interface ExternalConnectionInput {
  driver: string
  host: string
  port: number
  database: string
  username: string
  password?: string
  encrypt: EncryptMode
  trust_server_certificate: boolean
}

/** Either `query_builder`, or hand-written `query` / `key_col` / `display_col`. */
export interface ExternalAuthInput extends ExternalConnectionInput {
  query?: string
  key_col?: string
  display_col?: string
  /** Unparameterized "list everyone" query for manual sync. Omit to leave sync unavailable. */
  list_query?: string
  query_builder?: QueryBuilder
}

/** A connection problem is reported as `connected: false` + `error`. */
export interface ExternalStructureResponse<T> {
  connected: boolean
  items: T[]
  truncated: boolean
  error?: string
}

export interface ExternalTableDto {
  schema: string
  name: string
  kind: 'table' | 'view'
}

export interface ExternalColumnDto extends ColumnRef {
  nullable: boolean
  /** Usable as the account, password, key, or display column. */
  identity: boolean
  /** Usable in a filter condition. */
  filterable: boolean
}

export interface PreviewQueryResponse {
  query: string
  list_query: string
  key_col: string
  display_col: string
}

export interface ConfigureExternalAuthRequest {
  auth_source: OrgAuthSource
  external_auth?: ExternalAuthInput
}

export interface TestLoginRequest {
  external_auth: ExternalAuthInput
  test_account: string
  test_password: string
}

export interface TestLoginResponse {
  connected: boolean
  matched: boolean
  external_key?: string
  display_name?: string
  error?: string
}

export interface SyncSkippedRow {
  row_index: number
  reason: string
}

export interface SyncExternalUsersResponse {
  total_rows: number
  created: number
  updated: number
  skipped: SyncSkippedRow[]
}

export interface MembershipDto {
  org: OrgDto
  role: Role
}

export interface AuthResponse {
  user: UserDto
  memberships: MembershipDto[]
  /** `null` when the user has no memberships or no current org selected. */
  current_org: OrgDto | null
  /** Role within `current_org`. `null` whenever `current_org` is `null`. */
  role: Role | null
}

export type RemovalKind = 'kicked' | 'left'

export interface CooldownDto {
  email: string
  removed_at: string | null
  cooldown_until: string | null
  removal_kind: RemovalKind
}

export interface SetSlugRequest {
  slug: string
}

export interface SetSlugResponse {
  slug: string
}

export interface DashboardUserDto {
  id: string
  email: string
  role: Role
  is_locked: boolean
}

export type RegisterRequest =
  | { mode: 'create'; email: string; password: string; org_name: string }
  | { mode: 'join'; email: string; password: string; org_code: string }

export interface LoginRequest {
  email: string
  password: string
}

export interface ForgotPasswordRequest {
  email: string
}

export interface ResetPasswordRequest {
  token: string
  new_password: string
}

export interface CreateOrgRequest {
  org_name: string
}

export interface JoinOrgRequest {
  org_code: string
}

export interface SwitchOrgRequest {
  org_id: string
}

export interface TransferOwnerRequest {
  new_owner_user_id: string
  current_password: string
}

export interface UpdateRoleRequest {
  role: Role
}

// --- AppUser ---

export type AppUserStatus = 'active' | 'disabled'

export type AppUserAuthSource = 'internal' | 'external'

export interface AppUserDto {
  id: string
  auth_source: AppUserAuthSource
  /** Present for internal users. */
  username?: string
  /** Present for external shadow users. */
  external_key?: string
  display_name: string
  status: AppUserStatus
  needs_password_change: boolean
  is_locked: boolean
  last_login_at?: string
  created_at: string
}

export interface CreateAppUserRequest {
  username: string
  display_name: string
}

export interface UpdateAppUserRequest {
  display_name?: string
  status?: AppUserStatus
}

export interface CreateAppUserResponse {
  user: AppUserDto
  initial_password: string
}

export type PasswordResetResponse = CreateAppUserResponse

// --- Checkin events ---

export type CheckinEventType = 'clock_in' | 'clock_out' | 'transfer_out' | 'transfer_in'
export type AppUserCheckinStatus = 'off_duty' | 'on_site' | 'in_transit'
export type EventSource = 'app' | 'admin_force' | 'legacy_backfill'
export type EventInitiatorKind = 'app_user' | 'dashboard_user'

export interface GeoPoint {
  lat: number
  lng: number
}

export interface EventLocation {
  coordinates: GeoPoint
  accuracy_meters?: number
  region_name?: string
  manual_label?: string
}

export interface CheckinEventDto {
  id: string
  app_user_id: string
  event_type: CheckinEventType
  occurred_at_client: string
  occurred_at_server: string
  source: EventSource
  initiated_by_kind: EventInitiatorKind
  initiated_by_id: string
  location: EventLocation
  reason?: string
  has_skew_warning: boolean
}

export interface BoardAppUserDto {
  id: string
  username: string
  display_name: string
}

export interface CheckinUserBoardRowDto {
  user: BoardAppUserDto
  status: AppUserCheckinStatus
  current_shift_started_at?: string
  last_event?: CheckinEventDto
  has_skew_warning: boolean
}

export interface ForceCheckoutRequest {
  reason?: string
}

export interface UpdateOrgSettingsRequest {
  transfer_enabled?: boolean
  location_tracking_enabled?: boolean
  attendance_enabled?: boolean
  timezone?: string
}

export interface OrgCheckinSettings {
  transfer_enabled: boolean
  location_tracking_enabled: boolean
}

export interface OrgSettingsDto {
  timezone: string
  checkin: OrgCheckinSettings
  attendance: { enabled: boolean }
}

export type LateCountFrom = 'start' | 'grace_end'

export interface FixedSchedule {
  /** ISO weekdays, Monday = 1. */
  weekdays: number[]
  /** `HH:MM`, as are the other times. */
  start: string
  end: string
  break_start: string | null
  break_end: string | null
  late_grace_minutes: number
  late_count_from: LateCountFrom
  early_clock_in_minutes: number
}

export interface ScheduleVersionDto {
  id: string
  /** Null = Org default. */
  app_user_id: string | null
  effective_from: string
  /** Null = the AppUser returns to the Org default. */
  schedule: FixedSchedule | null
}

export interface UpsertScheduleRequest {
  app_user_id?: string
  effective_from: string
  schedule: FixedSchedule | null
}

export type CalendarDayKind = 'day_off' | 'workday'

export interface CalendarDayDto {
  date: string
  kind: CalendarDayKind
  name: string | null
}

export interface AttendanceUserDto {
  id: string
  display_name: string
  username?: string
  external_key?: string
  status: 'active' | 'disabled'
  attendance_from: string | null
  attendance_until: string | null
}

export interface AttendancePeriod {
  attendance_from: string | null
  attendance_until: string | null
}

export type AttendanceDayKind = 'workday' | 'day_off' | 'no_schedule' | 'not_tracked'

export interface AttendanceDayDto {
  date: string
  kind: AttendanceDayKind
  calendar_name?: string
  first_clock_in?: string
  last_clock_out?: string
  scheduled_minutes: number
  worked_minutes: number
  outside_schedule_minutes: number
  late_minutes: number
  early_leave_minutes: number
  missing_clock_outs: number
  no_record: boolean
  forced_clock_out: boolean
  in_progress: boolean
  pending: boolean
  corrected: boolean
  /** An approved correction was left out because it overlaps other punches. */
  correction_conflict: boolean
}

export interface AttendanceTotalsDto {
  scheduled_days: number
  scheduled_minutes: number
  attended_days: number
  worked_minutes: number
  outside_schedule_minutes: number
  late_count: number
  late_minutes: number
  early_leave_count: number
  early_leave_minutes: number
  missing_clock_outs: number
  no_record_days: number
}

export interface AttendanceRowDto {
  user: AttendanceUserDto
  totals: AttendanceTotalsDto
  pending_corrections: number
  days: AttendanceDayDto[]
}

export type PunchCorrectionStatus = 'pending' | 'approved' | 'rejected' | 'withdrawn' | 'revoked'

/** Times are Org-local with offset. */
export interface PunchCorrectionDto {
  id: string
  date: string
  target_event_id: string | null
  recorded_clock_in: string | null
  recorded_clock_out: string | null
  clock_in: string
  clock_out: string
  reason: string
  status: PunchCorrectionStatus
  created_at: string
  decided_at: string | null
  decision_note: string | null
  revoked_at: string | null
  user: { id: string, display_name: string, account: string }
  decided_by: string | null
  revoked_by: string | null
}

export interface AttendanceSheetDto {
  month: string
  timezone: string
  generated_at: string
  has_org_schedule: boolean
  rows: AttendanceRowDto[]
}

export interface LocationPingDto {
  id: string
  app_user_id: string
  lat: number
  lng: number
  accuracy_meters?: number
  occurred_at_client: string
  occurred_at_server: string
}

export interface LocationListParams {
  before?: string
  limit?: number
  from?: string
  to?: string
}

export type JoinRequestStatus = 'pending' | 'approved' | 'rejected' | 'cancelled'

export interface JoinRequestDto {
  id: string
  org: { id: string, name: string, code: string }
  status: JoinRequestStatus
  application_message?: string
  rejection_reason?: string
  requested_at: string
  decided_at?: string
}

export interface OrgPendingJoinRequestDto {
  id: string
  user_id: string
  email: string
  status: JoinRequestStatus
  application_message?: string
  rejection_reason?: string
  requested_at: string
  decided_at?: string
}

// --- Org API tokens ---

/** Known, closed set of capabilities an API token can be scoped to — mirrors
 * the server's `ApiTokenScope` enum. Not free text: the create-token form
 * renders this list as checkboxes. */
export type ApiTokenScope = 'checkin:read'

export const API_TOKEN_SCOPES: { value: ApiTokenScope, label: string }[] = [
  { value: 'checkin:read', label: '打卡紀錄唯讀匯出（震旦雲等外部系統排程呼叫用）' },
]

export type ApiTokenStatus = 'active' | 'disabled'

export interface ApiTokenDto {
  id: string
  name: string
  scopes: ApiTokenScope[]
  status: ApiTokenStatus
  token_prefix: string
  created_at: string
  last_used_at?: string
  rotated_at?: string
}

export interface CreateApiTokenRequest {
  name: string
  scopes: ApiTokenScope[]
}

export interface UpdateApiTokenStatusRequest {
  status: ApiTokenStatus
}

/** Creation/rotation response — `secret` is the plaintext token, present
 * exactly once. No other endpoint ever returns it again. */
export interface ApiTokenSecretResponse {
  token: ApiTokenDto
  secret: string
}

export interface SubmitJoinRequestRequest {
  org_code: string
  application_message?: string
}

export interface RejectJoinRequestRequest {
  rejection_reason?: string
}

export interface ApiErrorBody {
  error: {
    code: string
    message: string
    retry_after?: string
  }
}

export class ApiError extends Error {
  readonly status: number
  readonly code: string
  readonly retryAfter: string | null

  constructor(status: number, code: string, message: string, retryAfter: string | null = null) {
    super(message)
    this.status = status
    this.code = code
    this.retryAfter = retryAfter
    this.name = 'ApiError'
  }
}
