#!/usr/bin/env bash
# Fails when <commit> does not contain the newest published release before <tag>, so a release never
# takes back what the last one brought. A tag that was never published does not count.
#
#   scripts/check-release-base.sh <tag> [<commit>]     (default: HEAD; needs gh and the full history)
set -euo pipefail

TAG="$1"
COMMIT="${2:-HEAD}"
last="$(TAG="$TAG" gh release list --limit 100 --exclude-drafts --json tagName,publishedAt \
    --jq 'map(select(.tagName != env.TAG)) | max_by(.publishedAt) | .tagName // empty')"

if [[ -n "$last" ]] && ! git merge-base --is-ancestor "refs/tags/$last" "$COMMIT"; then
    echo "::error::$TAG does not contain the published release $last. Merge the tag $last first."
    exit 1
fi
echo "$TAG contains the last published release: ${last:-none yet}."
