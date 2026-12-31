# Production deployment runbook

Production for **班到 (bandao)** runs as a Docker Compose stack on one
Hostinger VPS: `api`, `admin-web`, MongoDB and a Cloudflare Tunnel connector.
Encrypted backups go from that host to Cloudflare R2.

**This repository is public.** Hostnames, IPs, bucket names and account ids
are deliberately absent; they live in the operator's password manager.
`<prod-host>` below stands for the SSH alias of the VPS.

This file is the authoritative runbook. Changes to production topology,
env vars, or operational procedures should land here in the same PR.

## Architecture

```
  browsers ──▶ https://bandao-admin.ccmos.tw ─┐
  mobile   ──▶ https://bandao-api.ccmos.tw   ─┴─▶ Cloudflare (TLS)
                                                       │ tunnel, dialled outbound
  ┌────────────────────────────────────────────────────┼───────────────┐
  │ Hostinger VPS (shared with another service)        ▼               │
  │   compose project "bandao"                    cloudflared          │
  │                                                │       │           │
  │        api :8080 ◀─────────────────────────────┘       ▼           │
  │         │                                       admin-web :8080    │
  │         ▼                                                          │
  │       mongo 7.0 ── also on 127.0.0.1:27017 ◀── SSH tunnel ── operator Mac
  │         └── bandao-backup.timer ──▶ R2 …/daily/*.archive.gz.age    │
  │   bandao-deploy.timer ──▶ polls ghcr.io for new images             │
  └────────────────────────────────────────────────────────────────────┘
```

- The two hostnames are siblings under `ccmos.tw`: **same-site cross-origin**,
  so cookie auth works with `SameSite=Lax`. The mobile app uses Bearer tokens
  on the same api host. Both names are compiled into released app builds and
  must not change.
- **Nothing listens on a public port.** `ufw` is inactive on this host, and
  Docker-published ports would bypass it anyway, so the `127.0.0.1:` prefix in
  `compose.yaml` is what keeps Mongo private. A `0.0.0.0:27017` line in
  `ss -lnt` is an incident.
- **The host is shared.** The other service has its own tunnel, Docker network
  and units, and holds port 8080/8081 on loopback. Do not touch its files, run
  `docker system prune`, or restart Docker casually: a Docker restart
  interrupts both. Its service account has Docker access, which is equivalent
  to root, so a compromise there reaches bandao's data. This was accepted when
  choosing to share; moving bandao to its own VPS is the fix.
- **Mongo is 7.0, not 8.x**, because the 8.x allocator crashes on Linux 6.19
  and later (SERVER-121912) and this host runs 7.0. Confirm the fix before
  upgrading. MongoDB 7.0 reaches end of life in August 2027.

Production moved here after Zeabur shut down in 2026, starting from
an **empty database**. Older archives in AWS S3 hold the previous environment's data.

## Repositories and ownership

- `api/`, `admin-web/`: each has the `Dockerfile` CI publishes.
- `infra/hostinger/`: compose file, installer, `bandao-deploy` and its timer.
- `infra/mongo-host/`: backup and restore-drill scripts and units. See
  [`infra/mongo-host/README.md`](./infra/mongo-host/README.md).

## Environment variables

All files live in `/opt/bandao`, root-owned, mode 0600. `install.sh` generates
the passwords and keys on the host. After editing one, apply it with
`sudo bandao-deploy compose up -d`.

### `api.env`

| Var | Required | Production value | Notes |
| --- | --- | --- | --- |
| `BANDAO_LISTEN_ADDR` | yes | `0.0.0.0:8080` | Inside the container; not published on the host. |
| `BANDAO_MONGO_URI` | yes | `mongodb://bandao:<pw>@mongo:27017/bandao?authSource=admin` | Generated. The password must match `mongo.env`. |
| `BANDAO_MONGO_DB` | yes | `bandao` | |
| `BANDAO_COOKIE_SECURE` | yes | `true` | `false` is forbidden in production. |
| `BANDAO_COOKIE_DOMAIN` | no | _(unset)_ | Leave unset → host-only cookie on `bandao-api.ccmos.tw`. |
| `BANDAO_ALLOWED_ORIGIN` | yes | `https://bandao-admin.ccmos.tw` | Single origin. CORS reflects this exact value. |
| `BANDAO_SESSION_TTL_SECONDS` | no | `1209600` (14 days) | |
| `BANDAO_SECRET_KEY` | yes | _(base64 of 32 random bytes)_ | Generated. Encrypts external-auth DB passwords at rest. No rotation: changing it invalidates every stored password. Keep a copy in the password manager, since backups do not contain it. |
| `RESEND_API_KEY` | no† | _(Resend API key)_ | †Without it, forgot-password still returns `204` but sends nothing; the log says `NoopEmailSender: email send skipped`. The sending domain must be verified in Resend. |
| `RESEND_FROM_ADDRESS` | no | `班到 <noreply@bandao.ccmos.tw>` | |
| `ADMIN_WEB_BASE_URL` | yes | `https://bandao-admin.ccmos.tw` | Base of the password-reset link. |

