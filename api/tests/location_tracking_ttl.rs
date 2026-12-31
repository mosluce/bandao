//! Location pings are deleted 90 days after they happened, as promised on
//! `/privacy`. See the `location-tracking` spec, "Location pings are
//! persisted with dual timestamps".

mod common;

use std::time::{Duration, SystemTime};

use bson::oid::ObjectId;
use bson::{DateTime, Document, doc};
use common::TestApp;
use mongodb::options::IndexOptions;
use mongodb::{Collection, IndexModel};

const DAY: Duration = Duration::from_secs(24 * 3600);

fn pings(app: &TestApp) -> Collection<Document> {
    app.state.db.database.collection("location_pings")
}

async fn ttl_indexes(app: &TestApp) -> Vec<IndexModel> {
    let mut cursor = pings(app).list_indexes().await.expect("list indexes");
    let mut found = Vec::new();
    while cursor.advance().await.expect("advance index cursor") {
        let index = cursor.deserialize_current().expect("index");
        if index
            .options
            .as_ref()
            .is_some_and(|o| o.expire_after.is_some())
        {
            found.push(index);
        }
    }
    found
}

async fn assert_expected_ttl(app: &TestApp) {
    let found = ttl_indexes(app).await;
    assert_eq!(found.len(), 1, "exactly one TTL index");
    assert_eq!(found[0].keys, doc! { "occurred_at_client": 1 });
    let options = found[0].options.as_ref().unwrap();
    assert_eq!(options.expire_after, Some(90 * DAY));
    assert_eq!(options.name.as_deref(), Some("location_pings_ttl"));
}

async fn replace_ttl(app: &TestApp, key: &str, expire_after: Duration) {
    let coll = pings(app);
    coll.drop_index("location_pings_ttl")
        .await
        .expect("drop ttl");
    coll.create_index(
        IndexModel::builder()
            .keys(doc! { key: 1 })
            .options(
                IndexOptions::builder()
                    .expire_after(expire_after)
                    .name("location_pings_ttl".to_string())
                    .build(),
            )
            .build(),
    )
    .await
    .expect("create outdated ttl");
}

#[tokio::test]
async fn startup_installs_the_ttl_and_is_repeatable() {
    let app = TestApp::spawn().await;
    assert_expected_ttl(&app).await;
    app.state.db.ensure_indexes().await.expect("second startup");
    assert_expected_ttl(&app).await;
}

#[tokio::test]
async fn startup_replaces_an_outdated_definition() {
    let app = TestApp::spawn().await;
    for (key, days) in [("occurred_at_server", 90), ("occurred_at_client", 30)] {
        replace_ttl(&app, key, days * DAY).await;
        app.state.db.ensure_indexes().await.expect("startup");
        assert_expected_ttl(&app).await;
    }
}

#[tokio::test]
async fn expired_pings_are_deleted_and_everything_else_is_kept() {
    let app = TestApp::spawn().await;
    let ago = |days: u32| DateTime::from_system_time(SystemTime::now() - days * DAY);
    let ping = |label: &str, client: u32, server: u32| {
        doc! {
            "label": label,
            "occurred_at_client": ago(client),
            "occurred_at_server": ago(server),
        }
    };
    let mut imported = ping("expired imported", 200, 200);
    imported.insert("legacy_source_id", ObjectId::new());
    pings(&app)
        .insert_many([
            ping("expired live", 91, 91),
            ping("expired late sync", 91, 1),
            imported,
            ping("recent", 89, 89),
        ])
        .await
        .expect("seed pings");
    let events: Collection<Document> = app.state.db.database.collection("checkin_events");
    events
        .insert_one(doc! { "occurred_at_client": ago(200) })
        .await
        .expect("seed event");

    // The TTL monitor defaults to one pass a minute.
    app.state
        .db
        .database
        .client()
        .database("admin")
        .run_command(doc! { "setParameter": 1, "ttlMonitorSleepSecs": 1 })
        .await
        .expect("speed up the ttl monitor");

    let mut left = 4;
    for _ in 0..90 {
        left = pings(&app).count_documents(doc! {}).await.expect("count");
        if left == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(left, 1, "only the recent ping remains");
    let kept = pings(&app)
        .find_one(doc! {})
        .await
        .expect("find")
        .expect("one ping");
    assert_eq!(kept.get_str("label").unwrap(), "recent");
    assert_eq!(events.count_documents(doc! {}).await.expect("count"), 1);
}
