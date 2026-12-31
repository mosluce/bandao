#!/bin/bash
# Exercises the hooks in throwaway repositories.
set -uo pipefail
hooks="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fail=0
check() { # description, expected (ok|blocked), command...
    local d="$1" want="$2" got=ok; shift 2
    "$@" > "$tmp/out" 2>&1 || got=blocked
    if [ "$got" = "$want" ]; then echo "ok - $d"; else echo "FAIL - $d"; cat "$tmp/out"; fail=1; fi
}
git init -q --bare "$tmp/remote.git"
git init -q -b main "$tmp/r"; cd "$tmp/r" || exit 1
git config user.name t; git config user.email t@example.com; git config commit.gpgsign false
git config core.hooksPath "$hooks"; git config bandao.customerTerms "$tmp/terms"
git remote add origin "$tmp/remote.git"

echo hi > a.txt; git add .
check "missing term list blocks" blocked git commit -m init
printf '# only comments\n\n' > "$tmp/terms"
check "empty term list blocks" blocked git commit -m init
printf 'acmecorp\n測試客戶\nerp\\.example\\.org\n' > "$tmp/terms"
check "clean commit passes" ok git commit -m init
echo 'for AcmeCorp only' > b.txt; git add .
check "term in content blocks, ignoring case" blocked git commit -m x
grep -q 'b.txt:1' "$tmp/out" && ! grep -qi acmecorp "$tmp/out" || { echo "FAIL - reports location only"; fail=1; }
echo '給測試客戶' > b.txt; git add .
check "Chinese term blocks" blocked git commit -m x
echo '++ acmecorp' > b.txt; git add .
check "line starting with ++ blocks" blocked git commit -m x
git rm -qf --cached b.txt; rm b.txt; echo x > 測試客戶.md; git add .
check "term in a file name blocks" blocked git commit -m x
git rm -qf 測試客戶.md; echo ok > c.txt; git add .
check "term in the message blocks" blocked git commit -m 'fix for acmecorp'
echo 'integrity acmecorp' > pnpm-lock.yaml; git add .
check "lockfiles are ignored" ok git commit -m locks
check "clean push passes" ok git push origin main
echo acmecorp > d.txt; git add .; git commit -q --no-verify -m bypass
git rm -q d.txt; git commit -q -m remove
check "push blocks a term that a later commit removed" blocked git push origin main
git reset -q --hard origin/main
echo acmecorp > e.txt; git add .; git commit -q --no-verify -m old
git rm -q e.txt
check "removing a term is allowed" ok git commit -m cleanup
printf 'acmecorp\n(\n' > "$tmp/terms"; echo y > f.txt; git add .
check "invalid pattern blocks" blocked git commit -m x
exit $fail
