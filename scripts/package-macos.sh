#!/bin/bash
# Build the portable Universal 2 archive without replacing a running development app.
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
export MACOSX_DEPLOYMENT_TARGET=14.0
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
# Keep local account and checkout paths out of Rust diagnostics in distributed builds.
if [[ -z "${RUSTFLAGS:-}${CARGO_ENCODED_RUSTFLAGS:-}" ]]; then
    export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build/user"$'\x1f'"--remap-path-prefix=$PWD=/build/singularity"
fi
version=$(python3 scripts/release.py version)
out=target/dist
mkdir -p "$out"
stage=$(mktemp -d "$out/.macos.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bundle="$stage/Singularity.app"
app="$bundle/Contents"
archive="Singularity-v$version-macOS-Universal.zip"
mkdir -p "$app/MacOS" "$app/Resources"
bash scripts/build-icon.sh "$app/Resources/Singularity.icns"
cp LICENSE "$app/Resources/LICENSE.txt"
cp apps/desktop/assets/icons/LICENSE "$app/Resources/Lucide-LICENSE.txt"
for arch in aarch64 x86_64; do
    cargo build --release --locked --target "$arch-apple-darwin" -p singularity-desktop
done
lipo -create "$CARGO_TARGET_DIR"/{aarch64,x86_64}-apple-darwin/release/singularity-desktop -output "$app/MacOS/Singularity"
lipo -archs "$app/MacOS/Singularity"
strip -S "$app/MacOS/Singularity"
cp apps/desktop/Info.plist "$app/"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Info.plist"
codesign --force --sign - "$bundle"
codesign --verify --deep --strict --all-architectures "$bundle"
ditto -c -k --norsrc --noextattr --keepParent "$bundle" "$stage/$archive"
python3 scripts/release.py macos --directory "$stage"
mkdir "$stage/extracted"
ditto -x -k "$stage/$archive" "$stage/extracted"
check="$stage/extracted/Singularity.app"
codesign --verify --deep --strict --all-architectures "$check"
test "$("$check/Contents/MacOS/Singularity" --version)" = "Singularity $version"
mv "$stage/$archive" "$out/$archive"
echo "Verified $out/$archive"
