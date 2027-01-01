//! `/attendance/*` — fixed work schedules, Org calendar, attendance periods,
//! and the monthly sheet. Admin-only and gated on the Org's attendance
//! toggle. See `openspec/specs/{work-schedule,attendance-sheet}/spec.md`.

use std::collections::HashMap;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::Response;
use bson::DateTime;
use bson::oid::ObjectId;
use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use rust_xlsxwriter::{Format, FormatBorder, Workbook, XlsxError};
use serde::{Deserialize, Deserializer, Serialize};

use crate::auth::extractor::{RequireActiveOrg, RequireAdmin};
use crate::domain::{
    AppUser, AppUserStatus, CalendarDayKind, CheckinEvent, FixedSchedule, HourMinute,
    LateCountFrom, Org, OrgCalendarDay, PunchCorrection, PunchCorrectionStatus,
    WorkScheduleVersion,
};
use crate::error::{ApiError, ApiResult};
use crate::services::attendance::{
    self, AttendanceDay, AttendanceTotals, DayKind, LOOKAHEAD_HOURS, Month, MonthContext,
};
use crate::state::AppState;

const LATE_GRACE_MAX: u16 = 60;
const EARLY_CLOCK_IN_MAX: u16 = 240;
const EARLY_CLOCK_IN_DEFAULT: u16 = 120;
const CALENDAR_NAME_MAX: usize = 60;

pub(crate) fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::Validation(message.into())
}

pub(crate) fn parse_date(raw: &str) -> ApiResult<NaiveDate> {
    // Stored dates are compared as strings, so only the zero-padded four-digit
    // form may get through; chrono alone also accepts looser spellings.
    raw.parse::<NaiveDate>()
        .ok()
        .filter(|date| (1970..=9999).contains(&date.year()) && date.to_string() == raw)
        .ok_or_else(|| invalid(format!("invalid date '{raw}', expected YYYY-MM-DD")))
}

/// Load the caller's Org, refusing while attendance is switched off.
pub(crate) async fn enabled_org(state: &AppState, active: &RequireActiveOrg) -> ApiResult<Org> {
    enabled_org_by_id(state, active.org_id).await
}

