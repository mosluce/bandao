## ADDED Requirements

### Requirement: api and admin-web are served from Hostinger through a Cloudflare Tunnel

The production stack SHALL run on a Hostinger VPS as containers: `api` serves `https://bandao-api.ccmos.tw` and `admin-web` serves `https://bandao-admin.ccmos.tw`. Both hostnames SHALL serve over HTTPS with valid certificates terminated at Cloudflare and forwarded through a Cloudflare Tunnel dedicated to this project. The host SHALL NOT expose any bandao service port on a public interface. Plain HTTP requests to either hostname SHALL redirect to HTTPS or be rejected.

#### Scenario: api endpoint serves over HTTPS

- **WHEN** any client issues `GET https://bandao-api.ccmos.tw/healthz`
- **THEN** the response SHALL be `200 OK` over a valid TLS connection
- **AND** the certificate SHALL chain to a public CA

#### Scenario: admin-web is reachable

- **WHEN** a user opens `https://bandao-admin.ccmos.tw/` in a browser
- **THEN** the Nuxt SPA index document SHALL load
- **AND** the asset URLs in that document SHALL resolve to `https://bandao-admin.ccmos.tw/...`

#### Scenario: HTTP downgrade is not silently accepted

- **WHEN** any client requests either hostname over plain `http://`
- **THEN** the platform SHALL respond with an HTTPS redirect or refuse the connection
- **AND** the api SHALL NOT serve session cookies over a non-TLS connection

#### Scenario: origin is not directly reachable

- **WHEN** a client connects to the production host's public address on any port used by a bandao service
- **THEN** the connection SHALL fail

### Requirement: MongoDB is reachable only from the production host

MongoDB SHALL require authentication and SHALL be reachable only from the bandao container network and the production host's loopback interface. Operator access from another machine SHALL go through an SSH tunnel. The api SHALL connect with a user limited to `readWrite` on the bandao database, and backups SHALL use a user limited to the `backup` role.

#### Scenario: Mongo is not reachable from the public internet

- **WHEN** any other host attempts a TCP connection to the production host's public address on port `27017`
- **THEN** the connection SHALL fail
- **AND** no MongoDB wire protocol response SHALL be produced

#### Scenario: api uses a least-privilege user

- **WHEN** the api's MongoDB user attempts an operation outside the bandao database
- **THEN** MongoDB SHALL refuse it as unauthorized

### Requirement: bandao is isolated from other services on the production host

The production host is shared. The bandao stack SHALL use its own directory, container network, tunnel and systemd units, SHALL set memory and CPU limits on every container, and SHALL NOT modify the configuration of other services on the host. Images SHALL NOT be built on the host.

#### Scenario: removing bandao leaves other services running

- **WHEN** an operator stops the bandao stack and disables its timers
- **THEN** the other services on the host SHALL keep running unchanged

#### Scenario: a bandao container exceeds its memory limit

- **WHEN** a bandao container reaches its memory limit
- **THEN** only that container SHALL be affected and restarted

## RENAMED Requirements

- FROM: `### Requirement: MongoDB is backed up daily to AWS S3 with periodic restore verification`
- TO: `### Requirement: MongoDB is backed up daily to Cloudflare R2 with periodic restore verification`

## MODIFIED Requirements

### Requirement: main is auto-deployed to production after gated CI passes

The `main` branch SHALL be the only branch that triggers production deployment. GitHub branch protection SHALL require a pull request, passing status checks for the `api`, `admin-web`, and `app` workflows, and a linear history before any commit can land on `main`. After a merge, GitHub Actions SHALL publish an image for whichever of `api` and `admin-web` changed, and the production host SHALL pull and deploy it without manual action. GitHub SHALL NOT hold any credential that grants access to the production host. A deployment that does not become healthy SHALL be reverted to the previous image automatically.

#### Scenario: CI failure blocks merge

- **WHEN** a pull request targets `main` and any of the required workflows is failing or pending
- **THEN** the merge button SHALL be disabled by branch protection
- **AND** no deployment SHALL occur

#### Scenario: clean merge triggers a deploy

- **WHEN** a pull request with all required checks green is merged to `main`
- **AND** that merge changes files under `api/`
- **THEN** a new `api` image SHALL be published from the new `main` commit
- **AND** the production host SHALL replace the running `api` container with it

#### Scenario: only the changed service redeploys

- **WHEN** a merge to `main` only changes files under `admin-web/`
- **THEN** only the `admin-web` container SHALL be replaced
- **AND** the `api` container SHALL keep running unchanged

#### Scenario: unhealthy image is reverted

- **WHEN** a newly deployed image does not pass its health check within the deploy timeout
- **THEN** the host SHALL restore the previously deployed image
- **AND** the deploy job SHALL report failure
- **AND** the same image SHALL NOT be retried automatically

### Requirement: production secrets are supplied as environment variables on the platform

