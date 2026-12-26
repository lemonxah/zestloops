#!/bin/bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$PROJECT_DIR"

if [ "${1:-}" != "--container" ] && [ ! -f /etc/debian_version ]; then
    echo "Not a Debian or Ubuntu system: building in a debian:12 container instead"
    set -- --container
fi

if [ "${1:-}" = "--container" ]; then
    IMAGE="${2:-debian:12}"
    SLUG="${IMAGE//[:\/]/-}"
    ENGINE=$(command -v podman || command -v docker || true)
    [ -n "$ENGINE" ] || { echo "podman or docker is required for --container" >&2; exit 1; }
    TAG="zestloops-deb-build:$SLUG"
    "$ENGINE" build --build-arg "BASE=$IMAGE" -t "$TAG" -f "$SCRIPT_DIR/Containerfile" "$SCRIPT_DIR"
    USER_ARGS=()
    [[ "$ENGINE" == *docker ]] && USER_ARGS=(--user "$(id -u):$(id -g)" -e HOME=/tmp)
    "$ENGINE" run --rm "${USER_ARGS[@]}" \
        -v "$PROJECT_DIR:/src:Z" -w /src \
        -e CARGO_TARGET_DIR="/src/target/deb-$SLUG" \
        -e CARGO_HOME="/src/target/deb-$SLUG/cargo-home" \
        -e DEB_SUFFIX="${IMAGE//[:\/]/}" \
        "$TAG" pkg/deb/build-deb.sh
    exit 0
fi

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/; s/-/~/')
DEB_VERSION="${VERSION}${DEB_SUFFIX:+-$DEB_SUFFIX}"
ARCH=$(dpkg --print-architecture)
BUILD="${CARGO_TARGET_DIR:-target}/release"
OUT="$PROJECT_DIR/target/deb"
ROOT="$OUT/zestloops_${DEB_VERSION}_${ARCH}"

cargo build --workspace --release --locked

rm -rf "$ROOT"
mkdir -p "$ROOT/DEBIAN" "$ROOT/debian"
pkg/stage.sh "$ROOT/usr" "$BUILD"
PROGRAMS=("$ROOT/usr/bin/zestloops" "$ROOT/usr/lib/zestloops/zestloops-plugin-host")
strip "${PROGRAMS[@]}"

DOC="$ROOT/usr/share/doc/zestloops"
mkdir -p "$DOC"
{
    cat <<'TEXT'
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: ZestLoops
Source: https://github.com/lemonxah/zestloops

Files: *
Copyright: 2026 lemonxah
License: GPL-3.0-only
 The full text is in /usr/share/common-licenses/GPL-3.

Files: usr/lib/zestloops/zestloops-plugin-host
Copyright: 2026 lemonxah
License: Expat
TEXT
    sed -e '1,/^$/d' -e 's/^$/./' -e 's/^/ /' crates/plugin-host/LICENSE
} > "$DOC/copyright"
chmod 644 "$DOC/copyright"

printf 'Source: zestloops\n\nPackage: zestloops\nArchitecture: any\n' > "$ROOT/debian/control"
LINKED=$(cd "$ROOT" && dpkg-shlibdeps -O "${PROGRAMS[@]}" | sed -n 's/^shlibs:Depends=//p')
rm -rf "$ROOT/debian"
WINDOW="libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libegl1, libvulkan1, mesa-vulkan-drivers | libegl-mesa0, libxcursor1, libxi6, libxrandr2"

cat > "$ROOT/DEBIAN/control" <<TEXT
Package: zestloops
Version: $DEB_VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Depends: $LINKED, $WINDOW, pipewire-jack | jackd2 | jackd1
Recommends: ffmpeg, xdg-desktop-portal
Suggests: lame, zestbay, zestkeys
Installed-Size: $(du -sk "$ROOT/usr" | cut -f1)
Maintainer: lemonxah <1177450+lemonxah@users.noreply.github.com>
Homepage: https://github.com/lemonxah/zestloops
Description: Pattern-based music production program
 ZestLoops makes songs from step patterns, notes, audio clips and
 automation. It has a mixer, instruments and effects, records sound and
 MIDI, and hosts CLAP, VST3, VST2, LV2 and LADSPA plugins.
TEXT

dpkg-deb --build --root-owner-group "$ROOT"
rm -rf "$ROOT"
echo "Package built: $ROOT.deb"
