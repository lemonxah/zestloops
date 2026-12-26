#!/bin/bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
PROJECT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
cd "$PROJECT_DIR"

if [ "${1:-}" != "--container" ] && [ ! -f /etc/fedora-release ]; then
    echo "Not a Fedora system: building in a fedora:latest container instead"
    set -- --container
fi

if [ "${1:-}" = "--container" ]; then
    IMAGE="${2:-fedora:latest}"
    SLUG="${IMAGE//[:\/]/-}"
    ENGINE=$(command -v podman || command -v docker || true)
    [ -n "$ENGINE" ] || { echo "podman or docker is required for --container" >&2; exit 1; }
    TAG="zestloops-rpm-build:$SLUG"
    PULL=--pull=newer
    [[ "$ENGINE" == *docker ]] && PULL=--pull
    "$ENGINE" build "$PULL" --build-arg "BASE=$IMAGE" -t "$TAG" -f "$SCRIPT_DIR/Containerfile" "$SCRIPT_DIR"
    USER_ARGS=()
    [[ "$ENGINE" == *docker ]] && USER_ARGS=(--user "$(id -u):$(id -g)" -e HOME=/tmp)
    "$ENGINE" run --rm "${USER_ARGS[@]}" \
        -v "$PROJECT_DIR:/src:Z" -w /src \
        -e CARGO_TARGET_DIR="/src/target/rpm-$SLUG" \
        -e CARGO_HOME="/src/target/rpm-$SLUG/cargo-home" \
        "$TAG" pkg/rpm/build-rpm.sh
    exit 0
fi

VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/; s/-/~/')
OUT="$PROJECT_DIR/target/rpm"
TOP="$OUT/rpmbuild"
rm -rf "$TOP"
mkdir -p "$TOP"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}

tar -czf "$TOP/SOURCES/zestloops-$VERSION.tar.gz" --exclude-vcs --exclude=./target \
    --transform "s,^\.,zestloops-$VERSION," .
cp "$SCRIPT_DIR/zestloops.spec" "$TOP/SPECS/"

rpmbuild --define "_topdir $TOP" --define "cargo_target ${CARGO_TARGET_DIR:-$PROJECT_DIR/target}" \
    -bb "$TOP/SPECS/zestloops.spec"

find "$TOP/RPMS" -name '*.rpm' -exec mv -t "$OUT" {} +
rm -rf "$TOP"
echo "Packages built:"
find "$OUT" -maxdepth 1 -name "zestloops-$VERSION-*.rpm"
