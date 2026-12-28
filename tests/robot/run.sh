#!/usr/bin/env bash
# Build the Rust binaries and run the Robot suites.
#   tests/robot/run.sh              all but the Docker suite
#   tests/robot/run.sh --docker     everything
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$PWD/build}
for d in gateway node client console; do (cd "$root/$d" && cargo build -q --bins); done
venv=${ROBOT_VENV:-$PWD/.venv}
[ -x "$venv/bin/robot" ] || { python3 -m venv "$venv" && "$venv/bin/pip" install -q -r requirements.txt; }
exclude=(--exclude docker)
[ "${1:-}" = --docker ] && exclude=()
exec "$venv/bin/robot" ${exclude[@]+"${exclude[@]}"} --outputdir results \
  --variable "BIN:$CARGO_TARGET_DIR/debug" --variable "ROOT:$root" .
