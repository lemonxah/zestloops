#!/bin/bash
set -euo pipefail

: "${GITHUB_SHA:?}" "${GITHUB_REPOSITORY:?}"
export GH_REPO="$GITHUB_REPOSITORY"
VERSION=$(grep '^version' Cargo.toml | head -1 | sed 's/.*"\(.*\)".*/\1/')
TAG="v$VERSION"
RELEASED=$(gh api "repos/$GITHUB_REPOSITORY/releases?per_page=100" \
    --jq '.[] | select((.prerelease or .draft) | not) | .tag_name')

if grep -qxF "$TAG" <<< "$RELEASED"; then
    echo "$TAG is already released; nothing to do"
    exit 0
fi

PREVIOUS=$(head -1 <<< "$RELEASED")
if [ -n "$PREVIOUS" ]; then
    NOTES=(--generate-notes --notes-start-tag "$PREVIOUS")
else
    NOTES=(--notes "First release.")
fi
gh release create "$TAG" --target "$GITHUB_SHA" --title "$TAG" "${NOTES[@]}"

FAILED=()
for workflow in appimage.yml deb.yml rpm.yml; do
    gh workflow run "$workflow" --ref "$TAG" -f tag="$TAG" || FAILED+=("$workflow")
done
[ ${#FAILED[@]} = 0 ] || { echo "::error::$TAG is released, but these did not start: ${FAILED[*]}. Start them by hand for $TAG from the Actions tab."; exit 1; }
