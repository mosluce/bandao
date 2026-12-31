## ADDED Requirements

### Requirement: Admin can browse the external database structure

The system SHALL provide `POST /orgs/me/external-auth/databases`, `POST /orgs/me/external-auth/tables`, and `POST /orgs/me/external-auth/columns`, admin-only and scoped to `current_org`, each accepting candidate connection settings. They SHALL return, respectively, the databases the connection account can access, the tables and views visible to it in the given database, and the columns of one table or view with each column's data type, nullability, and whether the query builder can use it as an identity column and as a filter. They SHALL query only system catalog views and SHALL NOT read rows from user tables. They SHALL NOT persist anything, and SHALL NOT write the connection password to any log or response. The table list SHALL be capped at 5,000 entries and SHALL indicate when it was truncated. A connection or query failure SHALL be reported as a successful response with `connected: false` and a diagnostic.

#### Scenario: Admin lists tables after entering connection settings

- **WHEN** an admin posts valid connection settings and a database name to the tables endpoint
- **THEN** the response lists each visible table and view with its schema, name, and kind

#### Scenario: Databases are listed without naming one

- **WHEN** an admin posts connection settings with no database to the databases endpoint
- **THEN** the response lists the databases the account can access

#### Scenario: Unreachable server is a diagnostic, not a request failure

- **WHEN** the external server cannot be reached
- **THEN** the response has `connected: false` and a diagnostic message
- **AND** the message does not contain the connection password

#### Scenario: Structure browsing is admin-only

- **WHEN** a dashboard `member` calls any of the three endpoints
- **THEN** the request is rejected with `FORBIDDEN`

### Requirement: Login and sync queries can be generated from a structured selection

The system SHALL accept an optional `query_builder` in the `external_auth` configuration, consisting of a table or view, an account column, a password column, a key column, a display column, a password case-sensitivity flag, and zero or more filter conditions. When present, the system SHALL generate `query`, `list_query`, `key_col`, and `display_col` from it, ignoring any of those values in the request, and SHALL persist both the selection and the generated values. When absent, the system SHALL use the submitted values and SHALL clear any stored `query_builder`. Login and sync SHALL execute the generated values exactly as they do hand-written ones.

Filter conditions SHALL be combined with AND and SHALL apply to both generated queries. Supported operators SHALL be equal, not equal, greater than, greater than or equal, less than, less than or equal, contains, starts with, in list, is null, and is not null.

#### Scenario: Saving a selection generates both queries

- **WHEN** an admin saves a `query_builder` naming a table, the four columns, and one filter
- **THEN** the stored `query` selects the key and display columns, binds `@account` and `@password`, and includes the filter
- **AND** the stored `list_query` includes the same filter and no credential placeholder

#### Scenario: Generated configuration authenticates and syncs

- **WHEN** a user excluded by a filter and a user matching it both exist in the external table
- **THEN** only the matching user can log in
- **AND** sync provisions only the matching user

#### Scenario: Selection is available for later editing

- **WHEN** a dashboard admin reads the Org after saving a `query_builder`
- **THEN** the `external_auth` summary includes the stored selection

#### Scenario: Switching to hand-written SQL clears the selection

- **WHEN** an admin saves a configuration with a hand-written `query` and no `query_builder`
- **THEN** the stored configuration has no `query_builder`

#### Scenario: Configuration predating the builder keeps working

- **WHEN** a stored `external_auth` document has no `query_builder`
- **THEN** login and sync use its stored queries unchanged

### Requirement: Generated SQL is safely quoted and type-aware

The system SHALL quote every identifier in generated SQL and SHALL escape every filter literal according to its column type, rejecting a value that is not valid for a numeric, boolean, date, time, or unique-identifier column. Wildcard characters in contains and starts-with values SHALL match literally. The system SHALL reject a selection in which an identifier or filter value contains `@account` or `@password`, or which uses a column type that cannot be compared. The account, password, key, and display columns SHALL be limited to text, integer, decimal, and unique-identifier types, so that converting to text can never make two distinct keys equal. Trailing padding of fixed-length key and display columns SHALL be removed, and key and display columns of types the system cannot read directly SHALL be converted to text. Password comparison SHALL be case-sensitive unless the selection disables it.

#### Scenario: Metacharacters in names and values are literal

- **WHEN** a selection uses a column named `a]b` and a filter value `O'Brien`
- **THEN** the generated SQL executes and matches only rows with that exact value in that column

#### Scenario: Invalid numeric filter is rejected

- **WHEN** a filter on an integer column has the value `1 OR 1=1`
- **THEN** the request is rejected with a validation error

#### Scenario: Fixed-length key has no trailing padding

- **WHEN** the key column is `char(10)` and holds `E001`
- **THEN** the resolved `external_key` is `E001`

