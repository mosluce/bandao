//! Point-and-click query builder: structure browsing, SQL generation, and the
//! stored-password rule. The end-to-end test runs against a real MSSQL
//! container — same arm64 emulation caveat as `external_auth_login.rs`.

mod common;

use common::TestApp;
use reqwest::{Client as HttpClient, StatusCode};
use serde_json::{Value, json};
use serial_test::serial;
use testcontainers::runners::AsyncRunner;
use testcontainers_modules::mssql_server::MssqlServer;
use tiberius::{AuthMethod, Client, Config as TiberiusConfig};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::compat::TokioAsyncWriteCompatExt;

async fn mssql_client(host: &str, port: u16) -> Client<tokio_util::compat::Compat<TcpStream>> {
    let mut cfg = TiberiusConfig::new();
    cfg.host(host);
    cfg.port(port);
    cfg.authentication(AuthMethod::sql_server(
        "sa",
        MssqlServer::DEFAULT_SA_PASSWORD,
    ));
    cfg.trust_cert();
    let tcp = TcpStream::connect(cfg.get_addr()).await.unwrap();
    tcp.set_nodelay(true).unwrap();
    Client::connect(cfg, tcp.compat_write()).await.unwrap()
}

fn column(name: &str, data_type: &str) -> Value {
    json!({ "name": name, "data_type": data_type })
}

fn selection() -> Value {
    json!({
        "schema": "dbo",
        "table": "staff list",
        "account": column("acct", "varchar"),
        "password": column("pwd", "varchar"),
        "key": column("emp_no", "char"),
        "display": column("na]me", "nvarchar"),
        "filters": [
            { "column": column("active", "bit"), "op": "eq", "values": ["1"] },
            { "column": column("dept", "nvarchar"), "op": "ne", "values": ["O'Brien"] },
        ],
    })
}

fn connection(host: &str, port: u16) -> Value {
    json!({
        "driver": "mssql", "host": host, "port": port, "database": "hr",
        "username": "sa", "password": MssqlServer::DEFAULT_SA_PASSWORD,
    })
}

fn with(mut base: Value, key: &str, value: Value) -> Value {
    base[key] = value;
    base
}

fn without(mut base: Value, key: &str) -> Value {
    base.as_object_mut().unwrap().remove(key);
    base
}

async fn post(app: &TestApp, client: &HttpClient, path: &str, body: Value) -> (StatusCode, Value) {
    let resp = client.post(app.url(path)).json(&body).send().await.unwrap();
    let status = resp.status();
    (status, resp.json().await.unwrap_or(Value::Null))
}

async fn configure(
    app: &TestApp,
    client: &HttpClient,
    external_auth: Value,
) -> (StatusCode, Value) {
    let body = json!({ "auth_source": "external_db", "external_auth": external_auth });
    post(app, client, "/orgs/me/external-auth", body).await
}