#### External-database App-user auth

An Org can authenticate its App users against its own external MSSQL instead of
the built-in `app_users`. Admins configure it under admin-web → 驗證來源
(`POST /orgs/me/external-auth`): connection details, then either a table, columns,
and filters picked by clicking (the api generates the SQL) or a hand-written
parameterized query (`… WHERE acct=@account AND pwd=@password`) with its identity
columns. The picker compares plaintext passwords only; hashed ones need
hand-written SQL. First
successful login just-in-time provisions a local shadow user. Operational notes:

- **`BANDAO_SECRET_KEY` must be set** before any Org enables this (see table).
- **Dependency**: the MSSQL driver (`tiberius`) is compiled in — it noticeably
  lengthens the first `cargo build`. Nothing to configure.
- **Known limitation — network reachability**: the api must be able to open a
  TCP connection to the customer's MSSQL. The prod api may NOT reach an
  on-prem/customer-LAN database; there is no tunneling story yet. A customer
  that allowlists source addresses must allow the current host's. Verify
  reachability (or arrange a route/VPN) before promising a customer external
  auth. Misconfig/unreachable surfaces as
  `EXTERNAL_AUTH_UNAVAILABLE`; admins can self-diagnose via the 試登入 button.
  Connecting gives up after 10 seconds.
- **Changing the host, port, or username requires the password again.** The
  stored password is only ever sent to the target it was entered for.
- **Connection account**: read access to the one table or view is enough. The
  picker lists only what that account can see and never shows row data.

### Other files

| File | Contents |
| --- | --- |
| `mongo.env` | Passwords for `root`, `bandao` and `backup_user`. Read **only** when the data volume is first created; change a password later with `db.changeUserPassword()` and update the files to match. |
| `tunnel.env` | `TUNNEL_TOKEN` for bandao's own Cloudflare Tunnel. |
| `images.env` | Deployed image digests. Managed by `bandao-deploy`; not secret. |
| `/etc/bandao-backup.env` | Backup settings. See [`infra/mongo-host/README.md`](./infra/mongo-host/README.md). |

`NUXT_PUBLIC_API_BASE_URL` for admin-web is baked in at build time by
`.github/workflows/admin-web.yml`. Changing it requires a rebuild.

## First-time bootstrap

1. **Publish images.** Merge to `main` and wait for both `publish image` jobs.
   On GitHub, set the packages `bandao-api` and `bandao-admin-web` to
   **public** so the host needs no GitHub credential. ✓ when
   `docker pull ghcr.io/mosluce/bandao-api:main` works while logged out.

2. **Create the tunnel.** Cloudflare Zero Trust → Networks → Tunnels → create
   one named `bandao` and copy its token. Do not reuse the other service's.

3. **Install on the host.**

   ```bash
   scp -r infra/hostinger infra/mongo-host <prod-host>:bandao-setup/   # mkdir it first
   ssh <prod-host>
   sudo ~/bandao-setup/hostinger/install.sh
   sudoedit /opt/bandao/tunnel.env     # TUNNEL_TOKEN
   sudoedit /opt/bandao/api.env        # RESEND_API_KEY
   ```

   Save `mongo.env` and `BANDAO_SECRET_KEY` to the password manager.

4. **Start the stack.**

   ```bash
   sudo bandao-deploy compose up -d --wait
   sudo bandao-deploy          # records images by digest
   sudo bandao-deploy status
   ```

   ✓ when `mongo`, `api` and `admin-web` are healthy, `ss -lnt` shows 27017 on
   `127.0.0.1` only, and the other service's units are still active.

5. **Route the hostnames.** Delete the existing DNS records for both names,
   then add them as public hostnames on the tunnel:
   `bandao-api.ccmos.tw` → `http://api:8080`,
   `bandao-admin.ccmos.tw` → `http://admin-web:8080`. Add a Cloudflare redirect
   rule sending `http://` to `https://` for both. ✓ when
   `curl https://bandao-api.ccmos.tw/healthz` returns `{"status":"ok"}`.