#### Scenario: Password case matters by default

- **WHEN** the stored password is `Abc123`, the database collation is case-insensitive, and a user submits `abc123`
- **THEN** authentication fails with `INVALID_CREDENTIALS`

### Requirement: Admin can preview the generated SQL

The system SHALL provide `POST /orgs/me/external-auth/preview-query`, admin-only and scoped to `current_org`, returning the login and sync SQL generated from a submitted `query_builder` without connecting to any external database. The result SHALL be identical to what saving the same selection would store.

#### Scenario: Preview matches what is saved

- **WHEN** an admin previews a selection and then saves it
- **THEN** the stored `query` and `list_query` equal the previewed ones

### Requirement: A stored connection password is reused only for its original target

When a request omits the connection password, the system SHALL reuse the stored one only if the submitted host, port, and username all equal the stored values. Otherwise it SHALL reject the request with a validation error and SHALL NOT open a connection. This SHALL apply to saving, test-login, and structure browsing.

#### Scenario: Changing the host requires the password again

- **WHEN** an admin submits a different host without a password to any of these endpoints
- **THEN** the request is rejected with a validation error
- **AND** no connection to the submitted host is attempted

#### Scenario: Editing only the query keeps the stored password

- **WHEN** an admin saves with the same host, port, and username and no password
- **THEN** the save succeeds using the stored password

### Requirement: External database connections time out

The system SHALL abandon establishing an external database connection, including the login handshake, after 10 seconds, and SHALL abandon a structure query after 15 seconds. A timeout SHALL be treated as a connection failure.

#### Scenario: Unresponsive server does not hang a login

- **WHEN** an App user logs in and the external server accepts no connection
- **THEN** the response is `EXTERNAL_AUTH_UNAVAILABLE` within the connection timeout

## MODIFIED Requirements

### Requirement: External auth configuration is stored per Org with the connection password encrypted

The system SHALL store an Org's external auth configuration as `settings.external_auth` with fields `{ driver, host, port, database, username, password_encrypted, query, key_col, display_col, encrypt, trust_server_certificate, list_query, query_builder }`. The connection password SHALL be stored encrypted at rest using the API's symmetric-encryption mechanism and SHALL NEVER be returned in any API response nor written to logs. API responses that surface the configuration SHALL expose a boolean `password_set` in place of the password. `list_query` is optional — see the "Admin can manually sync the external user roster" requirement for its shape and validation. `query_builder` is optional and non-secret; see "Login and sync queries can be generated from a structured selection".

The `encrypt` field SHALL be one of `off`, `optional`, or `required`, controlling the transport encryption the driver negotiates with the external database (`off` = no encryption, `optional` = encrypt when the server supports it, `required` = encryption mandatory). The `trust_server_certificate` field SHALL be a boolean controlling whether a server certificate that fails normal validation (e.g. self-signed) is trusted. Both fields are non-secret configuration: unlike the password they SHALL be stored in plaintext and MAY be returned in configuration responses. When either field is absent from a stored document, the system SHALL treat `encrypt` as `optional` and `trust_server_certificate` as `true`, so existing configurations remain valid without migration.

The driver SHALL apply the configured transport encryption level, and SHALL trust an otherwise-invalid server certificate only when `trust_server_certificate` is `true`.

#### Scenario: Configuration persists with encrypted password

- **WHEN** an admin saves an `external_auth` configuration including a connection password
- **THEN** the stored `settings.external_auth.password_encrypted` is ciphertext, not the plaintext password

#### Scenario: Configuration read never exposes the password

- **WHEN** any API response includes the Org's `external_auth` configuration
- **THEN** the response contains `password_set: true|false`
- **AND** the response contains no plaintext or ciphertext password field
- **AND** the response includes the non-secret `encrypt` and `trust_server_certificate` values as stored

#### Scenario: Missing encryption fields default to optional + trusted

- **WHEN** a stored `external_auth` document predates this change and has no `encrypt` or `trust_server_certificate` field
- **THEN** the system treats `encrypt` as `optional` and `trust_server_certificate` as `true`
- **AND** no migration of the stored document is required

#### Scenario: Encryption level and cert trust are applied to the connection

- **WHEN** a login or test-login opens the external database connection with `encrypt = off`
- **THEN** the driver negotiates no transport encryption
- **AND WHEN** `encrypt = required` the driver requires transport encryption
- **AND** an otherwise-invalid server certificate is trusted only when `trust_server_certificate` is `true`

#### Scenario: Configuration predating this change has no list_query

- **WHEN** a stored `external_auth` document has no `list_query` field
- **THEN** the system treats the manual-sync feature as unavailable for that Org until an admin sets one
- **AND** no migration of the stored document is required
