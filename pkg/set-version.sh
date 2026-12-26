#!/bin/bash
set -euo pipefail

VERSION="${1:?usage: pkg/set-version.sh VERSION}"
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([+-][0-9A-Za-z.]+)?$ ]] || { echo "not a version: $VERSION" >&2; exit 1; }
cd "$(dirname "$0")/.."

sed -i "0,/^version = \".*\"/s//version = \"$VERSION\"/" Cargo.toml
cargo update --workspace
sed -i "s/^Version:.*/Version:        $(tr - '~' <<< "$VERSION")/" pkg/rpm/zestloops.spec
if [[ "$VERSION" != *[+-]* ]] && ! grep -qx "pkgver=$VERSION" pkg/zestloops/PKGBUILD; then
    sed -i -e "s/^pkgver=.*/pkgver=$VERSION/" -e "s/^pkgrel=.*/pkgrel=1/" -e "s/^sha256sums=.*/sha256sums=('SKIP')/" pkg/zestloops/PKGBUILD
fi
echo "Version is now $VERSION"
