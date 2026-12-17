#!/usr/bin/env bash
# Fails when a workflow uses an action that is not pinned to a full commit SHA,
# or when a workflow grants a write permission at the top level.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
WORKFLOW_DIR="${1:-$SCRIPT_DIR/../.github/workflows}"

status=0
shopt -s nullglob
files=("$WORKFLOW_DIR"/*.yml "$WORKFLOW_DIR"/*.yaml)
if [[ ${#files[@]} -eq 0 ]]; then
    echo "Error: no workflow files in $WORKFLOW_DIR" >&2
    exit 1
fi

for file in "${files[@]}"; do
    while IFS= read -r line; do
        echo "$file: action not pinned to a full commit SHA: $line" >&2
        status=1
    done < <(grep -nE '^[[:space:]-]*uses:[[:space:]]*[^[:space:]#]+' "$file" \
        | grep -vE 'uses:[[:space:]]*\./' \
        | grep -vE 'uses:[[:space:]]*[^@[:space:]]+@[0-9a-f]{40}([[:space:]]|$)' || true)

    if ! grep -qE '^permissions:' "$file"; then
        echo "$file: no top-level permissions block" >&2
        status=1
    fi
    while IFS= read -r line; do
        echo "$file: write permission at the top level: $line" >&2
        status=1
    done < <(awk '
        /^permissions:/ { top = 1; if ($0 ~ /write-all/) print NR ": " $0; next }
        /^[^[:space:]#]/ { top = 0 }
        top && /:[[:space:]]*write/ { print NR ": " $0 }
    ' "$file")
done

if [[ "$status" -eq 0 ]]; then
    echo "Workflow check passed: ${#files[@]} file(s), all actions pinned, no top-level write permission."
fi
exit "$status"
