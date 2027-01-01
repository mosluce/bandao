//! Missed-punch corrections: `/app/attendance/*` for the AppUser asking, and
//! `/attendance/corrections/*` for the admin deciding. See
//! `openspec/specs/punch-correction/spec.md`.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use bson::oid::ObjectId;
use bson::{DateTime, doc};
use chrono::{Datelike, Days, Months, NaiveDate};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};

use crate::auth::app_extractor::RequireAppUser;
use crate::auth::extractor::RequireAdmin;
use crate::domain::{
    CheckinEvent, CheckinEventType, HourMinute, Org, PunchCorrection, PunchCorrectionStatus,
    WorkScheduleVersion,
};
use crate::error::{ApiError, ApiResult};
use crate::handlers::attendance::{enabled_org, enabled_org_by_id, invalid, org_tz, parse_date};
use crate::services::attendance::{
    LOOKAHEAD_HOURS, RecordedShift, RecordedShiftState, ShiftLog, format_local, local_date,
    local_midnight, local_time, shift_expires_at,
};
use crate::state::AppState;

const TEXT_MAX: usize = 200;
const DEFAULT_PAGE_SIZE: i64 = 50;
const MAX_PAGE_SIZE: i64 = 200;

/// Corrections stay open for the current and previous month, which covers
/// payroll for last month without reopening anything older.
fn earliest_date(today: NaiveDate) -> NaiveDate {
    today.with_day(1).unwrap_or(today) - Months::new(1)
}

fn trimmed(raw: Option<&str>, field: &str) -> ApiResult<Option<String>> {
    let text = raw.map(str::trim).filter(|t| !t.is_empty());
    if text.is_some_and(|t| t.chars().count() > TEXT_MAX) {
        return Err(invalid(format!("{field} length must be <= {TEXT_MAX}")));
    }
    Ok(text.map(str::to_string))
}

/// Everything needed to judge one AppUser's shifts around some dates.
struct Loaded {
    tz: Tz,
    now: DateTime,
    app_user_id: ObjectId,
    versions: Vec<WorkScheduleVersion>,
    events: Vec<CheckinEvent>,
    corrections: Vec<PunchCorrection>,
}

impl Loaded {
    async fn new(
        state: &AppState,
        org: &Org,
        tz: Tz,
        app_user_id: ObjectId,
        from: NaiveDate,
        to: NaiveDate,
    ) -> ApiResult<Self> {
        let end = local_midnight(tz, to + Days::new(1)).timestamp_millis();
        Ok(Self {
            tz,
            now: DateTime::now(),
            app_user_id,
            versions: state.db.work_schedules.list_by_org(org.id).await?,
            events: state
                .db
                .checkin_events
                .list_clock_events_by_app_user(
                    app_user_id,
                    local_midnight(tz, from),
                    DateTime::from_millis(end + LOOKAHEAD_HOURS * 3_600_000),
                )
                .await?,
            corrections: state
                .db
                .punch_corrections
                .list_live_in_range(org.id, Some(app_user_id), from, to)
                .await?,
        })
    }

    /// Shifts that can touch one starting on `date`: an overnight one from
    /// the day before, or one starting the day after.
    async fn around(
        state: &AppState,
        org: &Org,
        tz: Tz,
        app_user_id: ObjectId,
        date: NaiveDate,
    ) -> ApiResult<Self> {
        let day = Days::new(1);
        Self::new(state, org, tz, app_user_id, date - day, date + day).await
    }

