#!/bin/bash
# Run from any directory. Test identities are temporary and inference is simulated.
set -euo pipefail
cd "$(dirname "$0")/.."
relay=${SG_TEST_RELAY:-}
for key in ${!SG_@}; do unset "$key"; done
unset PYTHONOPTIMIZE
python3 -m unittest discover -s tests -p 'test_*.py'
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
mkdir -p "$CARGO_TARGET_DIR"
CARGO_TARGET_DIR=$(cd "$CARGO_TARGET_DIR" && pwd)
host=$(rustc -vV | sed -n 's/^host: //p')
args=(--locked --target "$host")
packages=(--workspace)
if [[ "$host" == *-apple-darwin ]]; then
    export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
    cargo build "${args[@]}" -p singularity-desktop
else
    packages+=(--exclude singularity-desktop)
fi
cargo test "${args[@]}" "${packages[@]}"
cargo build "${args[@]}" -p singularity-station --bin singularity-station
cargo build "${args[@]}" -p singularity-gateway --example native

out="$CARGO_TARGET_DIR/$host/debug"
export SG_BINARY="$out/singularity-station" SG_NATIVE="$out/examples/native"
python3 tests/enrollment_test.py
python3 tests/console_test.py
python3 tests/integration.py
if [[ -n "$relay" ]]; then
    SG_TEST_RELAY="$relay" python3 tests/integration.py
fi
python3 tests/bridge-smoke.py
