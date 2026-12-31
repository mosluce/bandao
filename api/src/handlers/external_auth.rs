//! Admin endpoints for configuring external-database App-user auth:
//! `PUT /orgs/me/external-auth` (set auth source + connection/query config) and
//! `POST /orgs/me/external-auth/test-login` (dry-run the full provider flow),
//! plus the query-builder helpers: `databases` / `tables` / `columns` (browse the
//! external database structure) and `preview-query` (generated SQL, no
//! connection). All are admin-only and scoped to `current_org`.

use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};

use crate::auth::extractor::RequireAdmin;
use crate::auth::providers::{self, AuthProviderError, mssql::MssqlProvider, query_builder};
use crate::domain::{EncryptMode, ExternalAuthConfig, Org, OrgAuthSource, QueryBuilder};
use crate::error::{ApiError, ApiResult};
use crate::handlers::auth::OrgDto;
use crate::state::AppState;

/// Connection settings as submitted by an admin. `password` is write-only:
/// `Some` replaces the stored password; `None` keeps the existing one, but only
/// while host, port, and username are unchanged (see [`resolve_password`]).
#[derive(Deserialize)]
pub struct ConnectionInput {
    pub driver: String,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    /// Transport encryption; absent → `Optional`.
    #[serde(default)]
    pub encrypt: EncryptMode,
    /// Trust an otherwise-invalid server cert; absent → `true`.
    #[serde(default = "default_trust_server_certificate")]
    pub trust_server_certificate: bool,
}

/// Connection plus query settings. With `query_builder` the queries and column
/// names are generated and any submitted ones are ignored; without it they are
/// taken as written.
#[derive(Deserialize)]
pub struct ExternalAuthInput {
    #[serde(flatten)]
    pub connection: ConnectionInput,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub key_col: String,
    #[serde(default)]
    pub display_col: String,
    /// Unparameterized "list everyone" query for `POST
    /// /orgs/me/external-auth/sync`. Absent → manual sync stays unavailable.
    #[serde(default)]
    pub list_query: Option<String>,
    #[serde(default)]
    pub query_builder: Option<QueryBuilder>,
}

fn default_trust_server_certificate() -> bool {
    true
}

#[derive(Deserialize)]
pub struct ConfigureRequest {
    pub auth_source: OrgAuthSource,
    #[serde(default)]
    pub external_auth: Option<ExternalAuthInput>,
}

