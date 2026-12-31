//! MSSQL-backed external authentication via `tiberius`.
//!
//! The Org supplies a parameterized query template containing `@account` and
//! `@password` placeholders; we translate those to tiberius positional
//! parameters (`@P1` / `@P2`) and bind the caller's credentials — never string
//! interpolation, so injection in the account/password is impossible. A
//! returned row means the credentials matched; we read the configured
//! `key_col` / `display_col` and just-in-time provision a shadow AppUser.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use bson::oid::ObjectId;
use tiberius::{AuthMethod, Client, Config as TiberiusConfig, EncryptionLevel, Row, ToSql};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

use super::{AppAuthProvider, AuthProviderError};
use crate::config::Config;
use crate::db::app_users::AppUserRepository;
use crate::domain::EncryptMode;
use crate::domain::{AppUser, ExternalAuthConfig};

/// Covers DNS, TCP, and the login handshake, so an unresponsive server cannot
/// hold a login request open.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const STRUCTURE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_TABLES: usize = 5000;

pub struct MssqlProvider {
    app_users: AppUserRepository,
    org_id: ObjectId,
    config: ExternalAuthConfig,
    server_config: Arc<Config>,
}

impl MssqlProvider {
    pub fn new(
        app_users: AppUserRepository,
        org_id: ObjectId,
        config: ExternalAuthConfig,
        server_config: Arc<Config>,
    ) -> Self {
        Self {
            app_users,
            org_id,
            config,
            server_config,
        }
    }

    /// Open a connection using the Org's stored config. Shared by
    /// `resolve_identity` (per-login, bound credential params) and
    /// `list_identities` (sync, unparameterized). Errors are `Unavailable`
    /// with a diagnostic suitable for admin-facing surfaces.
    async fn connect(&self) -> Result<Client<Compat<TcpStream>>, AuthProviderError> {
        // Decrypt the connection password. Absent key / bad ciphertext surfaces
        // as unavailable rather than leaking anything.
        let secret = self
            .server_config
            .secret_box()
            .map_err(|_| unavailable("server encryption key is not configured"))?;
        let conn_password = secret
            .decrypt(&self.config.password_encrypted)
            .map_err(|_| unavailable("stored connection password could not be decrypted"))?;

        let mut cfg = TiberiusConfig::new();
        cfg.host(&self.config.host);
        cfg.port(self.config.port);
        // Blank means the account's default database, used before one is chosen.
        if !self.config.database.is_empty() {
            cfg.database(&self.config.database);
        }
        cfg.authentication(AuthMethod::sql_server(
            &self.config.username,
            &conn_password,
        ));
        // Transport encryption is per-Org: legacy on-prem MSSQL often can't do
        // TLS at all (needs Off), so we don't force the tiberius default of
        // Required.
        cfg.encryption(match self.config.encrypt {
            EncryptMode::Off => EncryptionLevel::Off,
            EncryptMode::Optional => EncryptionLevel::On,
            EncryptMode::Required => EncryptionLevel::Required,
        });
        // Only trust an otherwise-invalid (e.g. self-signed) cert when the Org
        // opted in. No effect when encryption is Off.
        if self.config.trust_server_certificate {
            cfg.trust_cert();
        }

        open(cfg).await
    }

    /// Databases the connection account can open, system databases last.
    pub async fn list_databases(&self) -> Result<Vec<String>, AuthProviderError> {
        let rows = self
            .query_structure(
                "SELECT name FROM sys.databases \
                 WHERE state = 0 AND HAS_DBACCESS(name) = 1 \
                 ORDER BY CASE WHEN database_id <= 4 THEN 1 ELSE 0 END, name",
                &[],
            )
            .await?;
        rows.iter().map(|row| text_at(row, 0)).collect()
    }

    pub async fn list_tables(&self) -> Result<TableList, AuthProviderError> {
        // One extra row tells a full list apart from a truncated one.
        let sql = format!(
            "SELECT TOP ({}) s.name, o.name, CASE WHEN o.type = 'V' THEN 1 ELSE 0 END \
             FROM sys.objects o JOIN sys.schemas s ON s.schema_id = o.schema_id \
             WHERE o.type IN ('U', 'V') AND o.is_ms_shipped = 0 \
             ORDER BY s.name, o.name",
            MAX_TABLES + 1
        );
        let rows = self.query_structure(&sql, &[]).await?;
        let truncated = rows.len() > MAX_TABLES;
        let tables = rows
            .iter()
            .take(MAX_TABLES)
            .map(|row| {
                Ok(TableInfo {
                    schema: text_at(row, 0)?,
                    name: text_at(row, 1)?,
                    is_view: row.try_get::<i32, _>(2).map_err(structure_error)? == Some(1),
                })
            })
            .collect::<Result<Vec<_>, AuthProviderError>>()?;
        Ok(TableList { tables, truncated })
    }