pub(crate) async fn enabled_org_by_id(state: &AppState, org_id: ObjectId) -> ApiResult<Org> {
    let org = state
        .db
        .orgs
        .find_by_id(org_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if !org.attendance_enabled() {
        return Err(ApiError::AttendanceDisabled);
    }
    Ok(org)
}

async fn app_user_in_org(state: &AppState, org_id: ObjectId, id: &str) -> ApiResult<AppUser> {
    let id = ObjectId::parse_str(id).map_err(|_| ApiError::NotFound)?;
    state
        .db
        .app_users
        .find_by_id(id)
        .await?
        .filter(|user| user.org_id == org_id)
        .ok_or(ApiError::NotFound)
}

// --- Schedules ---

#[derive(Debug, Deserialize)]
pub struct ScheduleInput {
    pub weekdays: Vec<u8>,
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub break_start: Option<String>,
    #[serde(default)]
    pub break_end: Option<String>,
    #[serde(default)]
    pub late_grace_minutes: u16,
    #[serde(default)]
    pub late_count_from: LateCountFrom,
    #[serde(default = "default_early_clock_in")]
    pub early_clock_in_minutes: u16,
}

fn default_early_clock_in() -> u16 {
    EARLY_CLOCK_IN_DEFAULT
}

impl ScheduleInput {
    fn validate(self) -> ApiResult<FixedSchedule> {
        let time = |raw: &str| raw.parse::<HourMinute>().map_err(invalid);

        let mut weekdays = self.weekdays;
        weekdays.sort_unstable();
        weekdays.dedup();
        if weekdays.is_empty() || weekdays.iter().any(|d| !(1..=7).contains(d)) {
            return Err(invalid("weekdays must contain values from 1 to 7"));
        }
        let (start, end) = (time(&self.start)?, time(&self.end)?);
        if end <= start {
            return Err(invalid("end must be later than start"));
        }
        let rest = match (self.break_start.as_deref(), self.break_end.as_deref()) {
            (None, None) => None,
            (Some(from), Some(to)) => Some((time(from)?, time(to)?)),
            _ => return Err(invalid("break_start and break_end must be set together")),
        };
        if let Some((from, to)) = rest {
            if to <= from || from < start || to > end {
                return Err(invalid("break must be a period within working hours"));
            }
            if from == start && to == end {
                return Err(invalid("break must leave working time"));
            }
        }
        if self.late_grace_minutes > LATE_GRACE_MAX {
            return Err(invalid(format!(
                "late_grace_minutes must be <= {LATE_GRACE_MAX}"
            )));
        }
        if self.early_clock_in_minutes > EARLY_CLOCK_IN_MAX {
            return Err(invalid(format!(
                "early_clock_in_minutes must be <= {EARLY_CLOCK_IN_MAX}"
            )));
        }
        Ok(FixedSchedule {
            weekdays,
            start,
            end,
            break_start: rest.map(|r| r.0),
            break_end: rest.map(|r| r.1),
            late_grace_minutes: self.late_grace_minutes,
            late_count_from: self.late_count_from,
            early_clock_in_minutes: self.early_clock_in_minutes,
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct UpsertScheduleRequest {
    /// Absent targets the Org default.
    #[serde(default)]
    pub app_user_id: Option<String>,
    pub effective_from: String,
    /// Absent returns an AppUser to the Org default.
    #[serde(default)]
    pub schedule: Option<ScheduleInput>,
}

#[derive(Debug, Serialize)]
pub struct ScheduleVersionDto {
    pub id: String,
    pub app_user_id: Option<String>,
    pub effective_from: NaiveDate,
    pub schedule: Option<FixedSchedule>,
}

impl From<WorkScheduleVersion> for ScheduleVersionDto {
    fn from(v: WorkScheduleVersion) -> Self {
        Self {
            id: v.id.to_hex(),
            app_user_id: v.app_user_id.map(|id| id.to_hex()),
            effective_from: v.effective_from,
            schedule: v.schedule,
        }
    }
}

/// `GET /attendance/schedules` — every version, oldest effective date first.
pub async fn list_schedules(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
) -> ApiResult<Json<Vec<ScheduleVersionDto>>> {
    let org = enabled_org(&state, &active).await?;
    let versions = state.db.work_schedules.list_by_org(org.id).await?;
    Ok(Json(versions.into_iter().map(Into::into).collect()))
}

/// `PUT /attendance/schedules` — create or replace the version identified by
/// target and effective date.
pub async fn upsert_schedule(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<UpsertScheduleRequest>,
) -> ApiResult<Json<ScheduleVersionDto>> {
    let org = enabled_org(&state, &active).await?;
    let effective_from = parse_date(&req.effective_from)?;
    let app_user_id = match req.app_user_id.as_deref() {
        Some(id) => Some(app_user_in_org(&state, org.id, id).await?.id),
        None => None,
    };
    let schedule = req.schedule.map(ScheduleInput::validate).transpose()?;
    if app_user_id.is_none() && schedule.is_none() {
        return Err(invalid("schedule is required for the org default"));
    }
    let version = state
        .db
        .work_schedules
        .upsert(org.id, app_user_id, effective_from, schedule.as_ref())
        .await?;
    Ok(Json(version.into()))
}

/// `DELETE /attendance/schedules/:id`
pub async fn delete_schedule(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let org = enabled_org(&state, &active).await?;
    let id = ObjectId::parse_str(&id).map_err(|_| ApiError::NotFound)?;
    match state.db.work_schedules.delete(id, org.id).await? {
        0 => Err(ApiError::NotFound),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

// --- Calendar ---

#[derive(Debug, Deserialize)]
pub struct CalendarQuery {
    pub year: String,
}

#[derive(Debug, Deserialize)]
pub struct UpsertCalendarDayRequest {
    pub kind: CalendarDayKind,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CalendarDayDto {
    pub date: NaiveDate,
    pub kind: CalendarDayKind,
    pub name: Option<String>,
}

impl From<OrgCalendarDay> for CalendarDayDto {
    fn from(day: OrgCalendarDay) -> Self {
        Self {
            date: day.date,
            kind: day.kind,
            name: day.name,
        }
    }
}

/// `GET /attendance/calendar?year=YYYY`
pub async fn list_calendar(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Query(q): Query<CalendarQuery>,
) -> ApiResult<Json<Vec<CalendarDayDto>>> {
    let org = enabled_org(&state, &active).await?;
    let from = parse_date(&format!("{}-01-01", q.year))?;
    let to = parse_date(&format!("{}-12-31", q.year))?;
    let days = state
        .db
        .org_calendar_days
        .list_in_range(org.id, from, to)
        .await?;
    Ok(Json(days.into_iter().map(Into::into).collect()))
}

/// `PUT /attendance/calendar/:date`
pub async fn upsert_calendar_day(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(date): Path<String>,
    Json(req): Json<UpsertCalendarDayRequest>,
) -> ApiResult<Json<CalendarDayDto>> {
    let org = enabled_org(&state, &active).await?;
    let date = parse_date(&date)?;
    let name = req.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
    if name.is_some_and(|n| n.chars().count() > CALENDAR_NAME_MAX) {
        return Err(invalid(format!(
            "name length must be <= {CALENDAR_NAME_MAX}"
        )));
    }
    let day = state
        .db
        .org_calendar_days
        .upsert(org.id, date, req.kind, name)
        .await?;
    Ok(Json(day.into()))
}

/// `DELETE /attendance/calendar/:date`
pub async fn delete_calendar_day(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(date): Path<String>,
) -> ApiResult<StatusCode> {
    let org = enabled_org(&state, &active).await?;
    let date = parse_date(&date)?;
    match state.db.org_calendar_days.delete(org.id, date).await? {
        0 => Err(ApiError::NotFound),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

// --- Attendance periods ---

#[derive(Debug, Serialize)]
pub struct AttendanceUserDto {
    pub id: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_key: Option<String>,
    pub status: AppUserStatus,
    pub attendance_from: Option<NaiveDate>,
    pub attendance_until: Option<NaiveDate>,
}

impl From<&AppUser> for AttendanceUserDto {
    fn from(user: &AppUser) -> Self {
        Self {
            id: user.id.to_hex(),
            display_name: user.display_name.clone(),
            username: user.username.clone(),
            external_key: user.external_key.clone(),
            status: user.status,
            attendance_from: user.attendance_from,
            attendance_until: user.attendance_until,
        }
    }
}

/// Outer `None` = field absent (leave as is); inner `None` = explicit null
/// (clear it).
fn present<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize)]
pub struct UpdateAttendanceUserRequest {
    #[serde(default, deserialize_with = "present")]
    pub attendance_from: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    pub attendance_until: Option<Option<String>>,
}

fn sort_users(users: &mut [AppUser]) {
    users.sort_by(|a, b| (&a.display_name, a.id).cmp(&(&b.display_name, b.id)));
}

/// `GET /attendance/users`
pub async fn list_users(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
) -> ApiResult<Json<Vec<AttendanceUserDto>>> {
    let org = enabled_org(&state, &active).await?;
    let mut users = state.db.app_users.list_by_org(org.id).await?;
    sort_users(&mut users);
    Ok(Json(users.iter().map(Into::into).collect()))
}

/// `PATCH /attendance/users/:id` — separate from `/app-users/:id` because
/// identity edits are blocked for Orgs using external authentication.
pub async fn update_user(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(id): Path<String>,
    Json(req): Json<UpdateAttendanceUserRequest>,
) -> ApiResult<Json<AttendanceUserDto>> {
    let org = enabled_org(&state, &active).await?;
    let user = app_user_in_org(&state, org.id, &id).await?;
    let merge = |change: Option<Option<String>>, current: Option<NaiveDate>| match change {
        None => Ok(current),
        Some(raw) => raw.as_deref().map(parse_date).transpose(),
    };
    let from = merge(req.attendance_from, user.attendance_from)?;
    let until = merge(req.attendance_until, user.attendance_until)?;
    if let (Some(from), Some(until)) = (from, until)
        && until < from
    {
        return Err(invalid(
            "attendance_until must not be earlier than attendance_from",
        ));
    }
    let updated = state
        .db
        .app_users
        .update_attendance_period(user.id, from, until)
        .await?;
    Ok(Json((&updated).into()))
}

// --- Monthly sheet ---

#[derive(Debug, Deserialize)]
pub struct SheetQuery {
    pub month: String,
}

#[derive(Debug, Serialize)]
pub struct SheetRowDto {
    pub user: AttendanceUserDto,
    pub totals: AttendanceTotals,
    /// Correction requests for the month still awaiting a decision.
    pub pending_corrections: u32,
    pub days: Vec<AttendanceDay>,
}

#[derive(Debug, Serialize)]
pub struct SheetDto {
    pub month: String,
    pub timezone: String,
    pub generated_at: String,
    /// Whether any Org default exists, so the UI can prompt for first setup.
    pub has_org_schedule: bool,
    pub rows: Vec<SheetRowDto>,
}

pub(crate) fn org_tz(org: &Org) -> ApiResult<Tz> {
    org.timezone.parse().map_err(|_| ApiError::InvalidTimezone)
}

async fn load_sheet(state: &AppState, org: &Org, raw_month: &str) -> ApiResult<SheetDto> {
    let month = Month::parse(raw_month).ok_or_else(|| invalid("month must be YYYY-MM"))?;
    let tz = org_tz(org)?;
    let now = DateTime::now();

    let range_start = attendance::local_midnight(tz, month.first);
    let month_end = attendance::local_midnight(tz, month.last + chrono::Days::new(1));
    let range_end =
        DateTime::from_millis(month_end.timestamp_millis() + LOOKAHEAD_HOURS * 3_600_000);

    let mut users = state.db.app_users.list_by_org(org.id).await?;
    sort_users(&mut users);
    let versions = state.db.work_schedules.list_by_org(org.id).await?;
    let calendar: HashMap<NaiveDate, OrgCalendarDay> = state
        .db
        .org_calendar_days
        .list_in_range(org.id, month.first, month.last)
        .await?
        .into_iter()
        .map(|day| (day.date, day))
        .collect();
    let events = state
        .db
        .checkin_events
        .list_by_org_in_range_for_export(org.id, range_start, range_end)
        .await?;
    let mut events_by_user: HashMap<ObjectId, Vec<&CheckinEvent>> = HashMap::new();
    for event in &events {
        events_by_user
            .entry(event.app_user_id)
            .or_default()
            .push(event);
    }

    // Same reach as the events: a shift just past month end can still clash
    // with one from the last day.
    let lookahead = month.last + chrono::Days::new(LOOKAHEAD_HOURS as u64 / 24);
    let corrections = state
        .db
        .punch_corrections
        .list_live_in_range(org.id, None, month.first, lookahead)
        .await?;
    let mut corrections_by_user: HashMap<ObjectId, Vec<&PunchCorrection>> = HashMap::new();
    for correction in &corrections {
        corrections_by_user
            .entry(correction.app_user_id)
            .or_default()
            .push(correction);
    }

    let ctx = MonthContext {
        month,
        tz,
        now,
        versions: &versions,
        calendar: &calendar,
    };
    let rows = users
        .iter()
        .filter_map(|user| {
            let events = events_by_user.get(&user.id).map_or(&[][..], Vec::as_slice);
            let corrections = corrections_by_user
                .get(&user.id)
                .map_or(&[][..], Vec::as_slice);
            let result = attendance::evaluate_month(&ctx, user, events, corrections);
            let pending = corrections
                .iter()
                .filter(|c| c.status == PunchCorrectionStatus::Pending && c.date <= month.last)
                .count();
            (user.status == AppUserStatus::Active || result.has_shifts()).then(|| SheetRowDto {
                user: user.into(),
                totals: result.totals,
                pending_corrections: pending as u32,
                days: result.days,
            })
        })
        .collect();

    Ok(SheetDto {
        month: raw_month.to_string(),
        timezone: org.timezone.clone(),
        generated_at: attendance::format_local(tz, now),
        has_org_schedule: versions.iter().any(|v| v.app_user_id.is_none()),
        rows,
    })
}

/// `GET /attendance/sheet?month=YYYY-MM`
pub async fn sheet(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Query(q): Query<SheetQuery>,
) -> ApiResult<Json<SheetDto>> {
    let org = enabled_org(&state, &active).await?;
    Ok(Json(load_sheet(&state, &org, &q.month).await?))
}

/// `GET /attendance/sheet/export?month=YYYY-MM`
pub async fn export_sheet(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Query(q): Query<SheetQuery>,
) -> ApiResult<Response> {
    let org = enabled_org(&state, &active).await?;
    let sheet = load_sheet(&state, &org, &q.month).await?;
    let bytes = build_xlsx(&sheet).map_err(|err| {
        tracing::error!(?err, "attendance xlsx build failed");
        ApiError::Internal
    })?;
    Response::builder()
        .status(StatusCode::OK)
        .header(
            CONTENT_TYPE,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        )
        .header(
            CONTENT_DISPOSITION,
            format!(
                "attachment; filename=\"bandao-attendance-{}.xlsx\"",
                sheet.month
            ),
        )
        .body(bytes.into())
        .map_err(|err| {
            tracing::error!(?err, "attendance xlsx response build failed");
            ApiError::Internal
        })
}

const SUMMARY_HEADERS: [&str; 14] = [
    "姓名",
    "帳號",
    "應出勤天數",
    "應出勤分鐘",
    "出勤天數",
    "實際工時分鐘",
    "班外時間分鐘",
    "遲到次數",
    "遲到分鐘",
    "早退次數",
    "早退分鐘",
    "缺下班卡",
    "無打卡紀錄天數",
    "待簽核補打卡",
];

const DETAIL_HEADERS: [&str; 12] = [
    "姓名",
    "帳號",
    "日期",
    "類型",
    "首次上班",
    "最後下班",
    "應出勤分鐘",
    "實際工時分鐘",
    "班外時間分鐘",
    "遲到分鐘",
    "早退分鐘",
    "備註",
];

fn account(user: &AttendanceUserDto) -> &str {
    user.username
        .as_deref()
        .or(user.external_key.as_deref())
        .unwrap_or_default()
}

fn kind_label(kind: DayKind) -> &'static str {
    match kind {
        DayKind::Workday => "工作日",
        DayKind::DayOff => "休假日",
        DayKind::NoSchedule => "未設定工時",
        DayKind::NotTracked => "不列入",
    }
}

fn day_notes(day: &AttendanceDay) -> String {
    let mut notes: Vec<&str> = day.calendar_name.as_deref().into_iter().collect();
    for (applies, label) in [
        (day.no_record, "無打卡紀錄"),
        (day.missing_clock_outs > 0, "缺下班卡"),
        (day.corrected, "已更正"),
        (day.correction_conflict, "更正與打卡紀錄重疊，未套用"),
        (day.forced_clock_out, "管理員強制收班"),
        (day.in_progress, "上班中"),
        (day.pending && day.kind == DayKind::Workday, "尚未結束"),
    ] {
        if applies {
            notes.push(label);
        }
    }
    notes.join("、")
}

/// `2027-01-04T08:58:00+08:00` → `2027-01-04 08:58`. The date stays because a
/// clock-out may fall on the following day.
fn cell_time(raw: Option<&str>) -> String {
    raw.and_then(|r| r.get(..16))
        .map(|r| r.replace('T', " "))
        .unwrap_or_default()
}

fn build_xlsx(sheet: &SheetDto) -> Result<Vec<u8>, XlsxError> {
    let mut workbook = Workbook::new();
    let header = Format::new()
        .set_bold()
        .set_border_bottom(FormatBorder::Thin);

    let summary = workbook.add_worksheet().set_name("月彙總")?;
    for (row, (label, value)) in [
        ("月份", sheet.month.as_str()),
        ("時區", sheet.timezone.as_str()),
        ("產生時間", sheet.generated_at.as_str()),
        ("說明", "尚未納入請假；班外時間未經加班認定"),
    ]
    .into_iter()
    .enumerate()
    {
        summary.write_string(row as u32, 0, label)?;
        summary.write_string(row as u32, 1, value)?;
    }
    const SUMMARY_HEADER_ROW: u32 = 5;
    for (col, label) in SUMMARY_HEADERS.iter().enumerate() {
        summary.write_string_with_format(SUMMARY_HEADER_ROW, col as u16, *label, &header)?;
        summary.set_column_width(col as u16, 16)?;
    }
    for (i, row) in sheet.rows.iter().enumerate() {
        let line = SUMMARY_HEADER_ROW + 1 + i as u32;
        let t = &row.totals;
        summary.write_string(line, 0, &row.user.display_name)?;
        summary.write_string(line, 1, account(&row.user))?;
        for (col, value) in [
            i64::from(t.scheduled_days),
            t.scheduled_minutes,
            i64::from(t.attended_days),
            t.worked_minutes,
            t.outside_schedule_minutes,
            i64::from(t.late_count),
            t.late_minutes,
            i64::from(t.early_leave_count),
            t.early_leave_minutes,
            i64::from(t.missing_clock_outs),
            i64::from(t.no_record_days),
            i64::from(row.pending_corrections),
        ]
        .into_iter()
        .enumerate()
        {
            summary.write_number(line, col as u16 + 2, value as f64)?;
        }
    }

    let detail = workbook.add_worksheet().set_name("每日明細")?;
    for (col, label) in DETAIL_HEADERS.iter().enumerate() {
        detail.write_string_with_format(0, col as u16, *label, &header)?;
        detail.set_column_width(col as u16, 16)?;
    }
    detail.set_freeze_panes(1, 0)?;
    let days = sheet
        .rows
        .iter()
        .flat_map(|row| row.days.iter().map(move |day| (&row.user, day)));
    for (i, (user, day)) in days.enumerate() {
        let line = i as u32 + 1;
        for (col, value) in [
            user.display_name.clone(),
            account(user).to_string(),
            day.date.to_string(),
            kind_label(day.kind).to_string(),
            cell_time(day.first_clock_in.as_deref()),
            cell_time(day.last_clock_out.as_deref()),
        ]
        .into_iter()
        .enumerate()
        {
            detail.write_string(line, col as u16, value)?;
        }
        for (col, value) in [
            day.scheduled_minutes,
            day.worked_minutes,
            day.outside_schedule_minutes,
            day.late_minutes,
            day.early_leave_minutes,
        ]
        .into_iter()
        .enumerate()
        {
            detail.write_number(line, col as u16 + 6, value as f64)?;
        }
        detail.write_string(line, 11, day_notes(day))?;
    }

    workbook.save_to_buffer()
}
