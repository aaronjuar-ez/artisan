#!/usr/bin/env bash
# CI check: regenerates the Swift bindings and fails if the committed file is stale.
# The committed file is restored afterwards so a local run leaves the tree unchanged.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SWIFT="$IOS_DIR/ArtisanKit/Sources/ArtisanCore/Generated/artisan_ffi.swift"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT
SNAPSHOT="$WORK_DIR/committed.swift"
cp "$SWIFT" "$SNAPSHOT"

"$SCRIPT_DIR/generate-bindings.sh"

if cmp -s "$SNAPSHOT" "$SWIFT"; then
    echo "Generated Swift bindings are up to date."
    exit 0
fi

echo "error: $SWIFT is out of date with rust/crates/artisan-ffi." >&2
diff -u "$SNAPSHOT" "$SWIFT" | head -100 || true
cp "$SNAPSHOT" "$SWIFT"
echo "Run ios/scripts/generate-bindings.sh and commit the result." >&2
exit 1