6. **Register the first Org and admin** at `https://bandao-admin.ccmos.tw`.
   Recreate the store-review demo account (see "App Review submission
   checklist") and any external-auth configuration.

7. **Run the smoke checklist**, then enable automatic deploys:
   `sudo systemctl enable --now bandao-deploy.timer`.

8. **Set up backups** per
   [`infra/mongo-host/README.md`](./infra/mongo-host/README.md). ✓ is a passing
   restore drill, not an object in the bucket.

9. **GitHub branch protection on `main`**: require a pull request, linear
   history and the checks `fmt + clippy + test`, `typecheck + test + build`,
   `analyze + test`; disallow force pushes and deletions.

## Smoke checklist

Run this after every notable deploy (not every commit):

- [ ] `curl https://bandao-api.ccmos.tw/healthz` → `{"status":"ok"}`, valid TLS.
- [ ] `curl -I http://bandao-api.ccmos.tw/healthz` redirects to HTTPS.
- [ ] `https://bandao-admin.ccmos.tw/` loads the SPA shell, no console errors.
- [ ] Log in to admin-web; the login response sets a cookie with `Secure`,
      `HttpOnly`, `SameSite=Lax` and no `Domain` attribute.
- [ ] A subsequent admin-web call (e.g. `/me`) returns 200, not 401.
- [ ] On the mobile app, log in and check in; it appears in the admin-web
      checkin dashboard within polling latency.
- [ ] CORS rejects an unrelated origin.
- [ ] From another machine, connecting to the host's public address on port
      27017 or 8080 fails.

## Rollback

There is no schema migration tooling, so a code rollback is an image swap.

**Path A: pin a previous image (fastest).** `<sha>` is any `main` commit that
published an image for that service:

```bash
sudo bandao-deploy pin api <sha>
```

The timer leaves a pinned service alone. After the fix is merged, run
`sudo bandao-deploy unpin api`; forgetting this silently stops deploys.

**Path B: `git revert` (canonical).** Revert on a branch, open a PR, and merge
once CI passes. The host deploys the result like any other commit.

Neither path touches Mongo. If a commit corrupted data, restore from a backup.

To stop bandao entirely without affecting the other service, disable
`bandao-deploy.timer` and run `sudo bandao-deploy compose down`. **Never add
`-v`: it deletes the database.**

### Rotating the tunnel token

Refresh the token on the `bandao` tunnel in Cloudflare, put it in
`/opt/bandao/tunnel.env`, then `sudo bandao-deploy compose up -d cloudflared`.

## Backups

`bandao-backup.timer` runs at 03:30 Asia/Taipei: dump, encrypt with `age`,
upload to `daily/`. An R2 lifecycle rule expires that prefix after
30 days, and a bucket lock prevents deleting archives sooner.

**Never treat "an object landed in the bucket" as evidence the backup works.** In 2026
this pipeline dumped an empty database for months while every command exited 0.
The guards (`ASSERT_COLLECTION`, `ASSERT_MIN_COUNT`, `MIN_ARCHIVE_BYTES`) and
the monthly restore drill exist because of that. They start low on a new
database; **raise them once real data has accumulated**, or they protect
nothing. Give any other scheduled job an assertion about the data it moved.

## Restoring Mongo from a backup

**Practice this monthly** with the drill script; see
[`infra/mongo-host/README.md`](./infra/mongo-host/README.md).

1. In a root shell, load the storage settings and choose a dump:

   ```bash
   set -a; . /etc/bandao-backup.env; set +a
   export AWS_ACCESS_KEY_ID=$S3_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY=$S3_SECRET_ACCESS_KEY
   export AWS_DEFAULT_REGION=$S3_REGION AWS_ENDPOINT_URL_S3=$S3_ENDPOINT_URL
   export AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
   aws s3 ls s3://$S3_BUCKET/daily/
   ```
2. Stop writes and the timer that would restart them:

   ```bash
   sudo systemctl stop bandao-deploy.timer
   sudo bandao-deploy compose stop api
   ```

3. Put the `age` private key on a tmpfs as in the drill instructions, and set
   `MONGO_URI` in this shell to `root`'s. `backup_user` cannot restore.
4. Stream the dump into the live database. `--drop` replaces each collection
   in the archive:

   ```bash
   aws s3 cp s3://$S3_BUCKET/daily/<chosen>.archive.gz.age - \
     | age -d -i /run/bandao-drill/age.key \
     | docker exec -i bandao-mongo mongorestore --uri="$MONGO_URI" --gzip --archive --drop
   ```

5. `sudo bandao-deploy compose start api`, restart the timer, tear down the
   tmpfs and run the smoke checklist.

`api.env` must hold the `BANDAO_SECRET_KEY` in use when the dump was taken, or
external-auth passwords cannot be decrypted.

## CI/CD model

The repository runs three GitHub Actions workflows on PR + push to main:
`api`, `admin-web`, `app`. They are the gate enforced by branch protection.

**Per-component path scoping (PRs).** Each workflow triggers on every PR, but
its job first detects — using git only (`git diff --name-only <base>...HEAD`,
no third-party action) — whether that component's paths changed. The heavy
steps (build / lint / test) are gated on that result; when the component is
untouched the job still concludes success, so its required check reports green
in seconds without a full build. A PR that touches only `app/` therefore does
not pay for a Rust or Nuxt build. Each skipped component logs a `::notice::`
line so a reviewer can see which components were actually verified. The check
names (`fmt + clippy + test`, `typecheck + test + build`, `analyze + test`)
are unchanged, so branch protection's required contexts need no edits. On
push to `main`, the workflows keep their `paths:` filters instead.

**Merge policy.** Branch protection requires all three checks to pass but does
NOT require branches to be up to date before merging (`strict = false`). With
the three components code-decoupled (no cross-imports), a stale-base merge
cannot introduce a cross-component semantic conflict; the only residual risk
is two parallel same-component PRs, backstopped by the post-merge push CI
turning `main` red. This avoids forcing every open PR to rebase + re-run CI
each time another PR lands. Revisit (re-enable `strict`, or adopt a merge
queue) if the project moves to multi-maintainer / frequent parallel PRs in one
component. See openspec capability `ci-pipeline`.

**Deployment.** On a push to `main` that changes `api/` or `admin-web/`, that
workflow publishes an image to GHCR after its checks pass, tagged with the
commit SHA and `main`. The host polls `main` every two minutes, deploys a new
digest and waits for its health check. An unhealthy image is reverted and not
retried. Replacing a container interrupts that service for a few seconds.

The admin-web image is published only after the newest api run on `main` has
succeeded, so a new admin-web never runs against an older api. If that api run
failed, fix or re-run it first, then re-run the admin-web job. The api goes live
first, so **an api change must keep working with the previous admin-web**, and
with App versions already installed.

GitHub holds no credential for the host. The host's deploy account is
equivalent to root on a shared machine, so an SSH key in the CI of a public
repository would put both services at risk.

Failures are not pushed to anyone yet. Check them with:

```bash
systemctl status bandao-deploy.service
journalctl -u bandao-deploy.service -n 100
sudo bandao-deploy status
```

Changes under `infra/hostinger/` are **not** deployed automatically. Copy the
directory over, re-run `install.sh` (it keeps existing env files), then
`sudo bandao-deploy compose up -d`.

## App cut release

The Flutter app at `app/` ships independently of `api/` / `admin-web/` —
its release path is **manual upload to App Store Connect + Google Play
Console** (no CI pipeline yet; that's a separate ROADMAP item once we've
cut at least one release manually).

The full task checklist lives in
`openspec/changes/app-release-prep/tasks.md` (or its archived copy after
the change ships). This section is the operator's quick-reference card.

### Pre-reqs (one-time)

- Apple Developer account active, Bundle ID `tw.ccmos.app.bandao`
  registered in App Store Connect.
- Google Play Console account active, app created with `applicationId
  tw.ccmos.app.bandao`, Play App Signing enrolled, Internal Testing track
  configured.
- Firebase project for Bandao with iOS + Android apps registered;
  `GoogleService-Info.plist` placed at `app/ios/Runner/` and
  `google-services.json` placed at `app/android/app/`.
- Mail alias `support@ccmos.tw` forwarding to whoever fields support;
  used as the public contact in store metadata.
- Android upload keystore restored from password manager:
  - `~/.bandao/keystores/bandao-upload.jks` exists
  - `app/android/key.properties` (gitignored) populated with
    `storePassword`, `keyPassword`, `keyAlias=upload`,
    `storeFile=<absolute path to .jks>`
- iOS code signing: a valid Apple distribution certificate + provisioning
  profile in the operator's keychain (Xcode handles automatic signing
  for `tw.ccmos.app.bandao` once the Apple team `SGP5JZGDM3` matches).

