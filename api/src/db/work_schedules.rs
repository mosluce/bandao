use bson::oid::ObjectId;
use bson::{Bson, DateTime, doc};
use chrono::NaiveDate;
use mongodb::Collection;
use mongodb::options::ReturnDocument;

use crate::domain::{FixedSchedule, WorkScheduleVersion};
use crate::error::{ApiError, ApiResult};

#[derive(Clone)]
pub struct WorkScheduleRepository {
    coll: Collection<WorkScheduleVersion>,
}

impl WorkScheduleRepository {
    pub fn new(coll: Collection<WorkScheduleVersion>) -> Self {
        Self { coll }
    }

    /// Every version in the Org, oldest effective date first.
    pub async fn list_by_org(&self, org_id: ObjectId) -> ApiResult<Vec<WorkScheduleVersion>> {
        let mut cursor = self
            .coll
            .find(doc! { "org_id": org_id })
            .sort(doc! { "effective_from": 1 })
            .await?;
        let mut out = Vec::new();
        while cursor.advance().await? {
            out.push(cursor.deserialize_current()?);
        }
        Ok(out)
    }

    /// Create the version, or replace the one already at this target and date.
    pub async fn upsert(
        &self,
        org_id: ObjectId,
        app_user_id: Option<ObjectId>,
        effective_from: NaiveDate,
        schedule: Option<&FixedSchedule>,
    ) -> ApiResult<WorkScheduleVersion> {
        let app_user_id = app_user_id.map_or(Bson::Null, Bson::ObjectId);
        let effective_from = effective_from.to_string();
        self.coll
            .find_one_and_update(
                doc! {
                    "org_id": org_id,
                    "app_user_id": app_user_id.clone(),
                    "effective_from": &effective_from,
                },
                doc! { "$set": {
                    "org_id": org_id,
                    "app_user_id": app_user_id,
                    "effective_from": &effective_from,
                    "schedule": bson::to_bson(&schedule)?,
                    "updated_at": DateTime::now(),
                } },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?
            .ok_or(ApiError::Internal)
    }

    pub async fn delete(&self, id: ObjectId, org_id: ObjectId) -> ApiResult<u64> {
        let result = self
            .coll
            .delete_one(doc! { "_id": id, "org_id": org_id })
            .await?;
        Ok(result.deleted_count)
    }
}
