#!/usr/bin/env bash
# Drives the real CLI against a running development server: two computers with
# the same day must log in, sync, and still count that day once.
# Usage: scripts/e2e.sh [ionic binary] [server URL]
set -euo pipefail
ionic=$(realpath "${1:-cli/target/release/ionic}")
url="${2:-http://localhost:3460}"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
jar="$work/cookies"; user="e2e-$RANDOM$RANDOM"
web() { curl -fsS -b "$jar" -c "$jar" -H "Origin: $url" "$@"; }
csrf() { grep -o 'name="csrf" value="[^"]*"' | head -1 | cut -d'"' -f4; }
fail() { echo "FAIL: $1" >&2; exit 1; }

web -o /dev/null -X POST "$url/auth/dev" --data-urlencode "name=$user"
token=$(web "$url/welcome" | csrf)
web -o /dev/null -X POST "$url/welcome" --data-urlencode "csrf=$token" -d "handle=$user&public=1&age=1"

login() {
  IONIC_HOME="$work/$1" "$ionic" login --server "$url" >"$work/$1.log" 2>&1 </dev/null &
  local pid=$! code=
  for _ in $(seq 50); do
    code=$(grep -oE 'code=[A-Z0-9-]+' "$work/$1.log" | head -1 | cut -d= -f2) && [ -n "$code" ] && break
    sleep 0.1
  done
  [ -n "$code" ] || { cat "$work/$1.log"; fail "no link code"; }
  local token; token=$(web "$url/link?code=$code" | csrf)
  web -o /dev/null -X POST "$url/link" --data-urlencode "csrf=$token" -d "code=$code&decision=approve"
  wait "$pid" || { cat "$work/$1.log"; fail "login"; }
}

for pc in a b; do IONIC_HOME="$work/$pc" "$ionic" demo >/dev/null; login "$pc"; IONIC_HOME="$work/$pc" "$ionic" sync; done

day=$(date -d yesterday +%F)
local_you=$(IONIC_HOME="$work/a" "$ionic" --date "$day" --plain | grep -oE 'Your time ([0-9]+h )?[0-9]+m' | head -1 | cut -c11-)
page=$(web "$url/app?day=$day" | sed 's/<[^>]*>/ /g' | tr -s ' \n' ' ')
grep -q "Your time $local_you" <<<"$page" || fail "web and CLI disagree: CLI says $local_you, web says $(grep -oE 'Your time ([0-9]+h )?[0-9]+m' <<<"$page" | head -1)"
echo "two computers, one day: $local_you on both"

IONIC_HOME="$work/a" "$ionic" fix 03:00-03:10 --date "$day" --state working --project e2e-fix
IONIC_HOME="$work/a" "$ionic" sync
web "$url/app?day=$day" | grep -q e2e-fix || fail "correction did not reach the web"
echo "correction synced"
curl -fsS "$url/@$user" | grep -q e2e-fix && fail "public page shows an unpublished project"
echo "public page hides project names"
IONIC_HOME="$work/a" "$ionic" logout
echo PASS
