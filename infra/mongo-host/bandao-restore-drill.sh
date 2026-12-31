#!/usr/bin/env bash
# Monthly restore drill: pull latest daily/*.age, decrypt, restore into a
# scratch DB, assert non-trivial document counts, drop the scratch DB.
#
# The operator's age private key is supplied via:
#   - SOPS / a sealed file unlocked at drill time, or
#   - stdin (--key -), or
#   - $AGE_IDENTITY_FILE pointing at a temporary mount.
# This script accepts the key path as $AGE_IDENTITY_FILE; it must NOT be
# stored permanently on the Mongo host.
#
# Required env (typically sourced from the same /etc/bandao-backup.env
# plus AGE_IDENTITY_FILE):
#   MONGO_URI, S3_BUCKET, S3_REGION, S3_ACCESS_KEY_ID, S3_SECRET_ACCESS_KEY
#   AGE_IDENTITY_FILE  path to private key file (deleted after run)
#   ASSERT_COLLECTION  collection name expected to be non-empty (e.g. "checkin_events")
#   ASSERT_MIN_COUNT   minimum acceptable document count (e.g. 1)

set -Eeuo pipefail

ENV_FILE=${BANDAO_BACKUP_ENV:-/etc/bandao-backup.env}
if [[ -r "$ENV_FILE" ]]; then
  # shellcheck disable=SC1090
  set -a; . "$ENV_FILE"; set +a
fi

: "${MONGO_URI:?missing MONGO_URI}"
: "${S3_BUCKET:?missing S3_BUCKET}"
: "${S3_REGION:?missing S3_REGION}"
: "${S3_ACCESS_KEY_ID:?missing S3_ACCESS_KEY_ID}"
: "${S3_SECRET_ACCESS_KEY:?missing S3_SECRET_ACCESS_KEY}"
: "${AGE_IDENTITY_FILE:?missing AGE_IDENTITY_FILE (path to private key, off-host)}"
: "${ASSERT_COLLECTION:=checkin_events}"
: "${ASSERT_MIN_COUNT:=1}"

prefix="${S3_PREFIX:-}"
prefix="${prefix%/}"
[[ -n "$prefix" ]] && prefix="${prefix}/"

scratch_db="bandao_restore_drill_$(date -u +%s)"

export AWS_ACCESS_KEY_ID="$S3_ACCESS_KEY_ID"
export AWS_SECRET_ACCESS_KEY="$S3_SECRET_ACCESS_KEY"
export AWS_DEFAULT_REGION="$S3_REGION"
if [[ -n "${S3_ENDPOINT_URL:-}" ]]; then
  # Cloudflare's dashboard shows the endpoint with the bucket appended. Used
  # as is, objects land under <bucket>/daily/, outside the lock and lifecycle.
  if [[ ! "$S3_ENDPOINT_URL" =~ ^https://[^/]+$ ]]; then
    echo "S3_ENDPOINT_URL must be https://<host> with no path" >&2
    exit 64
  fi
  export AWS_ENDPOINT_URL_S3="$S3_ENDPOINT_URL"
  # R2 does not accept every checksum newer AWS clients add by default.
  export AWS_REQUEST_CHECKSUM_CALCULATION=when_required
  export AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
fi

# With MONGO_CONTAINER set, the MongoDB tools run inside that container, so
# the host needs none of them and versions always match the server.
mongo_tool() {
  if [[ -n "${MONGO_CONTAINER:-}" ]]; then
    docker exec -i "$MONGO_CONTAINER" "$@"
  else
    "$@"
  fi
}

# Names start with a UTC timestamp, so the last one sorted is the newest.
# Not `aws s3api`: Ubuntu 26.04 packages an awscli whose s3api commands all
# fail under its Python 3.14 ("badly formed help string").
name=$(aws s3 ls "s3://$S3_BUCKET/${prefix}daily/" \
  | awk '$4 ~ /\.archive\.gz\.age$/ { print $4 }' | sort | tail -1) || true
if [[ -z "$name" ]]; then
  echo "no daily backups found in s3://$S3_BUCKET/${prefix}daily/" >&2
  exit 70
fi
latest="${prefix}daily/$name"

logger -t bandao-restore-drill "drill against $latest into $scratch_db"

# Restore into scratch DB, then count + drop.
trap 'mongo_tool mongosh "$MONGO_URI" --quiet --eval "db.getSiblingDB(\"$scratch_db\").dropDatabase()" </dev/null >/dev/null 2>&1 || true' EXIT

aws s3 cp --no-progress "s3://$S3_BUCKET/$latest" - \
  | age -d -i "$AGE_IDENTITY_FILE" \
  | mongo_tool mongorestore --uri="$MONGO_URI" --gzip --archive --nsFrom="${MONGO_DB}.*" --nsTo="${scratch_db}.*"

count=$(mongo_tool mongosh "$MONGO_URI" --quiet --eval \
  "print(db.getSiblingDB('$scratch_db').getCollection('$ASSERT_COLLECTION').countDocuments({}))" </dev/null)

if (( count < ASSERT_MIN_COUNT )); then
  logger -t bandao-restore-drill "FAIL: $ASSERT_COLLECTION has $count docs (need >= $ASSERT_MIN_COUNT)"
  echo "drill failed: $ASSERT_COLLECTION count=$count expected>=$ASSERT_MIN_COUNT" >&2
  exit 1
fi

logger -t bandao-restore-drill "OK: $ASSERT_COLLECTION docs=$count from $latest"
echo "drill OK: $latest restored, $ASSERT_COLLECTION count=$count"
