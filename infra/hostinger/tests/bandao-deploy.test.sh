#!/usr/bin/env bash
# Exercises bandao-deploy.sh against a stub docker. No daemon needed.
set -Eeuo pipefail
SCRIPT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/bandao-deploy.sh"
T=$(mktemp -d "${TMPDIR:-/tmp}/bandao-deploy-test.XXXXXX"); trap 'rm -rf "$T"' EXIT
mkdir -p "$T/bin" "$T/tags"
export T BANDAO_DIR="$T/opt" PATH="$T/bin:$PATH"

# `up` is unhealthy whenever the recorded image for the service ends in "bad".
cat > "$T/bin/docker" <<'STUB'
#!/usr/bin/env bash
echo "$*" >> "$T/calls"
if [[ $1 == pull ]]; then
  name=${2##*/}; f="$T/tags/${name/:/_}"
  [[ -e $f ]] || exit 1
  echo "Digest: sha256:$(cat "$f")"
elif [[ " $* " == *" up "* ]]; then
  svc=${!#}; var=API_IMAGE; [[ $svc == admin-web ]] && var=ADMIN_WEB_IMAGE
  ! grep -q "^$var=.*bad$" "$BANDAO_DIR/images.env"
fi
STUB
printf '#!/bin/sh\nexit 0\n' > "$T/bin/flock"
chmod +x "$T/bin/"*

reset() {
  rm -rf "$BANDAO_DIR" "$T/calls"; mkdir -p "$BANDAO_DIR"
  printf 'API_IMAGE=ghcr.io/mosluce/bandao-api@sha256:a1\nADMIN_WEB_IMAGE=ghcr.io/mosluce/bandao-admin-web@sha256:w1\n' > "$BANDAO_DIR/images.env"
  echo a1 > "$T/tags/bandao-api_main"; echo w1 > "$T/tags/bandao-admin-web_main"
}
run() { bash "$SCRIPT" "$@" > "$T/out" 2>&1; }
image() { grep -q "^$1=.*sha256:$2$" "$BANDAO_DIR/images.env"; }
ups() { grep -c ' up ' "$T/calls" || true; }
ok() { echo "ok - $1"; }
trap 'echo "FAILED at line $LINENO"; cat "$T/out"' ERR

reset; run; [[ $(ups) == 0 ]]; ok "unchanged images restart nothing"

reset; echo a2 > "$T/tags/bandao-api_main"; run
image API_IMAGE a2; image ADMIN_WEB_IMAGE w1; [[ $(ups) == 1 ]]; ok "only the changed service rolls"

reset; echo a2bad > "$T/tags/bandao-api_main"
if run; then false; fi
image API_IMAGE a1; [[ $(ups) == 2 ]]; ok "unhealthy image is reverted and reported"
if run; then false; fi
[[ $(ups) == 2 ]]; ok "failed image is not retried but still reported"
echo a3 > "$T/tags/bandao-api_main"; run; image API_IMAGE a3
[[ ! -e "$BANDAO_DIR/state/failed.api" ]]; ok "next good image clears the failure"

reset; echo a0 > "$T/tags/bandao-api_old"; run pin api old; image API_IMAGE a0
run; image API_IMAGE a0; ok "pin survives the timer"
run unpin api; run; image API_IMAGE a1; ok "unpin follows main again"

reset; rm "$T/tags/bandao-api_main"; echo w2 > "$T/tags/bandao-admin-web_main"
if run; then false; fi
image API_IMAGE a1; image ADMIN_WEB_IMAGE w2; ok "a pull failure does not block the other service"

reset; if run pin nope x; then false; fi; ok "unknown service is rejected"
