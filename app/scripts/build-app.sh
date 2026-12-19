#!/usr/bin/env bash
# Builds build/Glide.app from the GlideApp product and signs it.
#
# Environment:
#   GLIDE_SIGN_IDENTITY  Developer ID Application identity (for example "Developer ID Application: Name (TEAMID)").
#                        Unset: ad-hoc signature, for local testing only. TCC grants may reset on each rebuild.
#   GLIDE_VERSION        Short version string. Default: value in Resources/Info.plist.
#   GLIDE_BUILD_NUMBER   Bundle version. Default: value in Resources/Info.plist.
#   GLIDE_UNIVERSAL      Set to 1 to build arm64 and x86_64 slices (requires full Xcode).
#   GLIDE_BUILD_CONFIG   SwiftPM configuration. Default: release.
set -euo pipefail

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RESOURCES="$APP_DIR/Resources"
OUT_DIR="$APP_DIR/build"
APP="$OUT_DIR/Glide.app"
CONFIG="${GLIDE_BUILD_CONFIG:-release}"
ENTITLEMENTS="$RESOURCES/Glide.entitlements"
PLIST_BUDDY=/usr/libexec/PlistBuddy

fail() {
    echo "build-app: error: $*" >&2
    exit 1
}

[[ -f "$RESOURCES/Info.plist" ]] || fail "missing $RESOURCES/Info.plist"
[[ -f "$ENTITLEMENTS" ]] || fail "missing $ENTITLEMENTS"

ARCH_FLAGS=()
if [[ "${GLIDE_UNIVERSAL:-0}" == "1" ]]; then
    ARCH_FLAGS=(--arch arm64 --arch x86_64)
fi

cd "$APP_DIR"
swift build -c "$CONFIG" --product GlideApp ${ARCH_FLAGS[@]+"${ARCH_FLAGS[@]}"}
BIN_DIR="$(swift build -c "$CONFIG" --product GlideApp ${ARCH_FLAGS[@]+"${ARCH_FLAGS[@]}"} --show-bin-path)"
BINARY="$BIN_DIR/GlideApp"
[[ -x "$BINARY" ]] || fail "built binary not found at $BINARY"

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BINARY" "$APP/Contents/MacOS/Glide"
cp "$RESOURCES/Info.plist" "$APP/Contents/Info.plist"

# SwiftPM resource bundles (GlideCore's tier-0 table) must sit in Contents/Resources, where Bundle.module looks.
while IFS= read -r -d '' bundle; do
    cp -R "$bundle" "$APP/Contents/Resources/"
done < <(find "$BIN_DIR" -maxdepth 1 -name '*.bundle' -print0)

# Copy any additional resources (icons, assets) placed beside the plist and entitlements.
while IFS= read -r -d '' resource; do
    cp "$resource" "$APP/Contents/Resources/"
done < <(find "$RESOURCES" -maxdepth 1 -type f ! -name Info.plist ! -name Glide.entitlements ! -name README.md -print0)

if [[ -n "${GLIDE_VERSION:-}" ]]; then
    "$PLIST_BUDDY" -c "Set :CFBundleShortVersionString $GLIDE_VERSION" "$APP/Contents/Info.plist"
fi
if [[ -n "${GLIDE_BUILD_NUMBER:-}" ]]; then
    "$PLIST_BUDDY" -c "Set :CFBundleVersion $GLIDE_BUILD_NUMBER" "$APP/Contents/Info.plist"
fi

if [[ -n "${GLIDE_SIGN_IDENTITY:-}" ]]; then
    echo "build-app: signing with Developer ID identity from GLIDE_SIGN_IDENTITY"
    codesign --force --timestamp --options runtime \
        --entitlements "$ENTITLEMENTS" \
        --sign "$GLIDE_SIGN_IDENTITY" \
        "$APP"
else
    echo "build-app: warning: GLIDE_SIGN_IDENTITY unset; ad-hoc signing for local testing only" >&2
    codesign --force --options runtime \
        --entitlements "$ENTITLEMENTS" \
        --sign - \
        "$APP"
fi

codesign --verify --deep --strict --verbose=2 "$APP"
echo "build-app: built $APP"