### Bump the version

`app/pubspec.yaml` is the single source of truth.

1. Edit `app/pubspec.yaml`'s `version: <name>+<build>` — bump build
   number monotonically (Play / TestFlight reject duplicates).
2. Append a new entry under `## App` in `CHANGELOG.md` describing the
   user-visible delta.
3. Open a PR with these changes; let CI go green; squash-merge to `main`.
4. Tag the merge commit: `git tag app-v<name> && git push --tags`. The
   tag is purely for audit — no CI hooks off it.

### Version numbering (read before cutting either platform)

`app/pubspec.yaml`'s `version: <name>+<build>` drives **both** platforms:
`<name>` becomes the marketing version and `<build>` becomes iOS
`CFBundleVersion` and Android `versionCode`.

**The build number is monotonic and NEVER resets, including when the
marketing version bumps.** It is a single counter shared by both stores.

```
0.3.0+4 → 0.3.0+7 → 0.3.1+8 → 0.4.0+10 → 0.4.1+11 → 0.4.2+12 → 0.4.3+13
                                  ↑ marketing bumped, build kept climbing
```

The two platforms have different tolerances, and the strict one wins:

| | Requirement |
|---|---|
| iOS | `CFBundleVersion` must increase within one marketing version. Resetting on a new version string is legal. |
| Android | `versionCode` must increase **globally**, forever. Play rejects any upload whose code was already used. |

