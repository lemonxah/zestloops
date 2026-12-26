#!/bin/bash
set -euo pipefail

USAGE="usage: pkg/stage.sh DESTINATION [RELEASE_DIR]"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
DEST="${1:?$USAGE}"
BUILD="${2:-$ROOT/target/release}"
ICONS="$DEST/share/icons/hicolor/scalable"

install -Dm755 "$BUILD/zestloops" "$DEST/bin/zestloops"
install -Dm755 "$BUILD/zestloops-plugin-host" "$DEST/lib/zestloops/zestloops-plugin-host"
install -Dm644 "$ROOT/dist/zestloops.desktop" "$DEST/share/applications/zestloops.desktop"
install -Dm644 "$ROOT/dist/zestloops.xml" "$DEST/share/mime/packages/zestloops.xml"
install -Dm644 "$ROOT/images/zestloops.svg" "$ICONS/apps/zestloops.svg"
install -Dm644 "$ROOT/images/zestloops.svg" "$ICONS/mimetypes/application-x-zestloops.svg"