    fn with_log<T>(&self, f: impl FnOnce(&ShiftLog<'_>) -> T) -> T {
        f(&ShiftLog {
            tz: self.tz,
            now: self.now,
            versions: &self.versions,
            app_user_id: self.app_user_id,
            events: &self.events.iter().collect::<Vec<_>>(),
            corrections: &self.corrections.iter().collect::<Vec<_>>(),
        })
    }
}

// --- Shapes ---

#[derive(Debug, Serialize)]
pub struct CorrectionDto {
    pub id: String,
    pub date: NaiveDate,
    pub target_event_id: Option<String>,
    /// Times are Org-local with offset.
    pub recorded_clock_in: Option<String>,
    pub recorded_clock_out: Option<String>,
    pub clock_in: String,
    pub clock_out: String,
    pub reason: String,
    pub status: PunchCorrectionStatus,
    pub created_at: String,
    pub decided_at: Option<String>,
    pub decision_note: Option<String>,
    pub revoked_at: Option<String>,
}

impl CorrectionDto {
    fn new(tz: Tz, c: &PunchCorrection) -> Self {
        let local = |at: Option<DateTime>| at.map(|at| format_local(tz, at));
        Self {
            id: c.id.to_hex(),
            date: c.date,
            target_event_id: c.target_event_id.map(|id| id.to_hex()),
            recorded_clock_in: local(c.recorded_clock_in),
            recorded_clock_out: local(c.recorded_clock_out),
            clock_in: format_local(tz, c.clock_in),
            clock_out: format_local(tz, c.clock_out),
            reason: c.reason.clone(),
            status: c.status,
            created_at: format_local(tz, c.created_at),
            decided_at: local(c.decided_at),
            decision_note: c.decision_note.clone(),
            revoked_at: local(c.revoked_at),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CorrectionUserDto {
    pub id: String,
    pub display_name: String,
    pub account: String,
}

#[derive(Debug, Serialize)]
pub struct AdminCorrectionDto {
    #[serde(flatten)]
    pub correction: CorrectionDto,
    pub user: CorrectionUserDto,
    /// Dashboard account emails, so a decision can be traced to a person.
    pub decided_by: Option<String>,
    pub revoked_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ShiftDto {
    pub clock_in_event_id: String,
    pub clock_in: String,
    pub clock_out: Option<String>,
    pub state: RecordedShiftState,
    pub corrected: bool,
    /// Missing its clock-out and not yet corrected.
    pub anomaly: bool,
}

impl ShiftDto {
    fn new(tz: Tz, s: &RecordedShift) -> Self {
        Self {
            clock_in_event_id: s.clock_in_event_id.to_hex(),
            clock_in: format_local(tz, s.clock_in),
            clock_out: s.clock_out.map(|at| format_local(tz, at)),
            state: s.state,
            corrected: s.corrected,
            anomaly: s.state == RecordedShiftState::MissingClockOut && !s.corrected,
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct DayDto {
    pub date: NaiveDate,
    pub shifts: Vec<ShiftDto>,
    /// Pending and approved corrections only.
    pub corrections: Vec<CorrectionDto>,
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    /// Id of the last item on the previous page.
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

impl PageQuery {
    fn parse(&self) -> ApiResult<(Option<ObjectId>, i64)> {
        let before = self
            .before
            .as_deref()
            .map(ObjectId::parse_str)
            .transpose()
            .map_err(|_| invalid("invalid before"))?;
        let limit = self.limit.unwrap_or(DEFAULT_PAGE_SIZE);
        Ok((before, limit.clamp(1, MAX_PAGE_SIZE)))
    }
}

// --- AppUser side ---

/// `GET /app/attendance/days` — every date that may still be corrected,
/// oldest first. The server picks the range because the app cannot resolve
/// the Org's time zone.
pub async fn my_days(
    State(state): State<AppState>,
    RequireAppUser(ctx): RequireAppUser,
) -> ApiResult<Json<Vec<DayDto>>> {
    let org = enabled_org_by_id(&state, ctx.org_id).await?;
    let tz = org_tz(&org)?;
    let today = local_date(tz, DateTime::now());
    let from = earliest_date(today);
    let loaded = Loaded::new(&state, &org, tz, ctx.app_user_id, from, today).await?;

    let mut days: BTreeMap<NaiveDate, DayDto> = from
        .iter_days()
        .take_while(|date| *date <= today)
        .map(|date| {
            let day = DayDto {
                date,
                ..DayDto::default()
            };
            (date, day)
        })
        .collect();
    for shift in loaded.with_log(|log| log.recorded()) {
        if let Some(day) = days.get_mut(&shift.date) {
            day.shifts.push(ShiftDto::new(tz, &shift));
        }
    }
    for correction in &loaded.corrections {
        if let Some(day) = days.get_mut(&correction.date) {
            day.corrections.push(CorrectionDto::new(tz, correction));
        }
    }
    Ok(Json(days.into_values().collect()))
}

#[derive(Debug, Deserialize)]
pub struct SubmitCorrectionRequest {
    pub date: String,
    #[serde(default)]
    pub target_event_id: Option<String>,
    /// Org-local `HH:MM`.
    pub clock_in: String,
    pub clock_out: String,
    #[serde(default)]
    pub clock_out_next_day: bool,
    pub reason: String,
}

/// `POST /app/attendance/corrections`
pub async fn submit(
    State(state): State<AppState>,
    RequireAppUser(ctx): RequireAppUser,
    Json(req): Json<SubmitCorrectionRequest>,
) -> ApiResult<(StatusCode, Json<CorrectionDto>)> {
    let org = enabled_org_by_id(&state, ctx.org_id).await?;
    let tz = org_tz(&org)?;
    let date = parse_date(&req.date)?;
    let today = local_date(tz, DateTime::now());
    if date > today || date < earliest_date(today) {
        return Err(invalid("date must be within this month or last month"));
    }
    let reason =
        trimmed(Some(&req.reason), "reason")?.ok_or_else(|| invalid("reason is required"))?;
    let time = |raw: &str| raw.parse::<HourMinute>().map_err(invalid);
    let clock_in = local_time(tz, date, time(&req.clock_in)?);
    let out_date = date + Days::new(u64::from(req.clock_out_next_day));
    let clock_out = local_time(tz, out_date, time(&req.clock_out)?);
    if clock_out <= clock_in {
        return Err(invalid("clock_out must be later than clock_in"));
    }

    let loaded = Loaded::around(&state, &org, tz, ctx.app_user_id, date).await?;
    if clock_out > loaded.now {
        return Err(invalid("clock_out must not be in the future"));
    }
    if clock_out >= shift_expires_at(tz, &loaded.versions, ctx.app_user_id, clock_in) {
        return Err(invalid("clock_out must be before the next working day"));
    }
    let recorded = match req.target_event_id.as_deref() {
        None => None,
        Some(raw) => {
            let id = ObjectId::parse_str(raw).map_err(|_| invalid("invalid target_event_id"))?;
            let is_target = |e: &CheckinEvent| {
                e.id == id
                    && e.event_type == CheckinEventType::ClockIn
                    && local_date(tz, e.occurred_at_client) == date
            };
            if !loaded.events.iter().any(is_target) {
                return Err(invalid("target must be your own clock_in on that date"));
            }
            loaded
                .with_log(|log| log.recorded())
                .into_iter()
                .find(|s| s.clock_in_event_id == id)
        }
    };

    let now = loaded.now;
    let correction = PunchCorrection {
        id: ObjectId::new(),
        org_id: org.id,
        app_user_id: ctx.app_user_id,
        date,
        target_event_id: recorded.map(|s| s.clock_in_event_id),
        recorded_clock_in: recorded.map(|s| s.clock_in),
        recorded_clock_out: recorded.and_then(|s| s.clock_out),
        clock_in,
        clock_out,
        reason,
        status: PunchCorrectionStatus::Pending,
        decided_at: None,
        decided_by: None,
        decision_note: None,
        revoked_at: None,
        revoked_by: None,
        created_at: now,
        updated_at: now,
    };
    if !loaded.with_log(|log| log.accepts(&correction)) {
        return Err(ApiError::CorrectionConflict);
    }
    state.db.punch_corrections.insert(&correction).await?;
    Ok((
        StatusCode::CREATED,
        Json(CorrectionDto::new(tz, &correction)),
    ))
}

/// `GET /app/attendance/corrections`
pub async fn list_mine(
    State(state): State<AppState>,
    RequireAppUser(ctx): RequireAppUser,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Vec<CorrectionDto>>> {
    let org = enabled_org_by_id(&state, ctx.org_id).await?;
    let tz = org_tz(&org)?;
    let (before, limit) = q.parse()?;
    let page = state
        .db
        .punch_corrections
        .page_by_app_user(ctx.app_user_id, before, limit)
        .await?;
    Ok(Json(
        page.iter().map(|c| CorrectionDto::new(tz, c)).collect(),
    ))
}

/// `DELETE /app/attendance/corrections/:id` — keeps the row as `withdrawn`.
pub async fn withdraw(
    State(state): State<AppState>,
    RequireAppUser(ctx): RequireAppUser,
    Path(id): Path<String>,
) -> ApiResult<StatusCode> {
    let org = enabled_org_by_id(&state, ctx.org_id).await?;
    let correction = find(&state, &org, &id).await?;
    if correction.app_user_id != ctx.app_user_id {
        return Err(ApiError::NotFound);
    }
    state
        .db
        .punch_corrections
        .transition(
            correction.id,
            PunchCorrectionStatus::Pending,
            PunchCorrectionStatus::Withdrawn,
            doc! {},
        )
        .await?
        .ok_or(ApiError::CorrectionConflict)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn find(state: &AppState, org: &Org, id: &str) -> ApiResult<PunchCorrection> {
    let id = ObjectId::parse_str(id).map_err(|_| ApiError::NotFound)?;
    state
        .db
        .punch_corrections
        .find_in_org(id, org.id)
        .await?
        .ok_or(ApiError::NotFound)
}

// --- Admin side ---

#[derive(Debug, Deserialize)]
pub struct AdminListQuery {
    #[serde(default)]
    pub status: Option<PunchCorrectionStatus>,
    // Not a flattened `PageQuery`: query strings lose number parsing there.
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

async fn to_admin_dtos(
    state: &AppState,
    tz: Tz,
    corrections: &[PunchCorrection],
) -> ApiResult<Vec<AdminCorrectionDto>> {
    let mut users = HashMap::new();
    let mut deciders = HashMap::new();
    for c in corrections {
        if let Entry::Vacant(slot) = users.entry(c.app_user_id) {
            slot.insert(state.db.app_users.find_by_id(c.app_user_id).await?);
        }
        for id in [c.decided_by, c.revoked_by].into_iter().flatten() {
            if let Entry::Vacant(slot) = deciders.entry(id) {
                let user = state.db.dashboard_users.find_by_id(id).await?;
                slot.insert(user.map(|u| u.email));
            }
        }
    }
    let decider = |id: Option<ObjectId>| id.and_then(|id| deciders.get(&id).cloned().flatten());
    Ok(corrections
        .iter()
        .map(|c| {
            let user = users.get(&c.app_user_id).and_then(Option::as_ref);
            AdminCorrectionDto {
                correction: CorrectionDto::new(tz, c),
                user: CorrectionUserDto {
                    id: c.app_user_id.to_hex(),
                    display_name: user.map(|u| u.display_name.clone()).unwrap_or_default(),
                    account: user
                        .and_then(|u| u.username.clone().or_else(|| u.external_key.clone()))
                        .unwrap_or_default(),
                },
                decided_by: decider(c.decided_by),
                revoked_by: decider(c.revoked_by),
            }
        })
        .collect())
}

async fn to_admin_dto(
    state: &AppState,
    tz: Tz,
    correction: PunchCorrection,
) -> ApiResult<Json<AdminCorrectionDto>> {
    to_admin_dtos(state, tz, &[correction])
        .await?
        .pop()
        .map(Json)
        .ok_or(ApiError::Internal)
}

/// `GET /attendance/corrections?status=` — pending unless asked otherwise.
pub async fn list_for_org(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Query(q): Query<AdminListQuery>,
) -> ApiResult<Json<Vec<AdminCorrectionDto>>> {
    let org = enabled_org(&state, &active).await?;
    let tz = org_tz(&org)?;
    let status = q.status.unwrap_or(PunchCorrectionStatus::Pending);
    let (before, limit) = PageQuery {
        before: q.before,
        limit: q.limit,
    }
    .parse()?;
    let page = state
        .db
        .punch_corrections
        .page_by_org(org.id, status, before, limit)
        .await?;
    Ok(Json(to_admin_dtos(&state, tz, &page).await?))
}

#[derive(Debug, Serialize)]
pub struct PendingCountDto {
    pub count: u64,
}

/// `GET /attendance/corrections/pending-count`
pub async fn pending_count(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
) -> ApiResult<Json<PendingCountDto>> {
    let org = enabled_org(&state, &active).await?;
    let count = state.db.punch_corrections.count_pending(org.id).await?;
    Ok(Json(PendingCountDto { count }))
}

/// `POST /attendance/corrections/:id/approve` — re-checked against current
/// punches, since offline ones may have arrived after the request.
pub async fn approve(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(id): Path<String>,
) -> ApiResult<Json<AdminCorrectionDto>> {
    let org = enabled_org(&state, &active).await?;
    let tz = org_tz(&org)?;
    let correction = find(&state, &org, &id).await?;
    let loaded = Loaded::around(&state, &org, tz, correction.app_user_id, correction.date).await?;
    if !loaded.with_log(|log| log.accepts(&correction)) {
        return Err(ApiError::CorrectionConflict);
    }
    let updated = state
        .db
        .punch_corrections
        .transition(
            correction.id,
            PunchCorrectionStatus::Pending,
            PunchCorrectionStatus::Approved,
            doc! { "decided_at": DateTime::now(), "decided_by": active.ctx.user_id },
        )
        .await?
        .ok_or(ApiError::CorrectionConflict)?;
    to_admin_dto(&state, tz, updated).await
}

#[derive(Debug, Default, Deserialize)]
pub struct RejectRequest {
    #[serde(default)]
    pub note: Option<String>,
}

/// `POST /attendance/corrections/:id/reject`
pub async fn reject(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(id): Path<String>,
    body: Option<Json<RejectRequest>>,
) -> ApiResult<Json<AdminCorrectionDto>> {
    let org = enabled_org(&state, &active).await?;
    let tz = org_tz(&org)?;
    let note = trimmed(body.and_then(|Json(b)| b.note).as_deref(), "note")?;
    let correction = find(&state, &org, &id).await?;
    let updated = state
        .db
        .punch_corrections
        .transition(
            correction.id,
            PunchCorrectionStatus::Pending,
            PunchCorrectionStatus::Rejected,
            doc! {
                "decided_at": DateTime::now(),
                "decided_by": active.ctx.user_id,
                "decision_note": note,
            },
        )
        .await?
        .ok_or(ApiError::CorrectionConflict)?;
    to_admin_dto(&state, tz, updated).await
}

/// `POST /attendance/corrections/:id/revoke` — undo an approval.
pub async fn revoke(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Path(id): Path<String>,
) -> ApiResult<Json<AdminCorrectionDto>> {
    let org = enabled_org(&state, &active).await?;
    let tz = org_tz(&org)?;
    let correction = find(&state, &org, &id).await?;
    let updated = state
        .db
        .punch_corrections
        .transition(
            correction.id,
            PunchCorrectionStatus::Approved,
            PunchCorrectionStatus::Revoked,
            doc! { "revoked_at": DateTime::now(), "revoked_by": active.ctx.user_id },
        )
        .await?
        .ok_or(ApiError::CorrectionConflict)?;
    to_admin_dto(&state, tz, updated).await
}