/// `PUT /orgs/me/external-auth` — set the Org's auth source and, when switching
/// to / editing `external_db`, its connection + query config. Switching to
/// `internal` keeps any stored config so switching back restores it.
pub async fn configure(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<ConfigureRequest>,
) -> ApiResult<Json<OrgDto>> {
    let org = state
        .db
        .orgs
        .find_by_id(active.org_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let external_config: Option<ExternalAuthConfig> = match req.auth_source {
        OrgAuthSource::ExternalDb => match req.external_auth {
            // New / edited config: validate, encrypt the password (or keep the
            // stored one), persist.
            Some(input) => Some(build_config(&state, &org, input)?),
            // Switch to external using the already-stored config — require one
            // and re-validate it.
            None => {
                let existing = org.external_auth().ok_or_else(|| {
                    ApiError::Validation("external_auth configuration is required".to_string())
                })?;
                providers::validate_query_settings(
                    &existing.driver,
                    &existing.query,
                    &existing.key_col,
                    &existing.display_col,
                )
                .map_err(ApiError::Validation)?;
                None
            }
        },
        // Going internal: just flip the source, leave any stored config intact.
        OrgAuthSource::Internal => None,
    };

    let updated = state
        .db
        .orgs
        .set_auth_config(active.org_id, req.auth_source, external_config.as_ref())
        .await?;
    Ok(Json(OrgDto::from_org_as_admin(&updated)))
}

#[derive(Deserialize)]
pub struct TestLoginRequest {
    pub external_auth: ExternalAuthInput,
    pub test_account: String,
    pub test_password: String,
}

/// Shape of the dry-run result. `connected` distinguishes a working
/// configuration that simply didn't match the test credentials (`matched:
/// false`) from a broken one (`connected: false` + `error`).
#[derive(Debug, Serialize)]
pub struct TestLoginResponse {
    pub connected: bool,
    pub matched: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// `POST /orgs/me/external-auth/test-login` — run the full provider flow against
/// the submitted config with test credentials, returning the resolved identity
/// or a specific diagnostic. Creates NO session and NO shadow user; the test
/// password is never persisted or logged.
pub async fn test_login(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<TestLoginRequest>,
) -> ApiResult<Json<TestLoginResponse>> {
    let org = state
        .db
        .orgs
        .find_by_id(active.org_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let cfg = build_config(&state, &org, req.external_auth)?;
    let provider = MssqlProvider::new(
        state.db.app_users.clone(),
        active.org_id,
        cfg,
        state.config.clone(),
    );

    // `resolve_identity` runs connect + query + column resolution WITHOUT
    // touching the database (no upsert, no session).
    match provider
        .resolve_identity(&req.test_account, &req.test_password)
        .await
    {
        Ok(Some(identity)) => Ok(Json(TestLoginResponse {
            connected: true,
            matched: true,
            external_key: Some(identity.external_key),
            display_name: Some(identity.display_name),
            error: None,
        })),
        Ok(None) => Ok(Json(TestLoginResponse {
            connected: true,
            matched: false,
            external_key: None,
            display_name: None,
            error: None,
        })),
        Err(providers::AuthProviderError::InvalidCredentials) => Ok(Json(TestLoginResponse {
            connected: true,
            matched: false,
            external_key: None,
            display_name: None,
            error: None,
        })),
        Err(providers::AuthProviderError::Unavailable(msg)) => Ok(Json(TestLoginResponse {
            connected: false,
            matched: false,
            external_key: None,
            display_name: None,
            error: Some(msg),
        })),
    }
}

#[derive(Debug, Serialize)]
pub struct SkippedRow {
    pub row_index: usize,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct SyncResponse {
    pub total_rows: usize,
    pub created: usize,
    pub updated: usize,
    pub skipped: Vec<SkippedRow>,
}

/// `POST /orgs/me/external-auth/sync` — admin-only, scoped to `current_org`,
/// available only when `current_org.auth_source == external_db`. Runs the
/// Org's stored `list_query` and upserts a shadow `AppUser` per resolved
/// row — see the `external-db-auth` spec's "Admin can manually sync the
/// external user roster" requirement for the exact create/update/skip
/// semantics. Does NOT touch `last_login_at` and does NOT modify or remove
/// any local user absent from the result.
pub async fn sync(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
) -> ApiResult<Json<SyncResponse>> {
    let org = state
        .db
        .orgs
        .find_by_id(active.org_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !matches!(org.auth_source(), OrgAuthSource::ExternalDb) {
        return Err(ApiError::ExternalAuthNotEnabled);
    }
    let cfg = org.external_auth().ok_or_else(|| {
        ApiError::Validation("external_auth configuration is required".to_string())
    })?;
    let list_query = cfg
        .list_query
        .clone()
        .filter(|q| !q.trim().is_empty())
        .ok_or_else(|| ApiError::Validation("list_query is not configured".to_string()))?;

    let provider = MssqlProvider::new(
        state.db.app_users.clone(),
        active.org_id,
        cfg,
        state.config.clone(),
    );
    let rows = provider.list_identities(&list_query).await.map_err(|e| {
        let msg = match e {
            providers::AuthProviderError::Unavailable(msg) => msg,
            // list_identities takes no credentials, so this arm shouldn't be
            // reachable — handled instead of panicking, in case that ever
            // changes.
            providers::AuthProviderError::InvalidCredentials => {
                "unexpected credential error during sync".to_string()
            }
        };
        ApiError::ExternalAuthSyncFailed(msg)
    })?;

    let mut created = 0usize;
    let mut updated = 0usize;
    let mut skipped = Vec::new();
    for (row_index, row) in rows.iter().enumerate() {
        let Some(external_key) = row.external_key.as_deref().filter(|k| !k.trim().is_empty())
        else {
            skipped.push(SkippedRow {
                row_index,
                reason: "key column is empty or null".to_string(),
            });
            continue;
        };
        let display_name = row.display_name.as_deref().unwrap_or(external_key);
        match state
            .db
            .app_users
            .sync_upsert_shadow(active.org_id, external_key, display_name)
            .await?
        {
            crate::db::SyncUpsertOutcome::Created => created += 1,
            crate::db::SyncUpsertOutcome::Updated => updated += 1,
        }
    }

    Ok(Json(SyncResponse {
        total_rows: rows.len(),
        created,
        updated,
        skipped,
    }))
}

#[derive(Deserialize)]
pub struct StructureRequest {
    pub external_auth: ConnectionInput,
}

#[derive(Deserialize)]
pub struct ColumnsRequest {
    pub external_auth: ConnectionInput,
    pub schema: String,
    pub table: String,
}

/// Structure listing. As with test-login, a connection problem is a diagnostic
/// (`connected: false` + `error`), not a failed request.
#[derive(Debug, Serialize)]
pub struct StructureResponse<T> {
    pub connected: bool,
    pub items: Vec<T>,
    /// The external database has more items than were returned.
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T> StructureResponse<T> {
    fn from_result(result: Result<(Vec<T>, bool), AuthProviderError>) -> Self {
        match result {
            Ok((items, truncated)) => Self {
                connected: true,
                items,
                truncated,
                error: None,
            },
            Err(e) => Self {
                connected: false,
                items: Vec::new(),
                truncated: false,
                error: Some(match e {
                    AuthProviderError::Unavailable(msg) => msg,
                    AuthProviderError::InvalidCredentials => "connection refused".to_string(),
                }),
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TableKind {
    Table,
    View,
}

#[derive(Debug, Serialize)]
pub struct TableDto {
    pub schema: String,
    pub name: String,
    pub kind: TableKind,
}

#[derive(Debug, Serialize)]
pub struct ColumnDto {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    /// Usable as the account, password, key, or display column.
    pub identity: bool,
    /// Usable in a filter condition.
    pub filterable: bool,
}

/// `POST /orgs/me/external-auth/databases`
pub async fn list_databases(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<StructureRequest>,
) -> ApiResult<Json<StructureResponse<String>>> {
    let provider = structure_provider(&state, active.org_id, req.external_auth).await?;
    let result = provider.list_databases().await.map(|names| (names, false));
    Ok(Json(StructureResponse::from_result(result)))
}

/// `POST /orgs/me/external-auth/tables`
pub async fn list_tables(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<StructureRequest>,
) -> ApiResult<Json<StructureResponse<TableDto>>> {
    let provider = structure_provider(&state, active.org_id, req.external_auth).await?;
    let result = provider.list_tables().await.map(|list| {
        let tables = list.tables.into_iter().map(|t| TableDto {
            schema: t.schema,
            name: t.name,
            kind: if t.is_view {
                TableKind::View
            } else {
                TableKind::Table
            },
        });
        (tables.collect(), list.truncated)
    });
    Ok(Json(StructureResponse::from_result(result)))
}

/// `POST /orgs/me/external-auth/columns`
pub async fn list_columns(
    State(state): State<AppState>,
    RequireAdmin(active): RequireAdmin,
    Json(req): Json<ColumnsRequest>,
) -> ApiResult<Json<StructureResponse<ColumnDto>>> {
    let provider = structure_provider(&state, active.org_id, req.external_auth).await?;
    let result = provider
        .list_columns(&req.schema, &req.table)
        .await
        .map(|columns| {
            let columns = columns.into_iter().map(|c| ColumnDto {
                identity: query_builder::is_identity(&c.data_type),
                filterable: query_builder::is_filterable(&c.data_type),
                name: c.name,
                data_type: c.data_type,
                nullable: c.nullable,
            });
            (columns.collect(), false)
        });
    Ok(Json(StructureResponse::from_result(result)))
}

#[derive(Debug, Deserialize)]
pub struct PreviewQueryRequest {
    pub query_builder: QueryBuilder,
}

#[derive(Debug, Serialize)]
pub struct PreviewQueryResponse {
    pub query: String,
    pub list_query: String,
    pub key_col: String,
    pub display_col: String,
}

/// `POST /orgs/me/external-auth/preview-query` — the SQL that saving this
/// selection would store. Never connects to the external database.
pub async fn preview_query(
    RequireAdmin(_): RequireAdmin,
    Json(req): Json<PreviewQueryRequest>,
) -> ApiResult<Json<PreviewQueryResponse>> {
    let generated = query_builder::generate(&req.query_builder).map_err(ApiError::Validation)?;
    Ok(Json(PreviewQueryResponse {
        query: generated.query,
        list_query: generated.list_query,
        key_col: generated.key_col,
        display_col: generated.display_col,
    }))
}

async fn structure_provider(
    state: &AppState,
    org_id: bson::oid::ObjectId,
    connection: ConnectionInput,
) -> ApiResult<MssqlProvider> {
    let org = state
        .db
        .orgs
        .find_by_id(org_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    providers::validate_driver(&connection.driver).map_err(ApiError::Validation)?;
    let config = connection_config(state, &org, connection)?;
    Ok(MssqlProvider::new(
        state.db.app_users.clone(),
        org_id,
        config,
        state.config.clone(),
    ))
}

/// Validate the submitted settings and resolve an [`ExternalAuthConfig`],
/// generating the queries when a `query_builder` was submitted.
fn build_config(
    state: &AppState,
    org: &Org,
    input: ExternalAuthInput,
) -> ApiResult<ExternalAuthConfig> {
    let driver = &input.connection.driver;
    let (query, list_query, key_col, display_col) = match &input.query_builder {
        Some(selection) => {
            let g = query_builder::generate(selection).map_err(ApiError::Validation)?;
            (g.query, Some(g.list_query), g.key_col, g.display_col)
        }
        None => (
            input.query,
            input.list_query,
            input.key_col,
            input.display_col,
        ),
    };
    providers::validate_query_settings(driver, &query, &key_col, &display_col)
        .map_err(ApiError::Validation)?;
    if let Some(list_query) = &list_query {
        providers::validate_list_query_settings(driver, list_query)
            .map_err(ApiError::Validation)?;
    }

    Ok(ExternalAuthConfig {
        query,
        list_query,
        key_col,
        display_col,
        query_builder: input.query_builder,
        ..connection_config(state, org, input.connection)?
    })
}

/// Connection half of an [`ExternalAuthConfig`]; the query fields are blank.
fn connection_config(
    state: &AppState,
    org: &Org,
    input: ConnectionInput,
) -> ApiResult<ExternalAuthConfig> {
    let password_encrypted = resolve_password(state, org, &input)?;
    Ok(ExternalAuthConfig {
        driver: input.driver,
        host: input.host,
        port: input.port,
        database: input.database,
        username: input.username,
        password_encrypted,
        query: String::new(),
        key_col: String::new(),
        display_col: String::new(),
        encrypt: input.encrypt,
        trust_server_certificate: input.trust_server_certificate,
        list_query: None,
        query_builder: None,
    })
}

/// Encrypt a freshly-supplied password or reuse the stored ciphertext. The
/// stored one is only reused for the target it was entered for; otherwise an
/// admin who never knew it could have it sent to a server they control.
fn resolve_password(state: &AppState, org: &Org, input: &ConnectionInput) -> ApiResult<String> {
    if let Some(password) = &input.password {
        return state.config.secret_box()?.encrypt(password);
    }
    let stored = org
        .external_auth()
        .filter(|c| !c.password_encrypted.is_empty())
        .ok_or_else(|| ApiError::Validation("connection password is required".to_string()))?;
    if stored.host != input.host || stored.port != input.port || stored.username != input.username {
        return Err(ApiError::Validation(
            "connection password must be entered again after changing host, port, or username"
                .to_string(),
        ));
    }
    Ok(stored.password_encrypted)
}