So a reset is fine for Apple and fatal for Google. Always follow the
Android rule.

**This has bitten once.** On 2026-07-31 the 0.4.3 train was started at
`+1` while Play already had `versionCode 12`, so five builds were cut
that Play would have rejected outright. Caught before upload; the train
was renumbered to `+13`. Note that `scripts/release_ios.sh --bump-version`
resets the build to 1 by design — do not use it, or fix the pubspec by
hand afterwards.

When a release ships to both stores, cut both from the **same** build
number so one number identifies one binary pair.

### Cut Android (.aab)

```bash
cd app
export PLAY_JSON_KEY=~/.bandao/keystores/<project>-<id>.json
./scripts/release_android.sh                 # build, verify, upload
./scripts/release_android.sh --no-upload     # build and verify only
```

The script runs `pub get` + codegen, builds the bundle with the production
URLs baked in, verifies the bundle actually carries them, and hands off to
`upload_android.sh`. The signed `.aab` lands at
`app/build/app/outputs/bundle/release/app-release.aab`.

**The dart-defines are required.** Without
`--dart-define=API_BASE_URL`, `Env.compileTimeDefault()` falls back to
`http://10.0.2.2:9090` — the Android emulator's alias for the *build
machine's* loopback. On a real device that address means nothing, and the
app ships no `usesCleartextTraffic` and no `network_security_config`, so
the platform blocks the plain-HTTP request besides. The bundle still
builds, still signs, and still uploads: it simply cannot reach the
backend. This is not hypothetical — 0.4.3+13 shipped to Play production
that way on 2026-07-31, because this section used to document a bare
`flutter build appbundle --release`.

`--dart-define=PRIVACY_URL` matters for the same reason in a quieter way:
without it the location-consent dialog's privacy link resolves to
`http://10.0.2.2:3000/privacy` while the Play listing declares the real
URL. The script reads it from
`store_metadata/android/privacy_policy_url.txt` — the same file that feeds
the listing — so the two cannot drift.

Unlike `release_ios.sh`, this script does **not** touch `pubspec.yaml`.
The build number is shared between the stores, so bumping happens once,
deliberately, before either platform is cut.

If you need to drive it by hand, pass both defines — and verify afterwards
(see "Verify a release artifact" below):

```bash
cd app
flutter pub get
dart run build_runner build --delete-conflicting-outputs
flutter build appbundle --release \
  --dart-define=API_BASE_URL=https://bandao-api.ccmos.tw \
  --dart-define=PRIVACY_URL="$(cat store_metadata/android/privacy_policy_url.txt)"
```

Upload with:

```bash
export PLAY_JSON_KEY=~/.bandao/keystores/<project>-<id>.json
./scripts/upload_android.sh              # internal track
./scripts/upload_android.sh --dry-run    # validate credentials only
```

The script reads `versionCode` out of the bundle itself — not out of
`pubspec.yaml`, which may have moved on since the build — finds the
matching `store_metadata/android/changelog/<versionCode>.txt`, and refuses
to upload when that file is missing so nothing reaches testers with an
empty "what's new".

It defaults to `internal` and demands typed confirmation for any other
track. Promote Internal → Closed → Production from the Play Console after
smoke; review can take 1–7 days for a first submission. Promotion stays
manual on purpose: deciding a build is fit for real users is a judgement,
not a step.

One-time operator setup is documented at the top of the script. Two parts
are easy to miss because they are independent of each other: the
**Google Play Android Developer API** must be enabled in the GCP project
(otherwise 403 `SERVICE_DISABLED` even with valid credentials), and the
service account is granted access via Play Console → **Users and
permissions** at the top level — the Developer account settings page no
longer carries an "API access" entry. Verify the whole chain with:

