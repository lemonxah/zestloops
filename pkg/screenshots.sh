#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

drawn=$(mktemp -d)
trap 'rm -rf "$drawn"' EXIT
cargo run --locked -p zestloops --example screenshots -- "$drawn"
mkdir -p images/screenshots
for picture in "$drawn"/*.png; do
    name=$(basename "$picture" .png)
    magick "$picture" -resize 2000x -dither None -colors 256 -strip -define png:compression-level=9 "PNG8:images/screenshots/${name%-*}.png"
done
