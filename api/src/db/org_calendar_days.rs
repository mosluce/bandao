use bson::oid::ObjectId;
use bson::{DateTime, doc};
use chrono::NaiveDate;
use mongodb::Collection;
use mongodb::options::ReturnDocument;

use crate::domain::{CalendarDayKind, OrgCalendarDay};
use crate::error::{ApiError, ApiResult};

#[derive(Clone)]
pub struct OrgCalendarDayRepository {
    coll: Collection<OrgCalendarDay>,
}

impl OrgCalendarDayRepository {
    pub fn new(coll: Collection<OrgCalendarDay>) -> Self {
        Self { coll }
    }

    /// Entries in the inclusive `[from, to]` range, ascending. ISO dates sort
    /// lexicographically, so string bounds are safe.
    pub async fn list_in_range(
        &self,
        org_id: ObjectId,
        from: NaiveDate,
        to: NaiveDate,
    ) -> ApiResult<Vec<OrgCalendarDay>> {
        let mut cursor = self
            .coll
            .find(doc! {
                "org_id": org_id,
                "date": { "$gte": from.to_string(), "$lte": to.to_string() },
            })
            .sort(doc! { "date": 1 })
            .await?;
        let mut out = Vec::new();
        while cursor.advance().await? {
            out.push(cursor.deserialize_current()?);
        }
        Ok(out)
    }

    pub async fn upsert(
        &self,
        org_id: ObjectId,
        date: NaiveDate,
        kind: CalendarDayKind,
        name: Option<&str>,
    ) -> ApiResult<OrgCalendarDay> {
        self.coll
            .find_one_and_update(
                doc! { "org_id": org_id, "date": date.to_string() },
                doc! { "$set": {
                    "kind": bson::to_bson(&kind)?,
                    "name": name,
                    "updated_at": DateTime::now(),
                } },
            )
            .upsert(true)
            .return_document(ReturnDocument::After)
            .await?
            .ok_or(ApiError::Internal)
    }

    pub async fn delete(&self, org_id: ObjectId, date: NaiveDate) -> ApiResult<u64> {
        let result = self
            .coll
            .delete_one(doc! { "org_id": org_id, "date": date.to_string() })
            .await?;
        Ok(result.deleted_count)
    }
}