```bash
fastlane run validate_play_store_json_key json_key:<path>
# → Successfully established connection to Google Play Store.
```

Manual fallback: Play Console → Internal Testing → Create new release →
upload the `.aab` and paste the changelog file's contents.

### Cut iOS (.ipa)

The end-to-end release wrapper handles everything (recommended):

```bash
cd app
export APP_STORE_CONNECT_API_KEY_ID=ABC123XYZ4
export APP_STORE_CONNECT_API_ISSUER_ID=12345678-1234-1234-1234-123456789012
./scripts/release_ios.sh
```

That single script does:

1. Bumps `pubspec.yaml`'s build number (`+N` → `+N+1`). Apple rejects
   re-uploads of the same build number, so this auto-increment is
   load-bearing.
2. Runs `flutter build ipa --release` with `--dart-define=API_BASE_URL`
   and `--dart-define=PRIVACY_URL`. Both are **required** — without the
   first, the .ipa falls back to `Env.compileTimeDefault`
   (`http://localhost:9090` on iOS), so the on-device build cannot reach
   the prod backend and login silently fails; without the second, the
   location-consent dialog's privacy link resolves to
   `http://localhost:3000/privacy` while the App Store listing declares
   the real URL. The privacy URL is read from
   `store_metadata/ios/privacy_url.txt`, the same file that feeds the
   listing, so the two cannot drift apart.
3. Re-opens the .ipa it just built and verifies both URLs are actually
   inside it, refusing to upload otherwise. See "Verify a release
   artifact" below for why this checks the file rather than the flags.
4. Uploads the signed .ipa to App Store Connect via
   `xcrun altool --upload-app` (same API as `fastlane pilot upload`).
5. Reminds you to commit the pubspec bump + tag.

Useful flags:

- `./scripts/release_ios.sh --name 0.4.0` — bump marketing version too
  (e.g. `0.3.0+5` → `0.4.0+1`).
- `./scripts/release_ios.sh --no-bump` — re-cut the same `version+build`,
  e.g. when a previous upload was rejected by Apple before processing
  (uncommon).
- `./scripts/release_ios.sh --no-upload` — build only, skip upload.

If you'd rather drive each step yourself — pass both defines, and verify
afterwards:

```bash
cd app
flutter pub get
cd ios && pod install && cd ..
flutter build ipa --release \
  --dart-define=API_BASE_URL=https://bandao-api.ccmos.tw \
  --dart-define=PRIVACY_URL="$(cat store_metadata/ios/privacy_url.txt)"
./scripts/upload_ios.sh
```

Or upload via Xcode Organizer / Transporter manually if you don't want
to set up the App Store Connect API key (see operator setup below).

After upload, the build appears in App Store Connect → TestFlight →
internal testers can install immediately. Submit to App Store review
once smoke passes; first review can take 1–3 days.

### Verify a release artifact

Both release scripts check, after building and before uploading, that the
production URLs are really inside the artifact. Run the same check by hand
against any `.aab` or `.ipa` — including one downloaded from Play Console's
App bundle explorer, which is the only way to inspect what a past release
actually shipped:

```bash
# Android — one Dart snapshot per ABI, all of them must carry it
for lib in $(unzip -Z1 app-release.aab 'base/lib/*/libapp.so'); do
  unzip -p app-release.aab "$lib" > /tmp/snap
  grep -a -q -F 'https://bandao-api.ccmos.tw' /tmp/snap \
    && echo "ok  $lib" || echo "MISSING  $lib"
done

# iOS
unzip -p bandao_app.ipa 'Payload/Runner.app/Frameworks/App.framework/App' > /tmp/snap
grep -a -c -F 'https://bandao-api.ccmos.tw' /tmp/snap
```

Two things about this check are easy to get wrong:

- **It checks the artifact, not the build command.** A script can log the
  flags it believes it passed and still emit a binary without them. The
  artifact is what reaches users, so the artifact is what gets asserted.
- **It can only assert presence, never absence.** "Fail if the binary
  mentions `10.0.2.2`" is the obvious check and it does not work. Whether a
  dev loopback literal survives into a release artifact is not
  predictable: measured on two real bundles, a *correctly* built one has
  no `10.0.2.2:3000/privacy` (supplying `PRIVACY_URL` makes that fallback
  branch dead code, which gets shaken out) but still contains
  `http://10.0.2.2:9090`. An absence check would red-flag good releases on
  one URL and never fire on the other.

### App Review submission checklist (post-upload, pre-submit)

#### iOS (App Store Connect)

