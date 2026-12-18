#!/usr/bin/env bash
# Notarizes, staples, and verifies build/Glide.app. Run only after scripts/build-app.sh with
# GLIDE_SIGN_IDENTITY set to a Developer ID Application identity.
#
# Environment:
#   GLIDE_NOTARY_PROFILE  Keychain profile name created with:
#                         xcrun notarytool store-credentials "<profile>" --apple-id ... --team-id ...
#                         Required. Credentials stay in the keychain and are never read from this repo.
set -euo pipefail

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP="$APP_DIR/build/Glide.app"
ZIP="$APP_DIR/build/Glide.zip"

fail() {
    echo "notarize: error: $*" >&2
    exit 1
}

[[ -n "${GLIDE_NOTARY_PROFILE:-}" ]] || fail "GLIDE_NOTARY_PROFILE is not set"
[[ -d "$APP" ]] || fail "$APP not found. Run scripts/build-app.sh first."

if codesign -dv "$APP" 2>&1 | grep -q "Signature=adhoc"; then
    fail "$APP is ad-hoc signed. Rebuild with GLIDE_SIGN_IDENTITY set."
fi
codesign --verify --deep --strict "$APP" || fail "code signature does not verify"

rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"

echo "notarize: submitting $ZIP with profile $GLIDE_NOTARY_PROFILE"
SUBMIT_LOG="$(mktemp)"
trap 'rm -f "$SUBMIT_LOG"' EXIT
if ! xcrun notarytool submit "$ZIP" --keychain-profile "$GLIDE_NOTARY_PROFILE" --wait 2>&1 | tee "$SUBMIT_LOG"; then
    fail "notarytool submit failed; inspect with: xcrun notarytool history --keychain-profile \"$GLIDE_NOTARY_PROFILE\""
fi
grep -q "status: Accepted" "$SUBMIT_LOG" || fail "notarization was not accepted; see the log above"

xcrun stapler staple "$APP"
xcrun stapler validate "$APP"
spctl --assess --type execute --verbose=4 "$APP"

echo "notarize: $APP is notarized and stapled"