    /// Columns of one table or view, in definition order. Alias types are
    /// reported as their base type.
    pub async fn list_columns(
        &self,
        schema: &str,
        table: &str,
    ) -> Result<Vec<ColumnInfo>, AuthProviderError> {
        let rows = self
            .query_structure(
                "SELECT c.name, \
                 COALESCE(TYPE_NAME(c.system_type_id), TYPE_NAME(c.user_type_id), N'unknown'), \
                 c.is_nullable \
                 FROM sys.columns c \
                 JOIN sys.objects o ON o.object_id = c.object_id \
                 JOIN sys.schemas s ON s.schema_id = o.schema_id \
                 WHERE s.name = @P1 AND o.name = @P2 AND o.type IN ('U', 'V') \
                 ORDER BY c.column_id",
                &[&schema, &table],
            )
            .await?;
        rows.iter()
            .map(|row| {
                Ok(ColumnInfo {
                    name: text_at(row, 0)?,
                    data_type: text_at(row, 1)?,
                    nullable: row.try_get::<bool, _>(2).map_err(structure_error)? == Some(true),
                })
            })
            .collect()
    }

    async fn query_structure(
        &self,
        sql: &str,
        params: &[&dyn ToSql],
    ) -> Result<Vec<Row>, AuthProviderError> {
        let mut client = self.connect().await?;
        within(STRUCTURE_TIMEOUT, "reading the database structure", async {
            client
                .query(sql, params)
                .await
                .map_err(structure_error)?
                .into_first_result()
                .await
                .map_err(structure_error)
        })
        .await
    }

    /// Run the configured query with the credentials bound as parameters and
    /// resolve the identity columns. Returns `Ok(None)` when no row matched
    /// (bad credentials). Errors are `Unavailable` with a diagnostic suitable
    /// for the admin-facing test-login endpoint.
    pub async fn resolve_identity(
        &self,
        account: &str,
        password: &str,
    ) -> Result<Option<ResolvedIdentity>, AuthProviderError> {
        let mut client = self.connect().await?;

        // Translate the org's named placeholders to tiberius positional params.
        let query = self
            .config
            .query
            .replace("@account", "@P1")
            .replace("@password", "@P2");

        let stream = client
            .query(query, &[&account, &password])
            .await
            .map_err(|e| unavailable(format!("query failed: {e}")))?;
        let row = stream
            .into_row()
            .await
            .map_err(|e| unavailable(format!("reading result failed: {e}")))?;

        let Some(row) = row else {
            // No matching row → bad credentials.
            return Ok(None);
        };

        let external_key = column_string(&row, &self.config.key_col)
            .map_err(unavailable)?
            .ok_or_else(|| unavailable("key column is null for the matched row"))?;
        // A blank identifier is unusable as a stable key.
        if external_key.trim().is_empty() {
            return Err(unavailable("key column is empty for the matched row"));
        }
        let display_name = column_string(&row, &self.config.display_col)
            .map_err(unavailable)?
            .unwrap_or_else(|| external_key.clone());

        Ok(Some(ResolvedIdentity {
            external_key,
            display_name,
        }))
    }

    /// Run `list_query` (no bound parameters — see the `external-db-auth`
    /// spec's "sync query is validated as an unparameterized read"
    /// requirement) and resolve every row's identity columns. `Unavailable`
    /// when the connection/query itself fails, or when `key_col`/`display_col`
    /// don't exist as column names anywhere in the result — both are config
    /// problems, not per-row data problems, so the whole sync should fail
    /// rather than silently return a partial/misleading list. A NULL or
    /// empty `key_col` value on an individual row is NOT an error here —
    /// callers (the `sync` handler) decide how to handle per-row skips,
    /// this method just reports what it is.
    pub async fn list_identities(
        &self,
        list_query: &str,
    ) -> Result<Vec<ListedIdentity>, AuthProviderError> {
        let mut client = self.connect().await?;

        let stream = client
            .query(list_query, &[])
            .await
            .map_err(|e| unavailable(format!("list query failed: {e}")))?;
        let rows = stream
            .into_first_result()
            .await
            .map_err(|e| unavailable(format!("reading list query result failed: {e}")))?;

        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            // "column not found" is a config problem (key_col/display_col
            // don't match anything the query actually returns) — propagate
            // as Unavailable so the caller fails the whole sync rather than
            // writing based on a broken column mapping.
            let external_key = column_string(row, &self.config.key_col).map_err(unavailable)?;
            let display_name = column_string(row, &self.config.display_col)
                .map_err(unavailable)?
                .or_else(|| external_key.clone());
            out.push(ListedIdentity {
                external_key,
                display_name,
            });
        }
        Ok(out)
    }
}