Driven by the 2.5.4 rejection of submission `2f88a54d-2b9a-4069-b5fa-88e2ed770187`
on 2026-05-15 — keep these in place for every future build that ships
`UIBackgroundModes: location`.

> **Distribution channel: UNLISTED, not public.** The 2026-05-26 re-rejection added
> Guideline 3.2 (Business): 班到 is a limited-audience business app and does not belong on
> the public App Store. We are moving to **Unlisted App Distribution**. On every submission:
> add the Review Note `This app is intended for unlisted distribution.`, and ensure the
> unlisted request has been filed (https://developer.apple.com/contact/request/unlisted-app/ — account Owner only).
> Full reply + 3.2 answers + checklist:
> `app/store_metadata/ios/app_review_replies/unlisted-distribution-2026-05-26.md`.

- [ ] **App Privacy form**: Verify "Precise Location" lists **both**
      use cases — "App Functionality" (the AppUser viewing their own
      trajectory in "我的工作日記") **and** "Other Purposes" (org-side
      admin records). If only one is listed, edit the data type and
      re-save before submitting.
- [ ] **Demo-day seeding**: On the demo Org / demo user that the
      App Review credentials grant access to, seed at least one full
      day of location pings so the "我的軌跡" tab has a visible
      polyline. Quickest path: open the app on a real device with
      the demo creds, **fill the required 地點 field** (the action
      buttons stay disabled until you do — since 0.4.3+5 every
      check-in carries a location label), tap 上班, drive / walk for
      a few minutes, tap 下班. Verify in the app that `/trajectory`
      shows the polyline before submitting.
      **Walk, don't stand still**: pings need 100m of movement AND 60s
      elapsed, so an indoor shift produces a single coordinate and no
      visible line — which is exactly what the reviewer would see.
- [ ] **Reviewer will meet the 地點 field**: a reviewer trying a
      check-in hits a required field with no obvious value to enter.
      Either seed a recent label on the demo account first (so the
      one-tap chips are populated and self-explanatory), or say in the
      review notes that any text is acceptable there. Untested with a
      reviewer as of 0.4.3+5.
- [ ] **App Review notes / message thread**: Paste the full "Reply body"
      of the most recent reply file in
      `app/store_metadata/ios/app_review_replies/` (currently
      `unlisted-distribution-2026-05-26.md`) into App Store Connect's
      "App Review Information → Notes" field, AND into the message
      thread of the rejected submission if you're resubmitting against
      the same conversation. Confirm the 3.2 Q5 billing answer and the
      demo creds before pasting.
- [ ] **Unlisted distribution**: Add Review Note
      `This app is intended for unlisted distribution.` and confirm the
      unlisted request form has been filed. Requires the build to be
      submitted to standard App Review (not beta/prerelease).

#### Android (Play Console)

Driven by the "缺少試用/訪客帳戶詳細資料" policy rejection of versionCode 4
on 2026-05-25 — keep these in place for every future first-time and
resubmit Play review.

- [ ] **App content → App access**: Choose "All or some functionality
      in my app is restricted" and add a sign-in section with the
      demo credentials (`demo / demo / <password>`). The third field on
      our login screen is the **org code (組織代碼)** — it does not map
      to Play's built-in Username/Password fields, so put it in the
      "Any other info" free-text box together with the in-app
      walkthrough (clock in/out, trajectory tab, history tab). Source
      copy lives in `app/store_metadata/android/app_review_replies/<rejection>-<date>.md`.
- [ ] **Demo-day seeding**: Same rule as iOS — seed at least one
      recent day of location pings on the demo user so 我的軌跡 has
      a visible polyline when the reviewer opens it.
- [ ] **Resubmit existing release**: For an App-access-only fix, no
      versionCode bump is needed; just go back to the rejected release
      in Play Console → Internal/Closed/Production and click "Send for
      review" again. If Play forces a new release (e.g. it asks for
      an updated .aab), bump `app/pubspec.yaml` to the next build
      number, copy `app/store_metadata/android/changelog/<old>.txt`
      to `<new>.txt`, rebuild per "Cut Android (.aab)" above, then
      upload.
- [ ] **Optional reply to Google Play**: If the policy-review status
      page exposes a "reply to Google Play" message box, paste the
      "Optional reviewer-facing reply" section from the same
      `app/store_metadata/android/app_review_replies/<rejection>-<date>.md`
      file.

### Capture iOS screenshots

