# Mongo host backup pipeline

Daily encrypted dump → Cloudflare R2 + monthly restore drill.

> **"Mongo host" is the production VPS itself**, where MongoDB runs in the
> `bandao-mongo` container. Setting `MONGO_CONTAINER` makes both scripts run
> the MongoDB tools inside it, so the host needs only `awscli` and `age`.
>
> For months in 2026 this pipeline dumped a drained database while every
> command exited 0. The guards and the monthly drill below exist because of
> that; the drill is the only step that proves an archive can be restored.

## Files

| Path on repo | Path on host | Purpose |
| --- | --- | --- |
| `bandao-backup.sh` | `/usr/local/bin/bandao-backup.sh` | Daily dump + age + s3 cp, with pre-dump and size guards |
| `bandao-restore-drill.sh` | `/usr/local/bin/bandao-restore-drill.sh` | Pulls latest dump, restores to scratch DB, asserts counts |
| `bandao-backup.service` | `/etc/systemd/system/bandao-backup.service` | One-shot unit invoked by the timer |
| `bandao-backup.timer` | `/etc/systemd/system/bandao-backup.timer` | Daily 03:30 schedule |

## One-time setup

Runs on the production host, after the stack in `infra/hostinger/` is up.

```bash
sudo apt-get update
sudo apt-get install -y awscli age
```

Generate the encryption keypair on the operator's workstation (NOT on the
node) and copy only the public key to the node:

```bash
# on workstation:
age-keygen -o bandao-backup.key
# stash bandao-backup.key in the operator's password manager (off-host).
# the public key is the line `# public key: age1xxxxxxxx...` — note it.
```

Drop the script files in place:

```bash
sudo install -m 0755 bandao-backup.sh /usr/local/bin/
sudo install -m 0755 bandao-restore-drill.sh /usr/local/bin/
sudo install -m 0644 bandao-backup.service /etc/systemd/system/
sudo install -m 0644 bandao-backup.timer /etc/systemd/system/
```

Create `/etc/bandao-backup.env` (mode 0600, root-owned):

```
# 127.0.0.1 is resolved inside the container. The password is
# BANDAO_BACKUP_PASSWORD in /opt/bandao/mongo.env. Verify this line with a
# document count, never by reading it.
MONGO_CONTAINER=bandao-mongo
MONGO_URI=mongodb://backup_user:<pw>@127.0.0.1:27017/?authSource=admin
MONGO_DB=bandao
AGE_RECIPIENT=age1xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx
S3_ENDPOINT_URL=https://<cloudflare account id>.r2.cloudflarestorage.com
S3_BUCKET=<bandao backup bucket>
S3_REGION=auto
S3_ACCESS_KEY_ID=<R2 access key id>
S3_SECRET_ACCESS_KEY=<R2 secret access key>
# optional:
# S3_PREFIX=bandao

# Guards — both optional, both strongly recommended. See "Guards" below.
# Starting values for a new database. Once data has accumulated, switch to
# checkin_events with a minimum near the real count, and raise the size floor.
ASSERT_COLLECTION=orgs
ASSERT_MIN_COUNT=1
MIN_ARCHIVE_BYTES=1000
```

Lock it down:

```bash
sudo chmod 0600 /etc/bandao-backup.env
sudo chown root:root /etc/bandao-backup.env
```

The bucket name and account id are **not recorded here: this repository is
public.** They live in the operator's password manager with the credentials.

### R2 bucket

Create a bucket used only for bandao backups, with public access off, and:

| Setting | Value | Why |
| --- | --- | --- |
| Lifecycle rule | prefix `daily/`, delete after 30 days | Retention is enforced by R2, not by the script. |
| Bucket lock rule | prefix `daily/`, retain 29 days | The host's token can delete objects, so without a lock a compromised host could destroy every backup. |
| API token | Object Read & Write, **this bucket only** | The host is shared, and the account also holds other buckets. |

R2 speaks the S3 API, so the scripts use `awscli` and keep the `S3_*` names.
`S3_ENDPOINT_URL` must not include the bucket name that the dashboard appends.
Leaving `S3_ENDPOINT_URL` unset targets AWS S3 instead.

The same Cloudflare account serves DNS, the tunnel and these backups, so losing
access to it takes out production and its backups together. Keep an occasional
copy of an archive somewhere else.

### Guards

Every command in the old pipeline exited 0 while it backed up the wrong
database for weeks, because a dump of an empty database is a valid dump.
Two opt-in checks close that gap; set both.

| Key | Effect |
| --- | --- |
| `ASSERT_COLLECTION` | Counts documents in this collection (via `mongosh`) **before** dumping. Nothing runs if the source does not look like production. |
| `ASSERT_MIN_COUNT` | Minimum that count must reach. Default `1`; set it near the real row count, not to 1 — the failure being guarded against left a handful of documents behind, not zero. |
| `MIN_ARCHIVE_BYTES` | Refuses to upload an archive smaller than this. Default `100000`. |

Exit codes: `64` missing config, `65` pre-dump assertion failed, `66`
archive below the size floor. A non-zero exit fails the systemd unit, so
these surface wherever the timer's failures are already routed.

The script stages the archive to a temp file (removed on exit) instead of
streaming into `aws s3 cp -`, because a stream cannot be measured before it
lands. Scratch space needed is one compressed dump — single-digit MB today.

`backup_user` is created by `infra/hostinger/mongo-init.js` on first start.

**`backup` only — do not add `restore`.** The user found on the box in
August 2026 carried both, which this README never documented. `restore` is
not a harmless complement to `backup`: it grants `createUser` and
`createRole` on `admin`, so a credential kept in plaintext in
`/etc/bandao-backup.env`, beside the R2 keys, could promote itself to `root`. Restores and
drills run as `root`, which is an operator-driven procedure, not a
scheduled one.

Generate the password with `openssl rand -hex 32`, not `-base64`: base64
emits `/` and `+`, which have to be percent-encoded inside a connection
string and are easy to get silently wrong.

Enable the timer:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now bandao-backup.timer
sudo systemctl list-timers | grep bandao
```

