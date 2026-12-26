#!/bin/bash
set -euo pipefail

REPO="lemonxah/zestloops"
USAGE="usage: pkg/release-aur.sh zestloops|zestloops-git [--build] [--no-push]"

die() {
    echo "error: $*" >&2
    exit 1
}

NAME="${1:?$USAGE}"
shift
PUSH=1 BUILD=
for arg in "$@"; do
    case "$arg" in
        --build)   BUILD=1 ;;
        --no-push) PUSH= ;;
        *)         die "$USAGE" ;;
    esac
done
cd "$(dirname "$0")/.."
[ -f "pkg/$NAME/PKGBUILD" ] || die "$USAGE"

WORK=$(mktemp -d "${ZESTLOOPS_AUR_WORK:-/var/tmp}/zestloops-aur.XXXXXX")
trap 'rm -rf "$WORK"' EXIT
git clone --quiet "ssh://aur@aur.archlinux.org/$NAME.git" "$WORK/aur"
cp "pkg/$NAME/PKGBUILD" "$WORK/aur/PKGBUILD"
printf '%s\n' '*' '!.gitignore' '!.SRCINFO' '!PKGBUILD' > "$WORK/aur/.gitignore"

if [ "$NAME" = zestloops ]; then
    VERSION=$(sed -n 's/^pkgver=//p' "pkg/$NAME/PKGBUILD")
    gh release view "v$VERSION" --repo "$REPO" >/dev/null 2>&1 || die "v$VERSION is not released on GitHub yet"
    curl -fsSL --retry 5 -o "$WORK/aur/$NAME-$VERSION.tar.gz" "https://github.com/$REPO/archive/refs/tags/v$VERSION.tar.gz"
    SUM=$(sha256sum "$WORK/aur/$NAME-$VERSION.tar.gz" | cut -d' ' -f1)
    sed -i "s/^sha256sums=.*/sha256sums=('$SUM')/" "$WORK/aur/PKGBUILD"
else
    git clone --quiet --bare --filter=blob:none --branch dev "https://github.com/$REPO.git" "$WORK/count"
    VERSION="r$(git -C "$WORK/count" rev-list --count dev).$(git -C "$WORK/count" rev-parse --short=7 dev)"
    sed -i "s/^pkgver=.*/pkgver=$VERSION/" "$WORK/aur/PKGBUILD"
fi

cd "$WORK/aur"
[ -z "$BUILD" ] || makepkg --force --noconfirm
makepkg --printsrcinfo > .SRCINFO
git add .gitignore PKGBUILD .SRCINFO
if git diff --cached --quiet; then
    echo "The AUR package $NAME is already at $VERSION"
    exit 0
fi
git diff --cached --stat
if [ -z "$PUSH" ]; then
    cat .SRCINFO
    echo "Nothing was pushed."
    exit 0
fi
git -c user.name=lemonxah -c user.email=1177450+lemonxah@users.noreply.github.com -c commit.gpgsign=false \
    commit --quiet --message "Update to $VERSION"
git push --quiet origin HEAD:master
echo "The AUR package $NAME is at $VERSION: https://aur.archlinux.org/packages/$NAME"