App Store requires at least one set of iPhone (6.7"+) screenshots and —
because we ship to iPad — one set of iPad 12.9" screenshots. The
`app/scripts/take_screenshots.sh` wrapper automates this end-to-end:
boots each simulator, runs an integration test that logs in with a
test account and walks through `/login → /home → /history`, and
writes the PNGs straight into `app/store_metadata/ios/screenshots/`.

```bash
cd app
./scripts/take_screenshots.sh \
  --org-code  ABC123 \
  --username  test@example.com \
  --password  yourPassword
# (or set BANDAO_TEST_ORG_CODE / _USERNAME / _PASSWORD env vars)
```

Output:

```
store_metadata/ios/screenshots/
├── iphone_6.7/{01_login,02_home,03_history}.png
└── ipad_12.9/{01_login,02_home,03_history}.png
```

A few constraints to keep in mind:

- **Cold-start required**: the test asserts you land on `/login`. If
  the simulator still has a cached session from a prior run, wipe the
  app (`Device → Erase All Content and Settings`) or use a fresh
  simulator before re-running.
- **Test account needs Org membership**: the AppUser identified by
  the credentials must already belong to an Org so the post-login
  redirect lands on the home screen instead of forcing an Org-create
  flow.
- **History page is empty unless the test account has events**: if
  you want a populated `/history` screenshot, log in manually first
  on the same simulator, do a few clock-in / clock-out cycles, then
  run the script. Or accept the empty-state screenshot.
- **Running on a release build** (`flutter drive --release`) so the
  output has no debug banner — Apple will reject screenshots that
  show the red `DEBUG` ribbon.

Once the script finishes, eyeball the PNGs before committing. They
land in repo paths that ship to the store via §6.3 metadata upload.

### App Store Connect API key (one-time operator setup)

Required for `scripts/upload_ios.sh` and for any future fastlane-style
automation. Skip this if you're sticking with manual Transporter uploads.

1. Apple Developer Portal → Users and Access → Integrations →
   App Store Connect API → Generate API Key.
2. Name: `Bandao Upload`. Access role: `App Manager` (the minimum
   level that can upload builds).
3. **Download the .p8 file immediately** — Apple lets you download it
   exactly once. The file name is `AuthKey_<KEY_ID>.p8`.
4. Move it to altool's auto-discovery path:
   ```bash
   mkdir -p ~/.appstoreconnect/private_keys
   mv ~/Downloads/AuthKey_*.p8 ~/.appstoreconnect/private_keys/
   ```
5. Save a backup in the password manager as a single item titled
   "Bandao App Store Connect API Key":
   - Binary attachment: `AuthKey_<KEY_ID>.p8`
   - Custom field: `Key ID` (≈10 alphanumeric chars)
   - Custom field: `Issuer ID` (UUID, e.g. `12345678-1234-1234-1234-123456789012`)
   - Notes: when the key was generated, role granted, what to do if lost.
6. If the key is ever lost: Apple Developer Portal → Users and Access
   → Integrations → revoke the old key + generate a new one. Then
   update Bitwarden + the local `~/.appstoreconnect/private_keys/`
   folder.

### Store-side review tips

Both stores are sensitive to:

- **Privacy nutrition / Data Safety** must match what the app actually
  does. Bandao declares: email + location + device id (linked to
  identity, app functionality), crash diagnostics + performance data
  (not linked, app functionality). No third-party sharing, no tracking.
- **Location justification**: Bandao uses When-In-Use on iOS + Foreground
  Service on Android — no Always, no ACCESS_BACKGROUND_LOCATION. In the
  submit notes, explicitly state: "tracking starts only after the user
  taps 上班; iOS displays the blue indicator while backgrounded; tap 下班
  ends tracking; we never need geofence or terminated-state location."
- **Foreground service permission** (Play): attach a screenshot of the
  「工作期間定位追蹤中」sticky notification when filling the background
  location justification form.

### Rollback

If a shipped build is bad:

- **TestFlight / Play Internal Testing**: just don't promote that build
  further; cut a hotfix patch (bump build number, fix the bug, re-cut).
- **App Store Production**: previous version stays available until the
  new one is approved; if the new one is approved-and-broken, the
  fastest path is another patch through expedited review (Apple grants
  these for genuine prod issues).
- **Play Production**: the staged-rollout slider can be paused or rolled
  back to a smaller percentage. Cut a hotfix to replace the bad build
  entirely.

In all cases there is no database migration to revert — the app talks
to the same prod api regardless of build.

## Out-of-scope (tracked in `ROADMAP.md`)

- `/readyz` endpoint with deep dependency checks (Mongo ping).
- Centralized log aggregation / metrics (Loki, Sentry, Grafana).
- Staging environment.
- Multi-region or HA Mongo.
- Backup promotion from daily → weekly → monthly snapshots.
- Automated alerting from a failed restore drill.
