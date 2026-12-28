#!/usr/bin/env bash
# Acceptance: a marker sent patient -> node must not appear in the relay's
# memory or logs. The patient's memory is the positive control: if the marker
# isn't found there, the method proves nothing. The node's count is only
# informational. Run from anywhere in the repository; needs Docker.
set -euo pipefail
cd "$(dirname "$0")/../.."
docker run --rm -i --cap-add SYS_PTRACE -v "$PWD":/src:ro \
  -v uncle-cargo:/usr/local/cargo/registry -v uncle-target:/target \
  -e CARGO_TARGET_DIR=/target rust:1.95-bookworm bash -s <<'IN'
set -euo pipefail
cp -r /src/contracts /src/gateway /src/node /src/client /tmp/
(cd /tmp/gateway && cargo build -q)
(cd /tmp/node && cargo build -q)
(cd /tmp/client && cargo build -q --example probe)
cd /tmp
/target/debug/uncle-gateway dev 127.0.0.1:8700 >relay.log 2>&1 & R=$!
PUB=$(/target/debug/uncle-node init /tmp/data ward-a)
sleep 1
/target/debug/uncle-node run ws://127.0.0.1:8700 /tmp/data --allow-unreviewed-content >node.log 2>&1 & N=$!
sleep 1
/target/debug/examples/probe ws://127.0.0.1:8700 ward-a "$PUB" SYNTHETIC- MEMCHECK-9c41d7 >out 2>client.log & C=$!
for _ in $(seq 60); do grep -q '^ok' out && break; sleep 1; done
grep -q '^ok' out || { echo "FAIL: no reply"; cat client.log node.log; exit 1; }
read -r RH RT < <(/target/debug/memscan $R SYNTHETIC- MEMCHECK-9c41d7)
read -r NH NT < <(/target/debug/memscan $N SYNTHETIC- MEMCHECK-9c41d7)
read -r CH CT < <(/target/debug/memscan $C SYNTHETIC- MEMCHECK-9c41d7)
LOG=$(grep -c 'SYNTHETIC-MEMCHECK' relay.log || true)
echo "relay:   $RH hits in $RT bytes of memory, $LOG in logs"
echo "node:    $NH hits in $NT bytes (informational)"
echo "patient: $CH hits in $CT bytes (control)"
kill $C $N $R
if [ "$RH" = 0 ] && [ "$LOG" = 0 ] && [ "$RT" -gt 0 ] && [ "$CH" -gt 0 ]; then
  echo PASS
else
  echo FAIL; exit 1
fi
IN