#[tokio::test]
async fn preview_matches_what_is_saved_and_manual_mode_clears_the_selection() {
    let app = TestApp::spawn().await;
    let (admin, _) = app.register_admin("admin@example.com", "Acme").await;

    let (status, preview) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/preview-query",
        json!({ "query_builder": selection() }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");

    // Submitted query text is ignored when a selection is present.
    let input = with(
        connection("db.example.local", 1433),
        "query_builder",
        selection(),
    );
    let input = with(input, "query", json!("SELECT 1"));
    let (status, org) = configure(&app, &admin, input).await;
    assert_eq!(status, StatusCode::OK, "{org}");
    let saved = &org["external_auth"];
    for field in ["query", "list_query", "key_col", "display_col"] {
        assert_eq!(saved[field], preview[field], "{field}");
    }
    assert_eq!(saved["query_builder"]["table"], "staff list");
    assert_eq!(saved["query_builder"]["password_case_sensitive"], true);
    assert_eq!(saved["query_builder"]["filters"][0]["op"], "eq");

    let manual = json!({
        "driver": "mssql", "host": "db.example.local", "port": 1433, "database": "hr",
        "username": "sa",
        "query": "SELECT id, name FROM staff WHERE a=@account AND p=@password",
        "key_col": "id", "display_col": "name",
    });
    let (status, org) = configure(&app, &admin, manual).await;
    assert_eq!(status, StatusCode::OK, "{org}");
    assert!(org["external_auth"].get("query_builder").is_none(), "{org}");
    assert!(org["external_auth"].get("list_query").is_none(), "{org}");
}

#[tokio::test]
async fn invalid_selections_are_rejected() {
    let app = TestApp::spawn().await;
    let (admin, _) = app.register_admin("admin@example.com", "Acme").await;
    let injected = json!([{ "column": column("n", "int"), "op": "eq", "values": ["1 OR 1=1"] }]);
    for bad in [
        with(selection(), "filters", injected),
        with(selection(), "key", column("photo", "image")),
        with(selection(), "table", json!("t@account")),
    ] {
        let preview = json!({ "query_builder": bad });
        let (status, err) = post(
            &app,
            &admin,
            "/orgs/me/external-auth/preview-query",
            preview,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{err}");
        assert_eq!(err["error"]["code"], "VALIDATION");

        let input = with(connection("db.example.local", 1433), "query_builder", bad);
        assert_eq!(
            configure(&app, &admin, input).await.0,
            StatusCode::BAD_REQUEST
        );
    }
}

#[tokio::test]
async fn members_cannot_use_the_builder_endpoints() {
    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    let code = body["current_org"]["code"].as_str().unwrap().to_string();
    let (member, _) = app
        .register_member(&admin, "member@example.com", &code)
        .await;
    let body = json!({
        "external_auth": connection("127.0.0.1", 1),
        "schema": "dbo", "table": "t", "query_builder": selection(),
    });
    for path in ["databases", "tables", "columns", "preview-query"] {
        let path = format!("/orgs/me/external-auth/{path}");
        let (status, err) = post(&app, &member, &path, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}: {err}");
    }
}

#[tokio::test]
async fn stored_password_is_only_reused_for_its_original_target() {
    let app = TestApp::spawn().await;
    let (admin, _) = app.register_admin("admin@example.com", "Acme").await;
    let base = with(
        connection("db.example.local", 1433),
        "query_builder",
        selection(),
    );
    assert_eq!(
        configure(&app, &admin, base.clone()).await.0,
        StatusCode::OK
    );

    let base = without(base, "password");
    assert_eq!(
        configure(&app, &admin, base.clone()).await.0,
        StatusCode::OK,
        "same target keeps the stored password"
    );

    // A listener stands in for a server the caller controls.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let elsewhere = with(
        with(base.clone(), "host", json!("127.0.0.1")),
        "port",
        json!(port),
    );
    for changed in [
        elsewhere,
        with(base.clone(), "port", json!(1434)),
        with(base, "username", json!("other")),
    ] {
        assert_eq!(
            configure(&app, &admin, changed.clone()).await.0,
            StatusCode::BAD_REQUEST
        );
        let body = json!({
            "external_auth": changed, "schema": "dbo", "table": "t",
            "test_account": "a", "test_password": "b",
        });
        for path in ["test-login", "databases", "tables", "columns"] {
            let path = format!("/orgs/me/external-auth/{path}");
            let (status, err) = post(&app, &admin, &path, body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {err}");
            assert_eq!(err["error"]["code"], "VALIDATION");
        }
    }
    let attempt = tokio::time::timeout(std::time::Duration::from_millis(200), listener.accept());
    assert!(attempt.await.is_err(), "no connection may be opened");
}

#[tokio::test]
#[serial(mssql)]
async fn builder_browses_authenticates_and_syncs() {
    let mssql = MssqlServer::default()
        .with_accept_eula()
        .start()
        .await
        .expect("start mssql container");
    let host = mssql.get_host().await.unwrap().to_string();
    let port = mssql.get_host_port_ipv4(1433).await.unwrap();

    let mut db = mssql_client(&host, port).await;
    for sql in [
        "CREATE DATABASE hr",
        "USE hr",
        "CREATE TYPE dbo.person_name FROM NVARCHAR(50)",
        "CREATE TABLE [staff list] (emp_no CHAR(10), acct VARCHAR(50), pwd VARCHAR(50), \
         [na]]me] dbo.person_name, active BIT NOT NULL, dept NVARCHAR(50), hired DATETIME, \
         grade DECIMAL(5,2), photo IMAGE, note VARCHAR(50))",
        "INSERT INTO [staff list] VALUES \
         ('E001', 'wang', 'Abc123', N'王小明', 1, N'IT', '20240105 09:00', 1.5, NULL, '5%_off'), \
         ('E002', 'chen', 'Abc123', N'陳小華', 0, N'IT', '20240105', 1.5, NULL, '5xxoff'), \
         ('E003', 'lee', 'Abc123', N'李小美', 1, N'O''Brien', '20200105', 2.5, NULL, NULL)",
    ] {
        db.simple_query(sql)
            .await
            .unwrap()
            .into_results()
            .await
            .unwrap();
    }
    db.simple_query("CREATE VIEW active_staff AS SELECT acct FROM [staff list] WHERE active = 1")
        .await
        .unwrap()
        .into_results()
        .await
        .unwrap();

    let app = TestApp::spawn().await;
    let (admin, body) = app.register_admin("admin@example.com", "Acme").await;
    let code = body["current_org"]["code"].as_str().unwrap().to_string();
    let conn = connection(&host, port);

    // Browse: databases need no database name.
    let blank = with(conn.clone(), "database", json!(""));
    let (status, dbs) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/databases",
        json!({ "external_auth": blank }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{dbs}");
    assert_eq!(dbs["connected"], true, "{dbs}");
    assert_eq!(
        dbs["items"][0], "hr",
        "user databases come before system ones"
    );

    let (_, tables) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/tables",
        json!({ "external_auth": conn }),
    )
    .await;
    assert_eq!(
        tables["items"],
        json!([
            { "schema": "dbo", "name": "active_staff", "kind": "view" },
            { "schema": "dbo", "name": "staff list", "kind": "table" },
        ]),
        "{tables}"
    );
    assert_eq!(tables["truncated"], false);

    let (_, columns) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/columns",
        json!({ "external_auth": conn, "schema": "dbo", "table": "staff list" }),
    )
    .await;
    let find = |name: &str| {
        columns["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("missing {name}: {columns}"))
    };
    assert_eq!(
        find("na]me")["data_type"],
        "nvarchar",
        "alias types resolve to their base type"
    );
    assert_eq!(find("active")["nullable"], false);
    assert_eq!(find("emp_no")["identity"], true);
    assert_eq!(find("hired")["identity"], false);
    assert_eq!(find("hired")["filterable"], true);
    assert_eq!(find("photo")["filterable"], false);

    // A rejected login is a diagnostic that never echoes the password.
    let bad = with(conn.clone(), "password", json!("wrong-Passw0rd"));
    let (status, failed) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/tables",
        json!({ "external_auth": bad }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(failed["connected"], false);
    assert!(!failed["error"].as_str().unwrap().contains("wrong-Passw0rd"));

    // Every operator and literal kind executes, matching only E001.
    let filters = json!([
        { "column": column("note", "varchar"), "op": "contains", "values": ["%_"] },
        { "column": column("note", "varchar"), "op": "starts_with", "values": ["5%"] },
        { "column": column("hired", "datetime"), "op": "gte", "values": ["2024-01-05T09:00"] },
        { "column": column("hired", "datetime"), "op": "lt", "values": ["2024-01-06"] },
        { "column": column("grade", "decimal"), "op": "in", "values": ["1.5", "9"] },
        { "column": column("grade", "decimal"), "op": "gt", "values": ["1"] },
        { "column": column("grade", "decimal"), "op": "lte", "values": ["1.50"] },
        { "column": column("dept", "nvarchar"), "op": "is_not_null" },
        { "column": column("photo", "varchar"), "op": "is_null" },
    ]);
    let input = with(
        conn.clone(),
        "query_builder",
        with(selection(), "filters", filters),
    );
    let (_, tested) = post(
        &app,
        &admin,
        "/orgs/me/external-auth/test-login",
        json!({ "external_auth": input, "test_account": "wang", "test_password": "Abc123" }),
    )
    .await;
    assert_eq!(tested["matched"], true, "{tested}");
    assert_eq!(
        tested["external_key"], "E001",
        "char padding must be trimmed"
    );
    assert_eq!(tested["display_name"], "王小明");

    // Save, then log in and sync through the unchanged execution path.
    let input = with(conn.clone(), "query_builder", selection());
    let (status, org) = configure(&app, &admin, input.clone()).await;
    assert_eq!(status, StatusCode::OK, "{org}");
    let login = async |user: &str, password: &str| {
        let body = json!({ "org_code": code, "username": user, "password": password });
        post(&app, &app.client, "/app/auth/login", body).await
    };
    let (status, ok) = login("wang", "Abc123").await;
    assert_eq!(status, StatusCode::OK, "{ok}");
    assert_eq!(ok["user"]["external_key"], "E001");
    for (user, password, why) in [
        ("wang", "abc123", "password case differs"),
        ("chen", "Abc123", "inactive"),
        ("lee", "Abc123", "excluded department"),
    ] {
        assert_eq!(
            login(user, password).await.0,
            StatusCode::UNAUTHORIZED,
            "{why}"
        );
    }

    let (status, synced) = post(&app, &admin, "/orgs/me/external-auth/sync", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{synced}");
    assert_eq!(synced["total_rows"], 1, "{synced}");
    assert_eq!(synced["updated"], 1, "sync resolves the same key as login");

    // Opting out of case sensitivity follows the database collation.
    let relaxed = with(selection(), "password_case_sensitive", json!(false));
    let input = with(input, "query_builder", relaxed);
    assert_eq!(configure(&app, &admin, input).await.0, StatusCode::OK);
    assert_eq!(login("wang", "abc123").await.0, StatusCode::OK);
}
