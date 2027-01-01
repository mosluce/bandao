//! Forgotten clock-outs end to end: open-shift expiry on `/app/checkin/*` and
//! the board, then `/app/attendance/*` and `/attendance/corrections/*`.
//!
//! Dates are relative to now because requests are only accepted for this
//! month and last. Two days ago is the newest date whose shift is certain to
//! have passed its cutoff.

mod common;

use bandao_api::domain::{
    AppUserCheckinStatus, CheckinEventType, EventInitiatorKind, EventLocation, EventSource,
    GeoPoint,
};
use bson::DateTime as BsonDateTime;
use bson::oid::ObjectId;
use chrono::{DateTime, Datelike, Days, FixedOffset, Months, NaiveDate, Utc};
use common::TestApp;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

struct Fixture {
    app: TestApp,
    admin: Client,
    code: String,
    org: ObjectId,
    alice: ObjectId,
    phone: Client,
    token: String,
}

fn days_ago(n: u64) -> NaiveDate {
    let taipei = FixedOffset::east_opt(8 * 3600).unwrap();
    DateTime::<Utc>::from_timestamp_millis(BsonDateTime::now().timestamp_millis())
        .unwrap()
        .with_timezone(&taipei)
        .date_naive()
        - Days::new(n)
}

fn at(date: NaiveDate, time: &str) -> String {
    format!("{date}T{time}:00+08:00")
}

