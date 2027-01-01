use bson::oid::ObjectId;
use bson::{DateTime, Document, doc};
use chrono::NaiveDate;
use mongodb::Collection;
use mongodb::error::{ErrorKind, WriteFailure};
use mongodb::options::ReturnDocument;

use crate::domain::{PunchCorrection, PunchCorrectionStatus};
use crate::error::{ApiError, ApiResult};

const MONGO_DUPLICATE_KEY: i32 = 11000;

#[derive(Clone)]
pub struct PunchCorrectionRepository {
    coll: Collection<PunchCorrection>,
}

impl PunchCorrectionRepository {
    pub fn new(coll: Collection<PunchCorrection>) -> Self {
        Self { coll }
    }

    /// `CorrectionConflict` when a pending request already exists for the
    /// AppUser and date; the partial unique index settles concurrent inserts.
    pub async fn insert(&self, correction: &PunchCorrection) -> ApiResult<()> {
        match self.coll.insert_one(correction).await {
            Ok(_) => Ok(()),
            Err(err) => match err.kind.as_ref() {
                ErrorKind::Write(WriteFailure::WriteError(we))
                    if we.code == MONGO_DUPLICATE_KEY =>
                {
                    Err(ApiError::CorrectionConflict)
                }
                _ => Err(err.into()),
            },
        }
    }

    pub async fn find_in_org(
        &self,
        id: ObjectId,
        org_id: ObjectId,
    ) -> ApiResult<Option<PunchCorrection>> {
        Ok(self
            .coll
            .find_one(doc! { "_id": id, "org_id": org_id })
            .await?)
    }

    async fn page(
        &self,
        mut filter: Document,
        before: Option<ObjectId>,
        limit: i64,
    ) -> ApiResult<Vec<PunchCorrection>> {
        if let Some(id) = before {
            filter.insert("_id", doc! { "$lt": id });
        }
        let mut cursor = self
            .coll
            .find(filter)
            .sort(doc! { "_id": -1 })
            .limit(limit)
            .await?;
        let mut out = Vec::new();
        while cursor.advance().await? {
            out.push(cursor.deserialize_current()?);
        }
        Ok(out)
    }

    /// Newest first; `before` is the last id of the previous page.
    pub async fn page_by_app_user(
        &self,
        app_user_id: ObjectId,
        before: Option<ObjectId>,
        limit: i64,
    ) -> ApiResult<Vec<PunchCorrection>> {
        self.page(doc! { "app_user_id": app_user_id }, before, limit)
            .await
    }

    pub async fn page_by_org(
        &self,
        org_id: ObjectId,
        status: PunchCorrectionStatus,
        before: Option<ObjectId>,
        limit: i64,
    ) -> ApiResult<Vec<PunchCorrection>> {
        let filter = doc! { "org_id": org_id, "status": bson::to_bson(&status)? };
        self.page(filter, before, limit).await
    }

    pub async fn count_pending(&self, org_id: ObjectId) -> ApiResult<u64> {
        let pending = bson::to_bson(&PunchCorrectionStatus::Pending)?;
        Ok(self
            .coll
            .count_documents(doc! { "org_id": org_id, "status": pending })
            .await?)
    }

    /// Pending and approved corrections in the inclusive date range, for the
    /// whole Org or one AppUser, in the order they take effect.
    pub async fn list_live_in_range(
        &self,
        org_id: ObjectId,
        app_user_id: Option<ObjectId>,
        from: NaiveDate,
        to: NaiveDate,
    ) -> ApiResult<Vec<PunchCorrection>> {
        let live = bson::to_bson(&[
            PunchCorrectionStatus::Pending,
            PunchCorrectionStatus::Approved,
        ])?;
        let mut filter = doc! {
            "org_id": org_id,
            "date": { "$gte": from.to_string(), "$lte": to.to_string() },
            "status": { "$in": live },
        };
        if let Some(id) = app_user_id {
            filter.insert("app_user_id", id);
        }
        let mut cursor = self
            .coll
            .find(filter)
            .sort(doc! { "decided_at": 1, "_id": 1 })
            .await?;
        let mut out = Vec::new();
        while cursor.advance().await? {
            out.push(cursor.deserialize_current()?);
        }
        Ok(out)
    }

    /// Move a correction between statuses. `None` when it is no longer in
    /// `from`, which is how concurrent decisions are settled.
    pub async fn transition(
        &self,
        id: ObjectId,
        from: PunchCorrectionStatus,
        to: PunchCorrectionStatus,
        mut set: Document,
    ) -> ApiResult<Option<PunchCorrection>> {
        set.insert("status", bson::to_bson(&to)?);
        set.insert("updated_at", DateTime::now());
        Ok(self
            .coll
            .find_one_and_update(
                doc! { "_id": id, "status": bson::to_bson(&from)? },
                doc! { "$set": set },
            )
            .return_document(ReturnDocument::After)
            .await?)
    }
}