All production-only configuration (Mongo URI, Cloudflare Tunnel token, R2 credentials, cookie/CORS values, listen address) SHALL be provided to running services via environment variables loaded from root-owned mode 0600 files on the production host. The repository SHALL NOT contain real secret values, real Mongo URIs, real R2 keys, or values identifying the production host. Where an example file is helpful, it SHALL be `.env.example` with placeholder values only.

#### Scenario: repo is clean of production secrets

- **WHEN** the repository's tracked files are scanned (manually or by a tool)
- **THEN** no real Cloudflare Tunnel token, R2 access/secret key, MongoDB password, or production cookie domain SHALL appear
- **AND** any committed `.env*` file SHALL contain only example placeholder values

#### Scenario: api refuses to start with insecure cookie config

- **WHEN** `BANDAO_COOKIE_SECURE=false` is set in the production deployment
- **THEN** that configuration SHALL be flagged in the deployment runbook as forbidden in production
- **AND** the smoke step SHALL verify production responses set `Secure` cookies

### Requirement: MongoDB is backed up daily to Cloudflare R2 with periodic restore verification

The Mongo host SHALL run an automated daily job that produces a `mongodump` archive, encrypts it under an operator-controlled public key, and uploads it to a Cloudflare R2 bucket dedicated to bandao using `S3_ACCESS_KEY_ID` and `S3_SECRET_ACCESS_KEY` env vars. The job SHALL refuse to upload when the source database or the archive falls below configured minimums. Retention SHALL be at least daily for 30 days, weekly for 12 weeks, and monthly for 12 months, enforced by R2 lifecycle rules, and daily archives SHALL be protected from earlier deletion by a bucket lock. A monthly restore drill SHALL pull the most recent dump, restore it into a scratch database, assert non-trivial document counts, and drop the scratch database. A failed drill SHALL produce an alert reachable by the operator.

#### Scenario: daily backup uploads encrypted archive

- **WHEN** the daily backup job runs
- **THEN** a `mongodump` archive SHALL be produced from the production database
- **AND** the archive SHALL be encrypted before leaving the Mongo host
- **AND** the encrypted archive SHALL appear under the day's prefix in the R2 backup bucket

#### Scenario: retention removes old daily dumps

- **WHEN** more than 30 days have elapsed since a daily dump was uploaded
- **AND** that dump is not also retained as a weekly or monthly snapshot
- **THEN** the R2 lifecycle rule SHALL delete it

#### Scenario: monthly restore drill verifies the dump is usable

- **WHEN** the monthly restore drill runs
- **THEN** the most recent encrypted dump SHALL decrypt successfully
- **AND** restore into a scratch database
- **AND** at least one collection's document count SHALL match an expected non-zero baseline
- **AND** the scratch database SHALL be dropped at the end

#### Scenario: drill failure is surfaced

- **WHEN** any step of the monthly drill fails (decrypt, restore, count assertion)
- **THEN** an alert SHALL be sent to the operator
- **AND** that alert SHALL identify which step failed and the dump's object key

#### Scenario: backup of an unexpected database is refused

- **WHEN** the asserted collection holds fewer documents than the configured minimum
- **THEN** the job SHALL exit non-zero
- **AND** SHALL NOT upload an archive

### Requirement: production has a documented runbook for first deploy, rollback, and routine ops

The repository SHALL contain a `DEPLOY.md` (or equivalent section in `AGENTS.md`) covering: the full env var matrix per service, first-deploy bootstrap (registering the first Org / admin via the existing register flow on `bandao-admin.ccmos.tw`), rollback steps (pinning a previous image and the `git revert` flow), Cloudflare Tunnel token rotation, restoring from an R2 backup, and verifying CORS / cookie behavior after a deploy.

#### Scenario: an operator can deploy from scratch using only the runbook

- **WHEN** an operator with shell access to the production host and admin access to Cloudflare and GitHub follows the runbook end-to-end
- **THEN** they SHALL produce a working production stack with the api at `https://bandao-api.ccmos.tw`, admin-web at `https://bandao-admin.ccmos.tw`, Mongo bound to host loopback only, daily backups landing in R2, and a registered first admin account
- **AND** SHALL not need to read source code outside of the runbook to complete the procedure

#### Scenario: rollback procedure works without state migration

- **WHEN** a deployed commit on `main` is identified as broken
- **AND** the operator follows the documented rollback path (pinning the previous image or a `git revert` push)
- **THEN** production SHALL return to a healthy state without manual database changes

## REMOVED Requirements

### Requirement: api and admin-web are deployed to Zeabur with public TLS hostnames
**Reason**: Zeabur has ceased operating.
**Migration**: Replaced by "api and admin-web are served from Hostinger through a Cloudflare Tunnel". The public hostnames are unchanged.

### Requirement: api connects to MongoDB only over a private Tailscale network
**Reason**: The api and MongoDB share a container network, so no overlay network is involved.
**Migration**: Replaced by "MongoDB is reachable only from the production host". Operator machines use an SSH tunnel.