impl Fixture {
    async fn new() -> Self {
        let app = TestApp::spawn().await;
        let (admin, code, alice, phone, token, _) = app
            .seed_app_user_ready_to_checkin("admin@example.com", "Acme", "alice", "Alice")
            .await;
        let alice = ObjectId::parse_str(alice).unwrap();
        let org = app
            .db()
            .app_users
            .find_by_id(alice)
            .await
            .unwrap()
            .unwrap()
            .org_id;
        let f = Self {
            app,
            admin,
            code,
            org,
            alice,
            phone,
            token,
        };
        f.set_attendance(true).await;
        let (status, body) = f
            .admin_call(
                Method::PUT,
                "/attendance/schedules",
                json!({ "effective_from": "2020-01-01", "schedule": {
                    "weekdays": [1, 2, 3, 4, 5, 6, 7],
                    "start": "09:00", "end": "18:00",
                    "break_start": "12:00", "break_end": "13:00",
                } }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        f
    }

    async fn set_attendance(&self, enabled: bool) {
        let (status, _) = self
            .admin_call(
                Method::PATCH,
                "/orgs/me/settings",
                json!({ "attendance_enabled": enabled }),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    async fn admin_call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        call(self.admin.request(method, self.app.url(path)), body).await
    }

    async fn phone_call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        self.phone_as(&self.token, method, path, body).await
    }

    async fn phone_as(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let req = self
            .phone
            .request(method, self.app.url(path))
            .bearer_auth(token);
        call(req, body).await
    }

    async fn punch(&self, kind: &str, when: &str) -> (StatusCode, Value) {
        let resp = self
            .app
            .submit_checkin_event(&self.phone, &self.token, kind, 25.0, 121.5, when)
            .await;
        (resp.status(), resp.json().await.unwrap())
    }

    /// Store an event directly, as if it had been accepted earlier.
    async fn record(&self, kind: CheckinEventType, when: &str) -> String {
        let when = BsonDateTime::parse_rfc3339_str(when).unwrap();
        self.app
            .db()
            .checkin_events
            .create(
                self.org,
                self.alice,
                kind,
                when,
                when,
                EventSource::App,
                EventInitiatorKind::AppUser,
                self.alice,
                EventLocation {
                    coordinates: GeoPoint { lat: 0.0, lng: 0.0 },
                    accuracy_meters: None,
                    region_name: None,
                    manual_label: None,
                },
                None,
            )
            .await
            .unwrap()
            .id
            .to_hex()
    }

    async fn request(&self, date: NaiveDate, target: Option<&str>) -> (StatusCode, Value) {
        self.phone_call(
            Method::POST,
            "/app/attendance/corrections",
            json!({
                "date": date, "target_event_id": target,
                "clock_in": "09:00", "clock_out": "18:00", "reason": "忘記打卡",
            }),
        )
        .await
    }

    async fn decide(&self, id: &Value, action: &str) -> (StatusCode, Value) {
        let path = format!("/attendance/corrections/{}/{action}", id.as_str().unwrap());
        self.admin_call(Method::POST, &path, json!({})).await
    }

    async fn sheet_row(&self, date: NaiveDate) -> Value {
        let path = format!("/attendance/sheet?month={}", date.format("%Y-%m"));
        let (_, sheet) = self.admin_call(Method::GET, &path, Value::Null).await;
        sheet["rows"][0].clone()
    }

    async fn sheet_day(&self, date: NaiveDate) -> Value {
        self.sheet_row(date).await["days"][date.day0() as usize].clone()
    }
}

async fn call(req: reqwest::RequestBuilder, body: Value) -> (StatusCode, Value) {
    let req = if body.is_null() { req } else { req.json(&body) };
    let resp = req.send().await.unwrap();
    let status = resp.status();
    let bytes = resp.bytes().await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn assert_code(result: (StatusCode, Value), status: StatusCode, code: &str) {
    assert_eq!(result.0, status, "{}", result.1);
    assert_eq!(result.1["error"]["code"], code);
}

// --- expiry ---

#[tokio::test]
async fn an_expired_shift_reads_as_off_duty_everywhere() {
    let f = Fixture::new().await;
    let (status, body) = f.punch("clock_in", &at(days_ago(2), "09:00")).await;
    assert_eq!(status, StatusCode::CREATED);
    // Already past its cutoff when it was synced.
    assert_eq!(body["status"]["status"], "off_duty");

    let (_, mine) = f
        .phone_call(Method::GET, "/app/checkin/status", Value::Null)
        .await;
    assert_eq!(mine["status"], "off_duty");
    assert!(mine["current_shift_started_at"].is_null());
    assert!(mine["shift_expires_at"].is_null());

    let (_, board) = f
        .admin_call(Method::GET, "/checkin/users", Value::Null)
        .await;
    assert_eq!(board[0]["status"], "off_duty");
    let path = format!("/checkin/users/{}/force-checkout", f.alice);
    assert_code(
        f.admin_call(Method::POST, &path, json!({})).await,
        StatusCode::CONFLICT,
        "NOT_ON_DUTY",
    );
    let (status, _) = f
        .admin_call(
            Method::PATCH,
            "/orgs/me/settings",
            json!({ "transfer_enabled": false }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Nothing was written on the worker's behalf.
    let latest = f
        .app
        .db()
        .checkin_events
        .latest_for_app_user(f.alice)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(latest.event_type, CheckinEventType::ClockIn);

    // Without the feature the shift is still open, as before.
    f.set_attendance(false).await;
    let (_, mine) = f
        .phone_call(Method::GET, "/app/checkin/status", Value::Null)
        .await;
    assert_eq!(mine["status"], "on_site");
    assert!(mine["shift_expires_at"].is_null());
    assert_code(
        f.punch("clock_in", &at(days_ago(1), "08:55")).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "INVALID_TRANSITION",
    );
}

#[tokio::test]
async fn an_open_shift_reports_when_it_expires() {
    let f = Fixture::new().await;
    let now = BsonDateTime::now().try_to_rfc3339_string().unwrap();
    let (_, body) = f.punch("clock_in", &now).await;
    assert_eq!(body["status"]["status"], "on_site");
    let expires = BsonDateTime::parse_rfc3339_str(
        body["status"]["shift_expires_at"]
            .as_str()
            .expect("shift_expires_at"),
    )
    .unwrap();
    let started = BsonDateTime::parse_rfc3339_str(&now).unwrap();
    // Tomorrow 07:00 in Taipei, whichever day the shift started on.
    assert!(expires > started);
    assert_eq!(expires.timestamp_millis() % 86_400_000, 23 * 3_600_000);

    let (_, mine) = f
        .phone_call(Method::GET, "/app/checkin/status", Value::Null)
        .await;
    assert_eq!(mine["shift_expires_at"], body["status"]["shift_expires_at"]);
}

#[tokio::test]
async fn clock_in_is_accepted_only_after_the_cutoff_by_client_time() {
    let f = Fixture::new().await;
    f.punch("clock_in", &at(days_ago(2), "09:00")).await;
    assert_code(
        f.punch("clock_in", &at(days_ago(1), "06:59")).await,
        StatusCode::UNPROCESSABLE_ENTITY,
        "INVALID_TRANSITION",
    );
    let (status, _) = f.punch("clock_in", &at(days_ago(1), "07:00")).await;
    assert_eq!(status, StatusCode::CREATED);

    let row = f
        .app
        .db()
        .checkin_user_status
        .find(f.alice)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.status, AppUserCheckinStatus::OnSite);
    assert_eq!(
        row.current_shift_started_at,
        Some(BsonDateTime::parse_rfc3339_str(at(days_ago(1), "07:00")).unwrap())
    );
    assert_eq!(f.sheet_day(days_ago(2)).await["missing_clock_outs"], 1);
}

#[tokio::test]
async fn a_late_clock_out_is_recorded_but_the_day_stays_anomalous() {
    let f = Fixture::new().await;
    f.punch("clock_in", &at(days_ago(2), "09:00")).await;
    let (status, body) = f.punch("clock_out", &at(days_ago(1), "08:55")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["status"]["status"], "off_duty");
    assert_eq!(f.sheet_day(days_ago(2)).await["missing_clock_outs"], 1);
}

#[tokio::test]
async fn concurrent_clock_ins_on_an_expired_shift_record_one() {
    let f = Fixture::new().await;
    f.punch("clock_in", &at(days_ago(2), "09:00")).await;
    let (first, second) = (at(days_ago(1), "08:55"), at(days_ago(1), "08:56"));
    let (a, b) = tokio::join!(f.punch("clock_in", &first), f.punch("clock_in", &second));
    let created = [a.0, b.0]
        .iter()
        .filter(|s| **s == StatusCode::CREATED)
        .count();
    assert_eq!(created, 1, "{a:?} {b:?}");

    // The guard itself, without relying on timing: the same starting point
    // can be used once even though the status does not change.
    let repo = f.app.db().checkin_user_status.clone();
    let row = repo.find(f.alice).await.unwrap().unwrap();
    let on_site = AppUserCheckinStatus::OnSite;
    let advance = || {
        repo.update_to(
            f.alice,
            on_site,
            row.last_event_id,
            on_site,
            None,
            ObjectId::new(),
        )
    };
    assert!(advance().await.unwrap().is_some());
    assert!(advance().await.unwrap().is_none());
}

// --- requests ---

#[tokio::test]
async fn a_forgotten_clock_out_is_corrected_and_can_be_revoked() {
    let f = Fixture::new().await;
    let date = days_ago(2);
    f.punch("clock_in", &at(date, "09:00")).await;

    let (status, days) = f
        .phone_call(Method::GET, "/app/attendance/days", Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    let days = days.as_array().unwrap().clone();
    let first_of_last_month = days_ago(0).with_day(1).unwrap() - Months::new(1);
    assert_eq!(days[0]["date"], json!(first_of_last_month));
    assert_eq!(days.last().unwrap()["date"], json!(days_ago(0)));
    let anomalies: Vec<&Value> = days
        .iter()
        .flat_map(|d| d["shifts"].as_array().unwrap())
        .filter(|s| s["anomaly"] == true)
        .collect();
    assert_eq!(anomalies.len(), 1);
    assert_eq!(anomalies[0]["state"], "missing_clock_out");
    assert_eq!(anomalies[0]["clock_in"], json!(at(date, "09:00")));
    let target = anomalies[0]["clock_in_event_id"].as_str().unwrap();

    let (status, created) = f.request(date, Some(target)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["status"], "pending");
    assert_eq!(created["recorded_clock_in"], json!(at(date, "09:00")));
    assert!(created["recorded_clock_out"].is_null());
    assert_code(
        f.request(date, Some(target)).await,
        StatusCode::CONFLICT,
        "CORRECTION_CONFLICT",
    );
    let row = f.sheet_row(date).await;
    assert_eq!(row["pending_corrections"], 1);
    assert_eq!(f.sheet_day(date).await["missing_clock_outs"], 1);
    let (_, count) = f
        .admin_call(
            Method::GET,
            "/attendance/corrections/pending-count",
            Value::Null,
        )
        .await;
    assert_eq!(count["count"], 1);

    let (_, listed) = f
        .admin_call(Method::GET, "/attendance/corrections?limit=5", Value::Null)
        .await;
    assert_eq!(listed[0]["user"]["display_name"], "Alice");
    assert_eq!(listed[0]["reason"], "忘記打卡");

    let id = &created["id"];
    let (status, approved) = f.decide(id, "approve").await;
    assert_eq!(status, StatusCode::OK, "{approved}");
    assert_eq!(approved["decided_by"], "admin@example.com");
    let day = f.sheet_day(date).await;
    assert_eq!(day["worked_minutes"], 480);
    assert_eq!(day["missing_clock_outs"], 0);
    assert_eq!(day["corrected"], true);
    assert_eq!(f.sheet_row(date).await["pending_corrections"], 0);
    let (_, days) = f
        .phone_call(Method::GET, "/app/attendance/days", Value::Null)
        .await;
    assert!(!days.to_string().contains("\"anomaly\":true"));

    // The worker sees the outcome but not who decided it.
    let (_, mine) = f
        .phone_call(Method::GET, "/app/attendance/corrections", Value::Null)
        .await;
    assert_eq!(mine[0]["status"], "approved");
    assert!(!mine.to_string().contains("admin@example.com"));

    for action in ["approve", "reject"] {
        assert_code(
            f.decide(id, action).await,
            StatusCode::CONFLICT,
            "CORRECTION_CONFLICT",
        );
    }
    let path = format!("/app/attendance/corrections/{}", id.as_str().unwrap());
    assert_code(
        f.phone_call(Method::DELETE, &path, Value::Null).await,
        StatusCode::CONFLICT,
        "CORRECTION_CONFLICT",
    );
    // A corrected shift cannot be requested again until revoked.
    assert_code(
        f.request(date, Some(target)).await,
        StatusCode::CONFLICT,
        "CORRECTION_CONFLICT",
    );

    let (status, revoked) = f.decide(id, "revoke").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(revoked["revoked_by"], "admin@example.com");
    assert_eq!(f.sheet_day(date).await["missing_clock_outs"], 1);
    assert_eq!(f.request(date, Some(target)).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn late_clock_in_and_empty_day_can_be_corrected() {
    let f = Fixture::new().await;
    let date = days_ago(2);
    let target = f
        .record(CheckinEventType::ClockIn, &at(date, "14:00"))
        .await;
    f.record(CheckinEventType::ClockOut, &at(date, "18:00"))
        .await;
    assert!(f.sheet_day(date).await["late_minutes"].as_i64().unwrap() > 0);
    // Without naming the shift the request would overlap it.
    assert_code(
        f.request(date, None).await,
        StatusCode::CONFLICT,
        "CORRECTION_CONFLICT",
    );
    let (_, created) = f.request(date, Some(&target)).await;
    f.decide(&created["id"], "approve").await;
    let day = f.sheet_day(date).await;
    assert_eq!(day["late_minutes"], 0);
    assert_eq!(day["worked_minutes"], 480);

    let empty = days_ago(3);
    let (status, created) = f.request(empty, None).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    f.decide(&created["id"], "approve").await;
    assert_eq!(f.sheet_day(empty).await["worked_minutes"], 480);
}

#[tokio::test]
async fn punches_synced_later_win_over_corrections() {
    let f = Fixture::new().await;
    let (before, after) = (days_ago(2), days_ago(3));
    let (_, pending) = f.request(before, None).await;
    f.record(CheckinEventType::ClockIn, &at(before, "10:00"))
        .await;
    f.record(CheckinEventType::ClockOut, &at(before, "12:00"))
        .await;
    assert_code(
        f.decide(&pending["id"], "approve").await,
        StatusCode::CONFLICT,
        "CORRECTION_CONFLICT",
    );
    let (_, listed) = f
        .admin_call(Method::GET, "/attendance/corrections", Value::Null)
        .await;
    assert_eq!(listed[0]["status"], "pending");

    let (_, approved) = f.request(after, None).await;
    assert_eq!(f.decide(&approved["id"], "approve").await.0, StatusCode::OK);
    f.record(CheckinEventType::ClockIn, &at(after, "10:00"))
        .await;
    f.record(CheckinEventType::ClockOut, &at(after, "12:00"))
        .await;
    let day = f.sheet_day(after).await;
    assert_eq!(day["worked_minutes"], 120);
    assert_eq!(day["correction_conflict"], true);
    assert_eq!(day["corrected"], false);
}

#[tokio::test]
async fn invalid_requests_are_rejected() {
    let f = Fixture::new().await;
    let date = days_ago(2);
    let clock_out = f
        .record(CheckinEventType::ClockOut, &at(date, "18:00"))
        .await;
    let too_old = days_ago(0).with_day(1).unwrap() - Months::new(1) - Days::new(1);
    let tomorrow = days_ago(0) + Days::new(1);
    for patch in [
        json!({ "date": too_old }),
        json!({ "date": tomorrow }),
        json!({ "date": "not-a-date" }),
        json!({ "reason": "   " }),
        json!({ "reason": "x".repeat(201) }),
        json!({ "clock_in": "9:00" }),
        json!({ "clock_out": "09:00" }),
        json!({ "clock_out": "08:00" }),
        // At or past the cutoff of 07:00 the next day.
        json!({ "clock_out": "07:00", "clock_out_next_day": true }),
        json!({ "date": days_ago(0), "clock_in": "00:00", "clock_out": "06:59", "clock_out_next_day": true }),
        json!({ "target_event_id": "nope" }),
        json!({ "target_event_id": ObjectId::new().to_hex() }),
        json!({ "target_event_id": clock_out }),
    ] {
        let mut body = json!({
            "date": date, "clock_in": "09:00", "clock_out": "18:00", "reason": "忘記打卡",
        });
        for (k, v) in patch.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (status, resp) = f
            .phone_call(Method::POST, "/app/attendance/corrections", body)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{patch}: {resp}");
        assert_eq!(resp["error"]["code"], "VALIDATION", "{patch}");
    }
    let overnight = json!({
        "date": date, "clock_in": "19:00", "clock_out": "02:00",
        "clock_out_next_day": true, "reason": "忘記打卡",
    });
    let (status, body) = f
        .phone_call(Method::POST, "/app/attendance/corrections", overnight)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["clock_out"], json!(at(days_ago(1), "02:00")));
}

#[tokio::test]
async fn withdrawn_and_rejected_requests_free_the_date() {
    let f = Fixture::new().await;
    let date = days_ago(2);
    let (_, first) = f.request(date, None).await;
    let path = format!(
        "/app/attendance/corrections/{}",
        first["id"].as_str().unwrap()
    );
    let (status, _) = f.phone_call(Method::DELETE, &path, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (_, second) = f.request(date, None).await;
    let reject = format!(
        "/attendance/corrections/{}/reject",
        second["id"].as_str().unwrap()
    );
    let (status, _) = f
        .admin_call(Method::POST, &reject, json!({ "note": "x".repeat(201) }))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = f
        .admin_call(Method::POST, &reject, json!({ "note": "當天請假" }))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(f.request(date, None).await.0, StatusCode::CREATED);

    let (_, mine) = f
        .phone_call(
            Method::GET,
            "/app/attendance/corrections?limit=2",
            Value::Null,
        )
        .await;
    let statuses: Vec<&str> = mine
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["pending", "rejected"]);
    assert_eq!(mine[1]["decision_note"], "當天請假");
    let next = format!(
        "/app/attendance/corrections?before={}",
        mine[1]["id"].as_str().unwrap()
    );
    let (_, rest) = f.phone_call(Method::GET, &next, Value::Null).await;
    assert_eq!(rest.as_array().unwrap().len(), 1);
    assert_eq!(rest[0]["status"], "withdrawn");
}

#[tokio::test]
async fn concurrent_requests_and_decisions_settle_on_one() {
    let f = Fixture::new().await;
    let date = days_ago(2);
    let (a, b) = tokio::join!(f.request(date, None), f.request(date, None));
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::CREATED, StatusCode::CONFLICT]);

    let id = if a.0 == StatusCode::CREATED { a.1 } else { b.1 }["id"].clone();
    let (a, b) = tokio::join!(f.decide(&id, "approve"), f.decide(&id, "reject"));
    let mut codes = [a.0, b.0];
    codes.sort();
    assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT]);
}

#[tokio::test]
async fn access_is_limited_by_feature_role_and_owner() {
    let f = Fixture::new().await;
    let (_, created) = f.request(days_ago(2), None).await;
    let id = created["id"].as_str().unwrap();
    let mine = format!("/app/attendance/corrections/{id}");

    let bob = f.app.create_app_user(&f.admin, "bob", "Bob").await;
    let password = bob["initial_password"].as_str().unwrap();
    let (_, login) = f.app.app_login(&f.code, "bob", password).await;
    let bob = login["token"].as_str().unwrap();
    let (status, _) = f
        .phone_as(bob, Method::GET, "/app/attendance/days", Value::Null)
        .await;
    assert_eq!(status, StatusCode::LOCKED);
    let (status, _) = f
        .phone_as(
            bob,
            Method::POST,
            "/app/me/password",
            json!({ "current_password": password, "new_password": "hunter2hunter2" }),
        )
        .await;
    assert!(status.is_success());
    assert_code(
        f.phone_as(bob, Method::DELETE, &mine, Value::Null).await,
        StatusCode::NOT_FOUND,
        "NOT_FOUND",
    );
    let (_, theirs) = f
        .phone_as(bob, Method::GET, "/app/attendance/corrections", Value::Null)
        .await;
    assert_eq!(theirs, json!([]));

    let (member, _) = f
        .app
        .register_member(&f.admin, "member@example.com", &f.code)
        .await;
    let (other, _) = f.app.register_admin("other@example.com", "Other").await;
    let (status, _) = call(
        other
            .patch(f.app.url("/orgs/me/settings"))
            .json(&json!({ "attendance_enabled": true })),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let admin_paths = [
        (Method::GET, "/attendance/corrections".to_string()),
        (
            Method::GET,
            "/attendance/corrections/pending-count".to_string(),
        ),
        (
            Method::POST,
            format!("/attendance/corrections/{id}/approve"),
        ),
        (Method::POST, format!("/attendance/corrections/{id}/reject")),
        (Method::POST, format!("/attendance/corrections/{id}/revoke")),
    ];
    for (method, path) in &admin_paths {
        assert_code(
            call(member.request(method.clone(), f.app.url(path)), Value::Null).await,
            StatusCode::FORBIDDEN,
            "FORBIDDEN",
        );
        let (status, body) =
            call(other.request(method.clone(), f.app.url(path)), Value::Null).await;
        if *method == Method::POST {
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        } else {
            assert!(!body.to_string().contains(id), "{path}");
        }
    }

    f.set_attendance(false).await;
    for (method, path) in &admin_paths {
        assert_code(
            f.admin_call(method.clone(), path, Value::Null).await,
            StatusCode::FORBIDDEN,
            "ATTENDANCE_DISABLED",
        );
    }
    for (method, path) in [
        (Method::GET, "/app/attendance/days"),
        (Method::GET, "/app/attendance/corrections"),
        (Method::DELETE, mine.as_str()),
    ] {
        assert_code(
            f.phone_call(method, path, Value::Null).await,
            StatusCode::FORBIDDEN,
            "ATTENDANCE_DISABLED",
        );
    }
    assert_code(
        f.request(days_ago(3), None).await,
        StatusCode::FORBIDDEN,
        "ATTENDANCE_DISABLED",
    );
}

#[tokio::test]
async fn export_marks_corrections_and_pending_requests() {
    use std::io::Read;
    let f = Fixture::new().await;
    // Same month for both, whatever today is.
    let base = days_ago(0).with_day(1).unwrap() - Months::new(1);
    let (_, approved) = f.request(base, None).await;
    f.decide(&approved["id"], "approve").await;
    f.request(base + Days::new(1), None).await;

    let row = f.sheet_row(base).await;
    assert_eq!(row["pending_corrections"], 1);
    let path = format!("/attendance/sheet/export?month={}", base.format("%Y-%m"));
    let bytes = f
        .admin
        .get(f.app.url(&path))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    let part = |name: &str| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let mut out = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        out
    };
    let strings = part("xl/sharedStrings.xml");
    assert!(strings.contains("待簽核補打卡") && strings.contains("已更正"));
    assert!(part("xl/worksheets/sheet1.xml").contains("<c r=\"N7\"><v>1</v></c>"));
}
