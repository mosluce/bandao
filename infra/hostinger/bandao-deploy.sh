#!/usr/bin/env bash
# Pull-based deploy for the bandao stack.
#
#   bandao-deploy                     deploy new :main images (run by the timer)
#   bandao-deploy pin <svc> <tag>     deploy <tag> and stop following :main
#   bandao-deploy unpin <svc>         follow :main again
#   bandao-deploy status              show images, pins and containers
#   bandao-deploy compose <args...>   docker compose with the right files
#
# <svc> is `api` or `admin-web`; <tag> is a commit SHA published by CI.
# Images are recorded by digest, so a reboot never changes the version. An
# image that fails its health check is reverted and not retried; the unit
# keeps failing until a different image is published.
set -Eeuo pipefail

BANDAO_DIR=${BANDAO_DIR:-/opt/bandao}
REGISTRY=${BANDAO_REGISTRY:-ghcr.io/mosluce}
WAIT_TIMEOUT=${BANDAO_WAIT_TIMEOUT:-120}
IMAGES="$BANDAO_DIR/images.env"
STATE="$BANDAO_DIR/state"

die() { echo "bandao-deploy: $*" >&2; exit 1; }
log() { echo "bandao-deploy: $*"; }

compose() {
  docker compose --project-directory "$BANDAO_DIR" --env-file "$IMAGES" \
    -f "$BANDAO_DIR/compose.yaml" "$@"
}

var_of() {
  case "$1" in
    api) echo API_IMAGE ;;
    admin-web) echo ADMIN_WEB_IMAGE ;;
    *) die "unknown service: $1 (expected api or admin-web)" ;;
  esac
}

current() { sed -n "s/^$(var_of "$1")=//p" "$IMAGES"; }

record() { # svc image
  local var tmp
  var=$(var_of "$1")
  tmp=$(mktemp "$IMAGES.XXXXXX")
  sed "s|^$var=.*|$var=$2|" "$IMAGES" > "$tmp"
  chmod 0644 "$tmp"
  mv "$tmp" "$IMAGES"
}

resolve() { # svc tag -> repo@digest
  local repo="$REGISTRY/bandao-$1" out digest
  out=$(docker pull "$repo:$2") || return 1
  digest=$(sed -n 's/^Digest: //p' <<<"$out")
  [[ "$digest" == sha256:* ]] || return 1
  echo "$repo@$digest"
}

start() { compose up -d --no-deps --wait --wait-timeout "$WAIT_TIMEOUT" "$1"; }

roll() { # svc image
  local svc=$1 next=$2 prev
  prev=$(current "$svc")
  log "$svc: $prev -> $next"
  record "$svc" "$next"
  if start "$svc"; then
    rm -f "$STATE/failed.$svc"
    log "$svc: healthy"
    return 0
  fi
  echo "$next" > "$STATE/failed.$svc"
  compose logs --tail 50 "$svc" >&2 || true
  record "$svc" "$prev"
  if start "$svc"; then
    log "$svc: $next failed its health check, reverted to $prev" >&2
  else
    log "$svc: $next failed and the previous image did not recover either" >&2
  fi
  return 1
}

follow_main() {
  local svc next rc=0
  for svc in api admin-web; do
    if [[ -e "$STATE/pin.$svc" ]]; then
      log "$svc: pinned to $(cat "$STATE/pin.$svc"), skipping"
      continue
    fi
    if ! next=$(resolve "$svc" main); then
      log "$svc: cannot pull :main" >&2
      rc=1
    elif [[ "$next" == "$(current "$svc")" ]]; then
      :
    elif [[ "$next" == "$(cat "$STATE/failed.$svc" 2>/dev/null || true)" ]]; then
      log "$svc: $next already failed, waiting for a new image" >&2
      rc=1
    else
      roll "$svc" "$next" || rc=1
    fi
  done
  return $rc
}

[[ -r "$IMAGES" ]] || die "missing $IMAGES — run install.sh first"
mkdir -p "$STATE"

cmd=${1:-auto}
case "$cmd" in
  auto | pin | unpin)
    exec 9> "$STATE/lock"
    flock -w 300 9 || die "another deploy is running"
    ;;
esac

case "$cmd" in
  auto) follow_main ;;
  pin)
    [[ $# -eq 3 ]] || die "usage: bandao-deploy pin <svc> <tag>"
    var_of "$2" > /dev/null
    image=$(resolve "$2" "$3") || die "cannot pull $2:$3"
    # Pin before rolling so the timer cannot undo a rollback mid-incident.
    echo "$3" > "$STATE/pin.$2"
    [[ "$image" == "$(current "$2")" ]] || roll "$2" "$image"
    ;;
  unpin)
    [[ $# -eq 2 ]] || die "usage: bandao-deploy unpin <svc>"
    var_of "$2" > /dev/null
    rm -f "$STATE/pin.$2"
    log "$2: following :main from the next run"
    ;;
  status)
    cat "$IMAGES"
    for f in "$STATE"/pin.* "$STATE"/failed.*; do
      [[ -e "$f" ]] && echo "$(basename "$f"): $(cat "$f")"
    done
    compose ps
    ;;
  compose) shift; compose "$@" ;;
  *) die "unknown command: $cmd" ;;
esac
