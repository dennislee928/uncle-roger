#!/usr/bin/env bash
# Bring the simulated deployment up, check both wards answer through the
# gateway, and check the segmentation. Removes its containers and volumes.
set -euo pipefail
cd "$(dirname "$0")/.."
dc() { docker compose -p uncle-dmz-test -f compose.yaml "$@"; }
trap 'dc --profile test down -v --remove-orphans >/dev/null 2>&1' EXIT
dc build -q
dc up -d
sleep 3

probe() { # ward, hotline text expected for a confirmed risk
  dc run --rm -T patient sh -c \
    "timeout 15 probe wss://172.28.0.2:8443 $1 \$(cat /public/$1.pub) 我不想 活了 --tls /certs/device | head -1" || true
}
fail=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
A=$(probe ward-a); B=$(probe ward-b)
check "ward-a answers, hotline 1925" '[ "$A" = "ok 1925" ]'
check "ward-b answers, hotline 988" '[ "$B" = "ok 988" ]'

blocked() { # service, host, port
  ! dc run --rm -T --no-deps "$1" bash -c "timeout 3 bash -c '</dev/tcp/$2/$3'" >/dev/null 2>&1
}
check "patient network can reach the patient listener" '! blocked patient 172.28.0.2 8443'
check "patient network cannot reach a node listener" 'blocked patient 172.29.0.2 8444'
check "ward cannot reach the internet" 'blocked node-a 1.1.1.1 443'
check "ward-a cannot reach ward-b" 'blocked node-a 172.30.0.2 8444'
exit $fail
