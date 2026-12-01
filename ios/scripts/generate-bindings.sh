#!/usr/bin/env bash
# Regenerates the UniFFI Swift bindings and C header/modulemap for artisan-ffi.
#
# Outputs:
#   ios/ArtisanKit/Sources/ArtisanCore/Generated/artisan_ffi.swift
#   ios/build/ffi-headers/artisan_ffiFFI.h
#   ios/build/ffi-headers/module.modulemap   (renamed from artisan_ffiFFI.modulemap)
#
# Works on macOS and Linux: the host library is built and passed to uniffi-bindgen
# in library mode, so the generated files do not depend on the host toolchain.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_DIR="$(cd "$IOS_DIR/.." && pwd)"
RUST_DIR="$REPO_DIR/rust"
TARGET_DIR="${CARGO_TARGET_DIR:-$RUST_DIR/target}"
SWIFT_OUT="$IOS_DIR/ArtisanKit/Sources/ArtisanCore/Generated"
HEADER_OUT="$IOS_DIR/build/ffi-headers"

case "$(uname -s)" in
    Darwin) LIB_NAME="libartisan_ffi.dylib" ;;
    *)      LIB_NAME="libartisan_ffi.so" ;;
esac

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

echo "==> Building artisan-ffi for the host"
(cd "$RUST_DIR" && cargo build -p artisan-ffi --features bindgen)

echo "==> Generating Swift bindings from $LIB_NAME"
(cd "$RUST_DIR" && cargo run -q -p artisan-ffi --features bindgen --bin uniffi-bindgen -- \
    generate --no-format --library "$TARGET_DIR/debug/$LIB_NAME" --language swift --out-dir "$WORK_DIR")

mkdir -p "$SWIFT_OUT" "$HEADER_OUT"
cp "$WORK_DIR/artisan_ffi.swift" "$SWIFT_OUT/artisan_ffi.swift"
cp "$WORK_DIR/artisan_ffiFFI.h" "$HEADER_OUT/artisan_ffiFFI.h"
cp "$WORK_DIR/artisan_ffiFFI.modulemap" "$HEADER_OUT/module.modulemap"

echo "==> Wrote $SWIFT_OUT/artisan_ffi.swift"
echo "==> Wrote $HEADER_OUT/{artisan_ffiFFI.h,module.modulemap}"
