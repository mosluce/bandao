//! When an open shift stops counting as on duty.
//!
//! Expiry is derived on read instead of being written by a job: the stored
//! `checkin_user_status` row keeps its last transition until the next punch.
//! Uses the attendance sheet's cutoff so the two can never disagree.

use bson::DateTime;
use chrono_tz::Tz;

use crate::db::Db;
use crate::domain::{AppUserCheckinStatus, CheckinUserStatus, Org, WorkScheduleVersion};
use crate::error::ApiResult;
use crate::services::attendance;

/// One Org's expiry rule. Shifts never expire while attendance is disabled.
pub struct OpenShiftRule(Option<(Tz, Vec<WorkScheduleVersion>)>);

impl OpenShiftRule {
    pub async fn load(db: &Db, org: &Org) -> ApiResult<Self> {
        if !org.attendance_enabled() {
            return Ok(Self(None));
        }
        // Punching must keep working even if the zone cannot be resolved.
        let Ok(tz) = org.timezone.parse::<Tz>() else {
            tracing::warn!(org_id = %org.id, "org timezone not resolvable; open shifts will not expire");
            return Ok(Self(None));
        };
        Ok(Self(Some((
            tz,
            db.work_schedules.list_by_org(org.id).await?,
        ))))
    }

    /// Instant at which the row's open shift expires, past or future.
    pub fn expires_at(&self, row: &CheckinUserStatus) -> Option<DateTime> {
        let (tz, versions) = self.0.as_ref()?;
        if row.status == AppUserCheckinStatus::OffDuty {
            return None;
        }
        let started_at = row.current_shift_started_at?;
        Some(attendance::shift_expires_at(
            *tz,
            versions,
            row.app_user_id,
            started_at,
        ))
    }

    pub fn is_expired(&self, row: &CheckinUserStatus, at: DateTime) -> bool {
        self.expires_at(row).is_some_and(|expiry| at >= expiry)
    }

    /// The row as everyone but the state machine should see it at `at`.
    pub fn effective(&self, mut row: CheckinUserStatus, at: DateTime) -> CheckinUserStatus {
        if self.is_expired(&row, at) {
            row.status = AppUserCheckinStatus::OffDuty;
            row.current_shift_started_at = None;
        }
        row
    }
}
