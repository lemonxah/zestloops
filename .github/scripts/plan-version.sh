#!/bin/bash
set -euo pipefail

CHANNEL="${1:?usage: plan-version.sh dev-build|nightly COMMIT}"
COMMIT="${2:?usage: plan-version.sh dev-build|nightly COMMIT}"
: "${GITHUB_REPOSITORY:?}"

NEXT=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
LATEST=$(gh api "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq '[.[] | select((.prerelease or .draft) | not) | .tag_name][0] // ""')
STAMP="$(date -u +%Y%m%d).g${COMMIT::7}"

case "$CHANNEL" in
    dev-build)
        if [ "v$NEXT" = "$LATEST" ]; then
            NEXT="${NEXT%.*}.$((${NEXT##*.} + 1))"
        fi
        echo "$NEXT-dev.$STAMP"
        ;;
    nightly)
        if [ -n "$LATEST" ]; then
            echo "${LATEST#v}+nightly.$STAMP"
        else
            echo "$NEXT-nightly.$STAMP"
        fi
        ;;
    *)
        echo "unknown channel $CHANNEL" >&2
        exit 1
        ;;
esac
