#!/bin/bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$PROJECT_DIR"

usage() {
    cat <<'TEXT'
Build target/appimage/zestloops-<version>-x86_64.AppImage inside an Ubuntu
22.04 container (podman or docker). The AppImage runs on distros with
glibc 2.35 or newer. It has its own copy of PipeWire's JACK library, which
is used when the host has none.

Usage:
  pkg/appimage/build-appimage.sh [--image IMAGE]

  --image IMAGE  Base image (default ubuntu:22.04).
TEXT
}

if [ "${ZESTLOOPS_APPIMAGE_INNER:-}" != 1 ]; then
    IMAGE="ubuntu:22.04"
    while [ $# -gt 0 ]; do
        case "$1" in
            --image)   IMAGE="$2"; shift 2 ;;
            -h|--help) usage; exit 0 ;;
            *)         echo "unknown option $1" >&2; exit 1 ;;
        esac
    done
    ENGINE=$(command -v podman || command -v docker || true)
    [ -n "$ENGINE" ] || { echo "podman or docker is required" >&2; exit 1; }
    SLUG="${IMAGE//[:\/]/-}"
    TAG="zestloops-appimage-build:$SLUG"
    "$ENGINE" build --build-arg "BASE=$IMAGE" -t "$TAG" -f "$SCRIPT_DIR/Containerfile" "$SCRIPT_DIR"
    USER_ARGS=()
    [[ "$ENGINE" == *docker ]] && USER_ARGS=(--user "$(id -u):$(id -g)" -e HOME=/tmp)
    "$ENGINE" run --rm "${USER_ARGS[@]}" \
        -v "$PROJECT_DIR:/src:Z" -w /src \
        -e ZESTLOOPS_APPIMAGE_INNER=1 \
        -e CARGO_TARGET_DIR="/src/target/appimage-$SLUG" \
        -e CARGO_HOME="/src/target/appimage-$SLUG/cargo-home" \
        "$TAG" pkg/appimage/build-appimage.sh
    exit 0
fi

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
OUT="$PROJECT_DIR/target/appimage"
WORK="$(realpath -m "$TARGET_DIR/appimage-work")"
APPDIR="$WORK/AppDir"
NAME="zestloops-${VERSION#*+}-x86_64.AppImage"
UPDATES=()
[[ "$VERSION" == *[+-]* ]] || UPDATES=(-u "gh-releases-zsync|lemonxah|zestloops|latest|zestloops-*-x86_64.AppImage.zsync")

cargo build --workspace --release --locked

rm -rf "$WORK"
mkdir -p "$OUT"
pkg/stage.sh "$APPDIR/usr" "$TARGET_DIR/release"
mv "$APPDIR/usr/lib/zestloops/zestloops-plugin-host" "$APPDIR/usr/bin/"
rmdir "$APPDIR/usr/lib/zestloops"
strip "$APPDIR/usr/bin/zestloops" "$APPDIR/usr/bin/zestloops-plugin-host"
install -Dm644 LICENSE "$APPDIR/usr/share/doc/zestloops/LICENSE"
install -Dm644 crates/plugin-host/LICENSE "$APPDIR/usr/share/doc/zestloops/LICENSE-plugin-host"

EXCLUDES=()
for library in libX11 libXau libXdmcp libbsd libmd libgcc_s libstdc++; do
    EXCLUDES+=(--exclude-library "$library.so*")
done

export NO_STRIP=1
linuxdeploy --appdir "$APPDIR" \
    --executable "$APPDIR/usr/bin/zestloops" \
    --executable "$APPDIR/usr/bin/zestloops-plugin-host" \
    --desktop-file dist/zestloops.desktop \
    --icon-file images/zestloops.svg \
    "${EXCLUDES[@]}"

PIPEWIRE=/opt/pipewire
OWN="$APPDIR/usr/lib/pipewire"
install -Dm644 "$PIPEWIRE"/lib/pipewire-0.3/jack/libjack.so.0 "$OWN/libjack.so.0"
install -Dm644 "$PIPEWIRE"/lib/libpipewire-0.3.so.0 "$OWN/libpipewire-0.3.so.0"
install -Dm644 "$PIPEWIRE"/share/pipewire/jack.conf "$OWN/config/jack.conf"
grep -v '^ *#' "$OWN/config/jack.conf" | grep -o 'libpipewire-module-[a-z-]*' | sort -u | while read -r module; do
    install -Dm644 "$PIPEWIRE/lib/pipewire-0.3/$module.so" "$OWN/modules/$module.so"
done
install -Dm644 "$PIPEWIRE"/lib/spa-0.2/support/libspa-support.so "$OWN/spa/support/libspa-support.so"
install -Dm644 "$PIPEWIRE"/lib/spa-0.2/support/libspa-dbus.so "$OWN/spa/support/libspa-dbus.so"
install -Dm644 "$PIPEWIRE"/COPYING "$APPDIR/usr/share/doc/pipewire/copyright"
patchelf --set-rpath '$ORIGIN' "$OWN/libjack.so.0"
find "$OWN" -name '*.so*' -type f -exec strip --strip-unneeded {} +

rm -f "$APPDIR/.DirIcon" "$APPDIR/AppRun" "$APPDIR/AppRun.wrapped"
rsvg-convert -w 256 -h 256 images/zestloops.svg -o "$APPDIR/.DirIcon"
install -m755 "$SCRIPT_DIR/AppRun" "$APPDIR/AppRun"

rm -f "$OUT/$NAME" "$OUT/$NAME.zsync"
(cd "$OUT" && ARCH=x86_64 VERSION="$VERSION" appimagetool \
    --runtime-file /opt/runtime-x86_64 \
    "${UPDATES[@]}" \
    "$APPDIR" "$NAME")

echo "AppImage built: $OUT/$NAME ($(du -h "$OUT/$NAME" | cut -f1))"