async fn open(cfg: TiberiusConfig) -> Result<Client<Compat<TcpStream>>, AuthProviderError> {
    within(CONNECT_TIMEOUT, "connecting to the database", async {
        let tcp = TcpStream::connect(cfg.get_addr())
            .await
            .map_err(|e| unavailable(format!("cannot connect to database: {e}")))?;
        tcp.set_nodelay(true)
            .map_err(|e| unavailable(format!("connection setup failed: {e}")))?;

        Client::connect(cfg, tcp.compat_write())
            .await
            .map_err(|e| unavailable(format!("database handshake failed: {e}")))
    })
    .await
}

async fn within<T>(
    limit: Duration,
    action: &str,
    work: impl Future<Output = Result<T, AuthProviderError>>,
) -> Result<T, AuthProviderError> {
    tokio::time::timeout(limit, work).await.unwrap_or_else(|_| {
        Err(unavailable(format!(
            "{action} timed out after {} seconds",
            limit.as_secs()
        )))
    })
}

fn structure_error(e: tiberius::error::Error) -> AuthProviderError {
    unavailable(format!("reading the database structure failed: {e}"))
}

fn text_at(row: &Row, index: usize) -> Result<String, AuthProviderError> {
    Ok(row
        .try_get::<&str, _>(index)
        .map_err(structure_error)?
        .unwrap_or_default()
        .to_string())
}

pub struct TableInfo {
    pub schema: String,
    pub name: String,
    pub is_view: bool,
}

pub struct TableList {
    pub tables: Vec<TableInfo>,
    pub truncated: bool,
}

pub struct ColumnInfo {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
}

pub struct ResolvedIdentity {
    pub external_key: String,
    pub display_name: String,
}

/// One row from `list_identities`. `external_key` is `None` when `key_col`
/// was NULL or absent for that row — a per-row data problem the caller
/// (the `sync` handler) skips rather than treats as fatal.
pub struct ListedIdentity {
    pub external_key: Option<String>,
    pub display_name: Option<String>,
}

#[async_trait]
impl AppAuthProvider for MssqlProvider {
    async fn authenticate(
        &self,
        account: &str,
        password: &str,
    ) -> Result<AppUser, AuthProviderError> {
        let identity = self
            .resolve_identity(account, password)
            .await?
            .ok_or(AuthProviderError::InvalidCredentials)?;

        // Just-in-time provision (or refresh) the shadow user that anchors the
        // session and all downstream check-in data.
        self.app_users
            .upsert_shadow(self.org_id, &identity.external_key, &identity.display_name)
            .await
            .map_err(|e| unavailable(format!("failed to provision local user: {e}")))
    }
}

fn unavailable(msg: impl Into<String>) -> AuthProviderError {
    AuthProviderError::Unavailable(msg.into())
}

/// Read a column by name and coerce it to a `String`, tolerating the common
/// SQL types an identifier/name column might use. `Err` means the column is not
/// present in the result set (a config error worth surfacing distinctly);
/// `Ok(None)` means the column exists but is NULL.
fn column_string(row: &Row, col: &str) -> Result<Option<String>, String> {
    // Verify the column exists so "column not found" is distinguishable from
    // a NULL value in diagnostics.
    let exists = row.columns().iter().any(|c| c.name() == col);
    if !exists {
        return Err(format!("column not found in query result: {col}"));
    }
    if let Ok(v) = row.try_get::<&str, _>(col) {
        return Ok(v.map(|s| s.to_string()));
    }
    if let Ok(v) = row.try_get::<i32, _>(col) {
        return Ok(v.map(|n| n.to_string()));
    }
    if let Ok(v) = row.try_get::<i64, _>(col) {
        return Ok(v.map(|n| n.to_string()));
    }
    if let Ok(v) = row.try_get::<i16, _>(col) {
        return Ok(v.map(|n| n.to_string()));
    }
    if let Ok(v) = row.try_get::<u8, _>(col) {
        return Ok(v.map(|n| n.to_string()));
    }
    if let Ok(v) = row.try_get::<f64, _>(col) {
        return Ok(v.map(|n| n.to_string()));
    }
    if let Ok(v) = row.try_get::<bool, _>(col) {
        return Ok(v.map(|b| b.to_string()));
    }
    Err(format!("unsupported column type for: {col}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The listener's backlog completes the TCP handshake but nothing ever
    /// answers the login packet.
    #[tokio::test(start_paused = true)]
    async fn unresponsive_server_times_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut cfg = TiberiusConfig::new();
        cfg.host("127.0.0.1");
        cfg.port(listener.local_addr().unwrap().port());

        let started = tokio::time::Instant::now();
        match open(cfg).await {
            Err(AuthProviderError::Unavailable(msg)) => assert!(msg.contains("timed out"), "{msg}"),
            _ => panic!("expected a timeout"),
        }
        assert_eq!(started.elapsed().as_secs(), CONNECT_TIMEOUT.as_secs());
    }
}
