#!/usr/bin/env bash
# Builds artisan-ffi for iOS, the iOS simulator and macOS and packs the static
# libraries and generated headers into ios/ArtisanKit/Frameworks/artisan_ffiFFI.xcframework.
#
# Environment:
#   CONFIGURATION=release|debug   (default: release)
#   SKIP_X86=1                    skip the x86_64 slices (Apple silicon only)
#
# Requires macOS (lipo, xcodebuild). Rust targets are added with rustup if missing.
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "error: build-xcframework.sh must run on macOS (needs lipo and xcodebuild)." >&2
    exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
IOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_DIR="$(cd "$IOS_DIR/.." && pwd)"
RUST_DIR="$REPO_DIR/rust"
TARGET_DIR="${CARGO_TARGET_DIR:-$RUST_DIR/target}"
HEADER_OUT="$IOS_DIR/build/ffi-headers"
LIB_ROOT="$IOS_DIR/build/lib"
XCF_OUT="$IOS_DIR/ArtisanKit/Frameworks/artisan_ffiFFI.xcframework"
LIB_NAME="libartisan_ffi.a"

CONFIGURATION="${CONFIGURATION:-release}"
case "$CONFIGURATION" in
    release) PROFILE_DIR="release" ;;
    debug)   PROFILE_DIR="debug" ;;
    *) echo "error: CONFIGURATION must be release or debug (got '$CONFIGURATION')" >&2; exit 1 ;;
esac
SKIP_X86="${SKIP_X86:-0}"

export IPHONEOS_DEPLOYMENT_TARGET=17.0
export MACOSX_DEPLOYMENT_TARGET=14.0

IOS_TARGETS=("aarch64-apple-ios")
SIM_TARGETS=("aarch64-apple-ios-sim")
MAC_TARGETS=("aarch64-apple-darwin")
if [[ "$SKIP_X86" != "1" ]]; then
    SIM_TARGETS+=("x86_64-apple-ios")
    MAC_TARGETS+=("x86_64-apple-darwin")
fi
ALL_TARGETS=("${IOS_TARGETS[@]}" "${SIM_TARGETS[@]}" "${MAC_TARGETS[@]}")

# 1. Bindings first, so the headers and Swift file match the Rust API.
"$SCRIPT_DIR/generate-bindings.sh"

# 2. Make sure the Rust targets exist.
# Run rustup inside rust/ so it acts on the toolchain pinned by rust/rust-toolchain.toml.
INSTALLED_TARGETS="$(cd "$RUST_DIR" && rustup target list --installed)"
for t in "${ALL_TARGETS[@]}"; do
    if ! grep -qx "$t" <<<"$INSTALLED_TARGETS"; then
        echo "==> rustup target add $t"
        (cd "$RUST_DIR" && rustup target add "$t")
    fi
done

# 3. Build the static library for every target.
for t in "${ALL_TARGETS[@]}"; do
    echo "==> cargo build ($CONFIGURATION) $t"
    if [[ "$CONFIGURATION" == "release" ]]; then
        (cd "$RUST_DIR" && cargo build --release -p artisan-ffi --lib --target "$t")
    else
        (cd "$RUST_DIR" && cargo build -p artisan-ffi --lib --target "$t")
    fi
done

lib_for() { echo "$TARGET_DIR/$1/$PROFILE_DIR/$LIB_NAME"; }

# Joins one or more single-arch libraries into a fat library (one input is copied).
make_fat() {
    local out="$1"; shift
    mkdir -p "$(dirname "$out")"
    if [[ $# -eq 1 ]]; then
        cp "$1" "$out"
    else
        lipo -create "$@" -output "$out"
    fi
}

SIM_INPUTS=()
for t in "${SIM_TARGETS[@]}"; do SIM_INPUTS+=("$(lib_for "$t")"); done
MAC_INPUTS=()
for t in "${MAC_TARGETS[@]}"; do MAC_INPUTS+=("$(lib_for "$t")"); done

# 4. Fat libraries per platform.
echo "==> Creating fat libraries"
make_fat "$LIB_ROOT/ios/$LIB_NAME" "$(lib_for "${IOS_TARGETS[0]}")"
make_fat "$LIB_ROOT/sim/$LIB_NAME" "${SIM_INPUTS[@]}"
make_fat "$LIB_ROOT/macos/$LIB_NAME" "${MAC_INPUTS[@]}"

# 5. XCFramework.
echo "==> Creating $XCF_OUT"
rm -rf "$XCF_OUT"
mkdir -p "$(dirname "$XCF_OUT")"
xcodebuild -create-xcframework \
    -library "$LIB_ROOT/ios/$LIB_NAME" -headers "$HEADER_OUT" \
    -library "$LIB_ROOT/sim/$LIB_NAME" -headers "$HEADER_OUT" \
    -library "$LIB_ROOT/macos/$LIB_NAME" -headers "$HEADER_OUT" \
    -output "$XCF_OUT"

echo "==> Done: $XCF_OUT"
