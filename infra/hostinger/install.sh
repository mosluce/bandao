#!/usr/bin/env bash
# Installs or updates the bandao stack definition on the production host.
# Safe to re-run: existing *.env files and images.env are never overwritten.
# Starts nothing and enables nothing; DEPLOY.md lists the next steps.
set -Eeuo pipefail

[[ $(id -u) -eq 0 ]] || { echo "run as root" >&2; exit 1; }
SRC=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
DIR=/opt/bandao

install -d -m 0755 "$DIR"
install -d -m 0700 "$DIR/state"
install -m 0644 "$SRC/compose.yaml" "$SRC/mongo-init.js" "$DIR/"
install -m 0755 "$SRC/bandao-deploy.sh" /usr/local/sbin/bandao-deploy
install -m 0644 "$SRC/bandao-deploy.service" "$SRC/bandao-deploy.timer" /etc/systemd/system/

umask 077

if [[ ! -e "$DIR/mongo.env" && ! -e "$DIR/api.env" ]]; then
  # Hex only: base64 emits / and +, which must be percent-encoded in a URI.
  root_pw=$(openssl rand -hex 32)
  app_pw=$(openssl rand -hex 32)
  backup_pw=$(openssl rand -hex 32)
  cat > "$DIR/mongo.env" <<ENV
MONGO_INITDB_ROOT_USERNAME=root
MONGO_INITDB_ROOT_PASSWORD=$root_pw
BANDAO_APP_PASSWORD=$app_pw
BANDAO_BACKUP_PASSWORD=$backup_pw
ENV
  cat > "$DIR/api.env" <<ENV
BANDAO_LISTEN_ADDR=0.0.0.0:8080
BANDAO_MONGO_URI=mongodb://bandao:$app_pw@mongo:27017/bandao?authSource=admin
BANDAO_MONGO_DB=bandao
BANDAO_COOKIE_SECURE=true
BANDAO_ALLOWED_ORIGIN=https://bandao-admin.ccmos.tw
BANDAO_SESSION_TTL_SECONDS=1209600
BANDAO_SECRET_KEY=$(openssl rand -base64 32)
ADMIN_WEB_BASE_URL=https://bandao-admin.ccmos.tw
RESEND_FROM_ADDRESS=班到 <noreply@bandao.ccmos.tw>
RESEND_API_KEY=
ENV
  echo "generated $DIR/mongo.env and $DIR/api.env"
elif [[ ! -e "$DIR/mongo.env" || ! -e "$DIR/api.env" ]]; then
  echo "only one of mongo.env / api.env exists in $DIR; their passwords must match, so restore the other by hand" >&2
  exit 1
fi

[[ -e "$DIR/tunnel.env" ]] || echo "TUNNEL_TOKEN=" > "$DIR/tunnel.env"

if [[ ! -e "$DIR/images.env" ]]; then
  cat > "$DIR/images.env" <<ENV
API_IMAGE=ghcr.io/mosluce/bandao-api:main
ADMIN_WEB_IMAGE=ghcr.io/mosluce/bandao-admin-web:main
ENV
  chmod 0644 "$DIR/images.env"
fi

systemctl daemon-reload
echo "installed. Fill in TUNNEL_TOKEN and RESEND_API_KEY under $DIR, then follow DEPLOY.md."
