#!/bin/bash
set -euo pipefail
src="$(dirname "$0")/../apps/desktop/assets/Singularity.png"
out=${1:?Specify an output .icns path}
work=$(mktemp -d "${TMPDIR:-/tmp}/singularity-icon.XXXXXX")
trap 'rm -rf "$work"' EXIT
icons="$work/Singularity.iconset"
mkdir "$icons"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        pixels=$((size * scale))
        name="icon_${size}x${size}"
        if [[ $scale == 2 ]]; then name+="@2x"; fi
        sips -z "$pixels" "$pixels" "$src" --out "$icons/$name.png" >/dev/null
    done
done
iconutil -c icns "$icons" -o "$out"
