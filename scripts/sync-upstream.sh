#!/usr/bin/env bash
set -euo pipefail

# Fetch upstream `lwouis/alt-tab-macos` (`upstream/master`) and display
# every Swift/Spec/resource commit landed since the last tracked upstream sync.

UPSTREAM_REMOTE="${UPSTREAM_REMOTE:-upstream}"
UPSTREAM_BRANCH="${UPSTREAM_BRANCH:-master}"
SYNC_MARKER=".upstream-sync-commit"

if ! git remote get-url "$UPSTREAM_REMOTE" >/dev/null 2>&1; then
    git remote add "$UPSTREAM_REMOTE" https://github.com/lwouis/alt-tab-macos.git
fi

git fetch "$UPSTREAM_REMOTE" "$UPSTREAM_BRANCH" --tags

LATEST_UPSTREAM=$(git rev-parse "$UPSTREAM_REMOTE/$UPSTREAM_BRANCH")
if [[ -f "$SYNC_MARKER" ]]; then
    LAST_SYNCED=$(tr -d '[:space:]' < "$SYNC_MARKER")
else
    LAST_SYNCED=$(git merge-base HEAD "$UPSTREAM_REMOTE/$UPSTREAM_BRANCH")
fi

echo "Last synced upstream commit: $LAST_SYNCED"
echo "Latest upstream commit:      $LATEST_UPSTREAM"
echo ""

if [[ "$LAST_SYNCED" == "$LATEST_UPSTREAM" ]]; then
    echo "Already up to date with $UPSTREAM_REMOTE/$UPSTREAM_BRANCH."
    exit 0
fi

echo "=== New upstream commits ==="
git log --oneline "$LAST_SYNCED..$LATEST_UPSTREAM"
echo ""
echo "=== Changed files (src / resources / Specs) ==="
git diff --stat "$LAST_SYNCED..$LATEST_UPSTREAM" -- src/ resources/ Info.plist alt_tab_macos.entitlements
echo ""
echo "After porting changes to Rust crates, record the synced commit:"
echo "  echo '$LATEST_UPSTREAM' > $SYNC_MARKER"
