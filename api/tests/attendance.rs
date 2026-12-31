//! `/attendance/*` against a real MongoDB. Rule-level coverage lives in
//! `services::attendance`; these tests cover wiring, scoping, persistence,
//! and the export.

mod common;

use bandao_api::domain::{
    CheckinEventType, EventInitiatorKind, EventLocation, EventSource, GeoPoint,
};
use bson::DateTime as BsonDateTime;
use bson::oid::ObjectId;
use common::TestApp;
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};

async fn call(
    app: &TestApp,
    client: &Client,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = client.request(method, app.url(path));
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status();
    let bytes = resp.bytes().await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn enable(app: &TestApp, admin: &Client) {
    let (status, body) = call(
        app,
        admin,
        Method::PATCH,
        "/orgs/me/settings",
        Some(json!({ "attendance_enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["attendance"]["enabled"], true);
}

fn schedule() -> Value {
    json!({
        "weekdays": [1, 2, 3, 4, 5],
        "start": "09:00",
        "end": "18:00",
        "break_start": "12:00",
        "break_end": "13:00",
    })
}

async fn put_org_schedule(app: &TestApp, admin: &Client) -> Value {
    let (status, body) = call(
        app,
        admin,
        Method::PUT,
        "/attendance/schedules",
        Some(json!({ "effective_from": "2025-01-01", "schedule": schedule() })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn clock(app: &TestApp, org: &str, user: &str, kind: CheckinEventType, at: &str) {
    let at = BsonDateTime::parse_rfc3339_str(at).unwrap();
    let user = ObjectId::parse_str(user).unwrap();
    app.db()
        .checkin_events
        .create(
            ObjectId::parse_str(org).unwrap(),
            user,
            kind,
            at,
            at,
            EventSource::App,
            EventInitiatorKind::AppUser,
            user,
            EventLocation {
                coordinates: GeoPoint { lat: 0.0, lng: 0.0 },
                accuracy_meters: None,
                region_name: None,
                manual_label: None,
            },
            None,
        )
        .await
        .unwrap();
}

fn row<'a>(sheet: &'a Value, user: &str) -> Option<&'a Value> {
    sheet["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user"]["id"] == user)
}

const ENDPOINTS: [(&str, &str); 10] = [
    ("GET", "/attendance/schedules"),
    ("PUT", "/attendance/schedules"),
    ("DELETE", "/attendance/schedules/000000000000000000000000"),
    ("GET", "/attendance/calendar?year=2026"),
    ("PUT", "/attendance/calendar/2026-01-01"),
    ("DELETE", "/attendance/calendar/2026-01-01"),
    ("GET", "/attendance/users"),
    ("PATCH", "/attendance/users/000000000000000000000000"),
    ("GET", "/attendance/sheet?month=2026-01"),
    ("GET", "/attendance/sheet/export?month=2026-01"),
];

fn valid_body(method: &str, path: &str) -> Option<Value> {
    match (method, path) {
        ("PUT", "/attendance/schedules") => {
            Some(json!({ "effective_from": "2026-01-01", "schedule": schedule() }))
        }
        ("PUT", _) => Some(json!({ "kind": "day_off" })),
        ("PATCH", _) => Some(json!({})),
        _ => None,
    }
}

#[tokio::test]
async fn endpoints_require_the_feature_and_the_admin_role() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    assert_eq!(body["current_org"]["attendance"]["enabled"], false);
    let code = body["current_org"]["code"].as_str().unwrap();
    let (member, _) = app
        .register_member(&admin, "member@example.com", code)
        .await;

    for (method, path) in ENDPOINTS {
        let verb: Method = method.parse().unwrap();
        let (status, body) = call(&app, &admin, verb, path, valid_body(method, path)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(
            body["error"]["code"], "ATTENDANCE_DISABLED",
            "{method} {path}"
        );
    }

    enable(&app, &admin).await;
    for (method, path) in ENDPOINTS {
        let verb: Method = method.parse().unwrap();
        let (status, body) = call(&app, &member, verb, path, valid_body(method, path)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(body["error"]["code"], "FORBIDDEN", "{method} {path}");
    }
}

#[tokio::test]
async fn toggle_ignores_the_on_duty_lock_and_keeps_configuration() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    let code = body["current_org"]["code"].as_str().unwrap();
    let created = app.create_app_user(&admin, "alice", "Alice").await;
    let password = created["initial_password"].as_str().unwrap();
    let (phone, login) = app.app_login(code, "alice", password).await;
    let token = login["token"].as_str().unwrap();
    // Clear the forced password change so the check-in below is accepted.
    let changed = app
        .app_post(&phone, token, "/app/me/password")
        .json(&json!({ "current_password": password, "new_password": "hunter2hunter2" }))
        .send()
        .await
        .unwrap();
    assert!(changed.status().is_success());
    let on_duty = app
        .submit_checkin_event(
            &phone,
            token,
            "clock_in",
            25.0,
            121.5,
            "2026-01-05T01:00:00Z",
        )
        .await;
    assert_eq!(on_duty.status(), StatusCode::CREATED);

    enable(&app, &admin).await;
    put_org_schedule(&app, &admin).await;
    for flag in [false, true] {
        let (status, _) = call(
            &app,
            &admin,
            Method::PATCH,
            "/orgs/me/settings",
            Some(json!({ "attendance_enabled": flag })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (_, versions) = call(&app, &admin, Method::GET, "/attendance/schedules", None).await;
    assert_eq!(versions.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn schedules_upsert_by_target_and_date_then_delete() {
    let app = TestApp::spawn().await;
    let (admin, _) = app.register_admin("admin@example.com", "Acme").await;
    enable(&app, &admin).await;
    let created = app.create_app_user(&admin, "alice", "Alice").await;
    let alice = created["user"]["id"].as_str().unwrap();

    let first = put_org_schedule(&app, &admin).await;
    assert_eq!(first["schedule"]["early_clock_in_minutes"], 120);
    assert_eq!(first["schedule"]["late_count_from"], "start");
    let again = put_org_schedule(&app, &admin).await;
    assert_eq!(first["id"], again["id"]);

    for body in [
        json!({ "app_user_id": alice, "effective_from": "2025-01-01", "schedule": schedule() }),
        json!({ "app_user_id": alice, "effective_from": "2025-02-01", "schedule": null }),
    ] {
        let (status, _) = call(
            &app,
            &admin,
            Method::PUT,
            "/attendance/schedules",
            Some(body),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (_, versions) = call(&app, &admin, Method::GET, "/attendance/schedules", None).await;
    assert_eq!(versions.as_array().unwrap().len(), 3);

    let path = format!("/attendance/schedules/{}", first["id"].as_str().unwrap());
    let (status, _) = call(&app, &admin, Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&app, &admin, Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invalid_input_is_rejected() {
    let app = TestApp::spawn().await;
    let (admin, _) = app.register_admin("admin@example.com", "Acme").await;
    enable(&app, &admin).await;
    let created = app.create_app_user(&admin, "alice", "Alice").await;
    let alice = format!(
        "/attendance/users/{}",
        created["user"]["id"].as_str().unwrap()
    );

    let with = |patch: Value| {
        let mut s = schedule();
        for (k, v) in patch.as_object().unwrap() {
            s[k] = v.clone();
        }
        json!({ "effective_from": "2026-01-01", "schedule": s })
    };
    let schedules = [
        with(json!({ "weekdays": [] })),
        with(json!({ "weekdays": [8] })),
        with(json!({ "start": "22:00", "end": "06:00" })),
        with(json!({ "start": "9:00" })),
        with(json!({ "break_end": null })),
        with(json!({ "break_start": "08:00" })),
        with(json!({ "break_start": "09:00", "break_end": "18:00" })),
        with(json!({ "late_grace_minutes": 61 })),
        with(json!({ "early_clock_in_minutes": 241 })),
        json!({ "effective_from": "2026-01-01", "schedule": null }),
        json!({ "effective_from": "2026-1-1", "schedule": schedule() }),
    ];
    let mut cases: Vec<(Method, String, Option<Value>)> = schedules
        .into_iter()
        .map(|b| (Method::PUT, "/attendance/schedules".to_string(), Some(b)))
        .collect();
    cases.extend([
        (
            Method::PUT,
            "/attendance/calendar/2026-02-30".into(),
            Some(json!({ "kind": "day_off" })),
        ),
        (
            Method::PUT,
            "/attendance/calendar/2026-02-03".into(),
            Some(json!({ "kind": "day_off", "name": "x".repeat(61) })),
        ),
        (Method::GET, "/attendance/calendar?year=26".into(), None),
        (
            Method::PATCH,
            alice,
            Some(json!({ "attendance_from": "2026-02-01", "attendance_until": "2026-01-31" })),
        ),
        (Method::GET, "/attendance/sheet?month=2026-13".into(), None),
        (
            Method::GET,
            "/attendance/sheet/export?month=2026".into(),
            None,
        ),
    ]);
    for (method, path, body) in cases {
        let label = format!("{method} {path} {body:?}");
        let (status, response) = call(&app, &admin, method, &path, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{label}");
        assert_eq!(response["error"]["code"], "VALIDATION", "{label}");
    }
}

#[tokio::test]
async fn calendar_and_period_round_trip() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    enable(&app, &admin).await;
    let created = app.create_app_user(&admin, "alice", "Alice").await;
    let alice = format!(
        "/attendance/users/{}",
        created["user"]["id"].as_str().unwrap()
    );

    let day = "/attendance/calendar/2026-01-01";
    for name in ["Holiday", "New Year"] {
        let (status, _) = call(
            &app,
            &admin,
            Method::PUT,
            day,
            Some(json!({ "kind": "day_off", "name": name })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (_, list) = call(
        &app,
        &admin,
        Method::GET,
        "/attendance/calendar?year=2026",
        None,
    )
    .await;
    assert_eq!(
        list,
        json!([{ "date": "2026-01-01", "kind": "day_off", "name": "New Year" }])
    );
    let (_, other) = call(
        &app,
        &admin,
        Method::GET,
        "/attendance/calendar?year=2025",
        None,
    )
    .await;
    assert_eq!(other, json!([]));
    let (status, _) = call(&app, &admin, Method::DELETE, day, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The period stays editable when identities are owned externally.
    let org_id = ObjectId::parse_str(body["current_org"]["id"].as_str().unwrap()).unwrap();
    app.db()
        .orgs
        .set_auth_config(org_id, bandao_api::domain::OrgAuthSource::ExternalDb, None)
        .await
        .unwrap();
    let period = json!({ "attendance_from": "2026-01-05", "attendance_until": "2026-01-20" });
    let (status, _) = call(&app, &admin, Method::PATCH, &alice, Some(period)).await;
    assert_eq!(status, StatusCode::OK);
    // An absent field is left alone; an explicit null clears it.
    let (_, updated) = call(
        &app,
        &admin,
        Method::PATCH,
        &alice,
        Some(json!({ "attendance_until": null })),
    )
    .await;
    assert_eq!(updated["attendance_from"], "2026-01-05");
    assert_eq!(updated["attendance_until"], Value::Null);
}

#[tokio::test]
async fn other_orgs_are_invisible() {
    let app = TestApp::spawn().await;
    let (alpha, _) = app.register_admin("alpha@example.com", "Alpha").await;
    let (beta, _) = app.register_admin("beta@example.com", "Beta").await;
    enable(&app, &alpha).await;
    enable(&app, &beta).await;
    let version = put_org_schedule(&app, &alpha).await;
    let created = app.create_app_user(&alpha, "alice", "Alice").await;
    let alice = created["user"]["id"].as_str().unwrap();

    for (method, path, body) in [
        (
            Method::DELETE,
            format!("/attendance/schedules/{}", version["id"].as_str().unwrap()),
            None,
        ),
        (
            Method::PATCH,
            format!("/attendance/users/{alice}"),
            Some(json!({ "attendance_from": "2026-01-01" })),
        ),
        (
            Method::PUT,
            "/attendance/schedules".to_string(),
            Some(json!({
                "app_user_id": alice, "effective_from": "2026-01-01", "schedule": schedule()
            })),
        ),
    ] {
        let (status, _) = call(&app, &beta, method, &path, body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (_, versions) = call(&app, &beta, Method::GET, "/attendance/schedules", None).await;
    assert_eq!(versions, json!([]));
    let (_, sheet) = call(
        &app,
        &beta,
        Method::GET,
        "/attendance/sheet?month=2026-01",
        None,
    )
    .await;
    assert_eq!(sheet["rows"], json!([]));
    assert_eq!(sheet["has_org_schedule"], false);
}

#[tokio::test]
async fn sheet_reflects_events_late_arrivals_and_disabled_users() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    let org = body["current_org"]["id"].as_str().unwrap();
    enable(&app, &admin).await;
    put_org_schedule(&app, &admin).await;
    let mut ids = Vec::new();
    for name in ["alice", "bob", "carol"] {
        let created = app.create_app_user(&admin, name, name).await;
        ids.push(created["user"]["id"].as_str().unwrap().to_string());
    }
    let [alice, bob, carol] = &ids[..] else {
        unreachable!()
    };
    let (status, _) = call(
        &app,
        &admin,
        Method::PATCH,
        &format!("/attendance/users/{alice}"),
        Some(json!({ "attendance_from": "2026-01-01" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    use CheckinEventType::{ClockIn, ClockOut};
    // Saturday 31 January, closing after midnight on 1 February (Taipei).
    clock(&app, org, alice, ClockIn, "2026-01-31T10:00:00Z").await;
    clock(&app, org, alice, ClockOut, "2026-01-31T17:00:00Z").await;
    clock(&app, org, bob, ClockIn, "2026-01-05T01:00:00Z").await;
    clock(&app, org, bob, ClockOut, "2026-01-05T10:00:00Z").await;
    for id in [bob, carol] {
        let (status, _) = call(
            &app,
            &admin,
            Method::PATCH,
            &format!("/app-users/{id}"),
            Some(json!({ "status": "disabled" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let january = "/attendance/sheet?month=2026-01";
    let (status, sheet) = call(&app, &admin, Method::GET, january, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(sheet["has_org_schedule"], true);
    let a = row(&sheet, alice).unwrap();
    assert_eq!(a["days"].as_array().unwrap().len(), 31);
    assert_eq!(a["days"][30]["worked_minutes"], 420);
    assert_eq!(a["days"][30]["kind"], "day_off");
    // January 2026 has 22 weekdays, none of them attended.
    assert_eq!(a["totals"]["no_record_days"], 22);
    assert_eq!(row(&sheet, bob).unwrap()["totals"]["worked_minutes"], 480);
    assert!(row(&sheet, carol).is_none());

    let (_, february) = call(
        &app,
        &admin,
        Method::GET,
        "/attendance/sheet?month=2026-02",
        None,
    )
    .await;
    assert_eq!(row(&february, alice).unwrap()["totals"]["attended_days"], 0);
    assert!(row(&february, bob).is_none());

    // An offline event synced after the first view shows up on the next one.
    clock(&app, org, alice, ClockIn, "2026-01-06T01:10:00Z").await;
    clock(&app, org, alice, ClockOut, "2026-01-06T10:00:00Z").await;
    let (_, sheet) = call(&app, &admin, Method::GET, january, None).await;
    let totals = &row(&sheet, alice).unwrap()["totals"];
    assert_eq!(totals["no_record_days"], 21);
    assert_eq!(totals["late_minutes"], 10);
}

/// Contents of one entry in an xlsx (zip) archive.
fn xlsx_part(bytes: &[u8], name: &str) -> String {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

#[tokio::test]
async fn export_matches_the_sheet_and_never_writes_formulas() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    let org = body["current_org"]["id"].as_str().unwrap();
    enable(&app, &admin).await;
    put_org_schedule(&app, &admin).await;
    let created = app.create_app_user(&admin, "mallory", "=1+1").await;
    let id = created["user"]["id"].as_str().unwrap();
    clock(
        &app,
        org,
        id,
        CheckinEventType::ClockIn,
        "2026-01-05T01:07:00Z",
    )
    .await;
    clock(
        &app,
        org,
        id,
        CheckinEventType::ClockOut,
        "2026-01-05T10:00:00Z",
    )
    .await;

    let (_, sheet) = call(
        &app,
        &admin,
        Method::GET,
        "/attendance/sheet?month=2026-01",
        None,
    )
    .await;
    let resp = admin
        .get(app.url("/attendance/sheet/export?month=2026-01"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(
        resp.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("bandao-attendance-2026-01.xlsx")
    );
    let bytes = resp.bytes().await.unwrap();

    let strings = xlsx_part(&bytes, "xl/sharedStrings.xml");
    for expected in ["=1+1", "2026-01", "Asia/Taipei", "尚未納入請假"] {
        assert!(strings.contains(expected), "missing {expected}");
    }
    let summary = xlsx_part(&bytes, "xl/worksheets/sheet1.xml");
    let detail = xlsx_part(&bytes, "xl/worksheets/sheet2.xml");
    assert!(!summary.contains("<f>") && !detail.contains("<f>"));

    // Row 7 is the first AppUser: C.. follow the totals in header order.
    let totals = &row(&sheet, id).unwrap()["totals"];
    for (cell, field) in [
        ("C7", "scheduled_days"),
        ("D7", "scheduled_minutes"),
        ("E7", "attended_days"),
        ("F7", "worked_minutes"),
        ("G7", "outside_schedule_minutes"),
        ("H7", "late_count"),
        ("I7", "late_minutes"),
        ("J7", "early_leave_count"),
        ("K7", "early_leave_minutes"),
        ("L7", "missing_clock_outs"),
        ("M7", "no_record_days"),
    ] {
        let expected = format!("<c r=\"{cell}\"><v>{}</v></c>", totals[field]);
        assert!(summary.contains(&expected), "{cell} {field}: {expected}");
    }
    assert_eq!(totals["late_minutes"], 7);
}

/// admin-web is a separate origin, so a method missing from the CORS list
/// breaks every browser call while server-side tests keep passing.
#[tokio::test]
async fn browser_preflight_allows_every_method_in_use() {
    let app = TestApp::spawn_with(|cfg| {
        cfg.allowed_origin = Some("https://admin.example.com".to_string());
    })
    .await;
    for (method, path) in ENDPOINTS {
        let resp = app
            .client
            .request(Method::OPTIONS, app.url(path))
            .header("Origin", "https://admin.example.com")
            .header("Access-Control-Request-Method", method)
            .send()
            .await
            .unwrap();
        let allowed = resp.headers()["access-control-allow-methods"]
            .to_str()
            .unwrap();
        assert!(allowed.split(',').any(|m| m == method), "{method} {path}");
    }
}
