#!/usr/bin/env bash
# Blocks until the newest api run on main has succeeded, and fails if it did
# not. The production host deploys each image as soon as it is published, and
# the api takes several times longer to build, so without this the new
# admin-web would run against an api that lacks the fields it reads.
#
# The newest run is the right one even when this commit did not touch api/:
# the admin-web built here includes every earlier commit, and runs on main are
# serialized, so the newest api run covers the older ones too.
set -uo pipefail

INTERVAL=${WAIT_INTERVAL:-20}
ATTEMPTS=${WAIT_ATTEMPTS:-150}

for ((i = 1; i <= ATTEMPTS; i++)); do
  if state=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/api.yml/runs?branch=main&event=push&per_page=1" \
      --jq '.workflow_runs[0] // empty | "\(.status) \(.conclusion) \(.html_url)"'); then
    read -r status conclusion url <<<"$state"
    if [[ -z "$state" || "$status $conclusion" == "completed success" ]]; then
      echo "api is published: ${url:-no api run yet}"
      exit 0
    elif [[ "$status" == completed ]]; then
      echo "::error::The newest api run on main ended as '$conclusion', so admin-web is not published. Fix or re-run it, then re-run this job: $url"
      exit 1
    fi
    echo "waiting for api ($status): $url"
  else
    echo "could not read the api run, retrying"
  fi
  sleep "$INTERVAL"
done
echo "::error::Gave up waiting for the api run on main. Re-run this job once it finishes."
exit 1
