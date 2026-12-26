#!/bin/bash
set -euo pipefail

REPO="lemonxah/zestloops"
USAGE="usage: pkg/release-aur.sh zestloops|zestloops-dev [--build] [--no-push]"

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
if [ -n "${AUR_SSH_KEY:-}" ]; then
    (umask 077 && printf '%s\n' "$AUR_SSH_KEY" > "$WORK/key")
    export GIT_SSH_COMMAND="ssh -i $WORK/key -o IdentitiesOnly=yes -o UserKnownHostsFile=$PWD/pkg/aur-known-hosts"
fi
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
    read -r TAG COMMIT FILE <<< "$(gh api "repos/$REPO/releases?per_page=100" --jq '
        [.[] | select(.tag_name | startswith("dev-build-"))
             | . + {file: ([.assets[].name | select(endswith("-x86_64-linux.tar.gz"))][0])}
             | select(.file)]
        | sort_by(.published_at) | last // empty | "\(.tag_name) \(.target_commitish) \(.file)"')"
    [ -n "$TAG" ] || die "there is no dev build with an archive"
    BUILT="${FILE#zestloops-}"
    BUILT="${BUILT%-x86_64-linux.tar.gz}"
    git clone --quiet --bare --filter=tree:0 --branch dev "https://github.com/$REPO.git" "$WORK/count"
    VERSION="${BUILT%%-*}.dev.r$(git -C "$WORK/count" rev-list --count "$COMMIT").g${COMMIT::7}"
    curl -fsSL --retry 5 -o "$WORK/aur/$FILE" "https://github.com/$REPO/releases/download/$TAG/$FILE"
    SUM=$(sha256sum "$WORK/aur/$FILE" | cut -d' ' -f1)
    sed -i -e "s/^_version=.*/_version=$BUILT/" -e "s/^_tag=.*/_tag=$TAG/" -e "s/^pkgver=.*/pkgver=$VERSION/" \
        -e "s/^sha256sums=.*/sha256sums=('$SUM')/" "$WORK/aur/PKGBUILD"
fi

cd "$WORK/aur"
[ -z "$BUILD" ] || makepkg --force --noconfirm
if command -v makepkg >/dev/null; then
    makepkg --printsrcinfo > .SRCINFO
else
    docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/aur" -w /aur docker.io/library/archlinux:base-devel \
        makepkg --printsrcinfo > .SRCINFO
fi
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
