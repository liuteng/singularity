#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=14.0
profile=${PROFILE:-release}
case "$profile" in
  release) set -- --release ;;
  debug) set -- ;;
  *) exit 2 ;;
esac
for cpu in aarch64 x86_64; do
  cargo build --locked -p singularity-station --target "$cpu-apple-darwin" "$@"
done
mkdir -p target/universal
out=target/universal/singularity-station
lipo -create target/{aarch64,x86_64}-apple-darwin/"$profile"/singularity-station -output "$out"
strip -S "$out"
codesign --force --sign - "$out"
for cpu in arm64 x86_64; do lipo -archs "$out" | grep -qw "$cpu"; done
lipo -archs "$out"
codesign --verify --strict --all-architectures "$out"
xcrun vtool -show-build "$out" | grep -E 'platform|minos'