Trigger the first run manually and watch the journal:

```bash
sudo systemctl start bandao-backup.service
journalctl -u bandao-backup.service -f
```

Verify the object landed in the bucket under `daily/` from the Cloudflare
dashboard, then run the drill below.

## Monthly restore drill

The drill needs two things the daily backup does not, and both must live on
a tmpfs that is torn down afterwards: the `age` **private key**, and a Mongo
credential that can **write**. `backup_user` holds `backup` only — it reads.
`mongorestore` creating the scratch database fails as `(Unauthorized) not
authorized on bandao_restore_drill_… to execute command { create: … }`, which
is the role restriction working, not a bug.

Point the drill at `root` through a throwaway env file. The script reads
`BANDAO_BACKUP_ENV` for exactly this. **A variable passed on the command line
will not work**: the script does `set -a; . "$ENV_FILE"; set +a`, so the file
is sourced *after* the environment and its `MONGO_URI` wins.

```bash
sudo mkdir -p /run/bandao-drill
sudo mount -t tmpfs -o size=64k,mode=0700 tmpfs /run/bandao-drill
```

Send the private key straight onto the tmpfs, never through a file on disk:

```bash
# from the operator's workstation
cat ~/path/to/bandao-backup.key | ssh <prod-host> \
  'sudo install -m 0400 /dev/stdin /run/bandao-drill/age.key'
```

Build the drill's env file from the real one with `MONGO_URI` swapped. The
password goes through a pipe and `printf` is a shell builtin, so it never
appears in `ps` output or shell history:

```bash
read -rs -p "root pw: " ROOT_PW; echo
{ sudo grep -v '^MONGO_URI=' /etc/bandao-backup.env
  printf 'MONGO_URI=mongodb://root:%s@127.0.0.1:27017/?authSource=admin\n' "$ROOT_PW"
} | sudo install -m 0600 /dev/stdin /run/bandao-drill/drill.env
unset ROOT_PW

sudo env \
  BANDAO_BACKUP_ENV=/run/bandao-drill/drill.env \
  AGE_IDENTITY_FILE=/run/bandao-drill/age.key \
  /usr/local/bin/bandao-restore-drill.sh

# Always tear down — this disposes of the key and the root credential together:
sudo umount /run/bandao-drill
sudo rmdir /run/bandao-drill
```

`ASSERT_COLLECTION` and `ASSERT_MIN_COUNT` are inherited from the copied file,
so they do not need passing separately.

Generate `root`'s password with `openssl rand -hex 32`. A `/` or `+` in it
must be percent-encoded here or `mongorestore` fails with `error parsing uri:
unescaped slash in password` — and, worse, a password that is *encoded when it
should not be* fails as a plain authentication error with nothing pointing at
the cause.

A passing run ends with:

```
<n> document(s) restored successfully. 0 document(s) failed to restore.
drill OK: daily/<stamp>.archive.gz.age restored, checkin_events count=<n>
```

Set `ASSERT_MIN_COUNT` to something near the real row count rather than `1`.
A drill that only asserts "at least one document" passes against a dump of a
drained database, which is exactly the state that went unnoticed for weeks.

A failed drill exits non-zero and writes the failure to syslog tagged
`bandao-restore-drill`. Wire that into the operator's alerting (mailx,
ntfy, Sentry, etc.) — implementation depends on the host's existing
notification stack and is out of scope for this change.

## Longer retention

Only `daily/` exists today. Weekly and monthly snapshots would need a job that
copies a recent daily object into another prefix; see `ROADMAP.md`.
