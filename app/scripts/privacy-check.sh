#!/usr/bin/env bash
# Grep-based privacy guard for SPEC section 2 (rules 3, 6, 7, 8) and section 11.
#
# It enforces the patterns this project forbids. It is a heuristic guard, not a proof: it catches the
# common leak paths (logging, disk writes, network outside the cloud module, telemetry SDKs, hard-coded keys,
# AX value reads without a secure-field check).
#
# Usage:
#   scripts/privacy-check.sh              check app/Sources
#   scripts/privacy-check.sh --self-test  verify that the checks catch planted violations and pass clean code
#
# Environment:
#   GLIDE_PRIVACY_SOURCES  Override the source root (used by --self-test).
set -uo pipefail

APP_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SCRIPT_PATH="$APP_DIR/scripts/privacy-check.sh"

if [[ "${1:-}" == "--self-test" ]]; then
    tmp="$(mktemp -d)"
    trap 'rm -rf "$tmp"' EXIT

    mkdir -p "$tmp/bad/GlideCore" "$tmp/bad/GlideAX" "$tmp/bad/GlideProbe" "$tmp/good/GlideCore" "$tmp/good/GlideAX" "$tmp/good/GlideCloud"
    cat > "$tmp/bad/GlideCore/Leak.swift" <<'EOF'
import AppKit
func leak(_ snapshot: String) {
    print(snapshot)
    Swift.print(snapshot)
    try? snapshot.write(to: URL(fileURLWithPath: "/tmp/x"), atomically: true, encoding: .utf8)
    let session = URLSession.shared
    let key = "sk-abcdefghijklmnopqrstuvwx"
}
EOF
    cat > "$tmp/bad/GlideAX/Reader.swift" <<'EOF'
func read(_ element: AXUIElement) {
    AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, nil)
}
EOF
    cat > "$tmp/bad/GlideAX/SelectedText.swift" <<'EOF'
func readSelected(_ element: AXUIElement) {
    AXUIElementCopyAttributeValue(element, kAXSelectedTextAttribute as CFString, nil)
}
EOF
    cat > "$tmp/bad/GlideProbe/Probe.swift" <<'EOF'
print("prefix text: \(prefixText)")
EOF
    cat > "$tmp/good/GlideCore/Clean.swift" <<'EOF'
import Foundation
public func bounded(_ text: String) -> Int { text.utf8.count }
let label = "disk-based-storage-tier-2"
EOF
    cat > "$tmp/good/GlideAX/Reader.swift" <<'EOF'
func read(_ element: AXUIElement, role: String) {
    if role == "AXSecureTextField" { return }
    AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, nil)
}
EOF
    cat > "$tmp/good/GlideCloud/Client.swift" <<'EOF'
import Foundation
let session = URLSession.shared
EOF

    bad_status=0
    GLIDE_PRIVACY_SOURCES="$tmp/bad" "$SCRIPT_PATH" >/dev/null 2>&1 || bad_status=$?
    good_status=0
    GLIDE_PRIVACY_SOURCES="$tmp/good" "$SCRIPT_PATH" >/dev/null 2>&1 || good_status=$?

    if [[ $bad_status -eq 0 ]]; then
        echo "privacy-check self-test: FAIL planted violations were not detected" >&2
        exit 1
    fi
    if [[ $good_status -ne 0 ]]; then
        echo "privacy-check self-test: FAIL clean fixture was rejected" >&2
        GLIDE_PRIVACY_SOURCES="$tmp/good" "$SCRIPT_PATH" >&2 || true
        exit 1
    fi
    echo "privacy-check self-test: PASS (planted violations detected; clean fixture accepted)"
    exit 0
fi

SRC="${GLIDE_PRIVACY_SOURCES:-$APP_DIR/Sources}"
failures=0

if [[ ! -d "$SRC" ]]; then
    echo "privacy-check: error: source root $SRC not found" >&2
    exit 2
fi

violation() {
    echo "privacy-check: FAIL [$1] $2" >&2
    failures=$((failures + 1))
}

# Rule 6: no logging of any kind in shipping code. GlideProbe is checked separately below.
# `Swift.print(` is matched explicitly: a plain `.print(` exclusion would otherwise let the qualified form through.
LOG_RE='(^|[^.[:alnum:]_]|Swift\.)(print|debugPrint|dump|NSLog|os_log|Logger)\(|OSLog|os\.log'
hits="$(grep -rnE --include='*.swift' --exclude-dir=GlideProbe "$LOG_RE" "$SRC" 2>/dev/null || true)"
[[ -z "$hits" ]] || violation "rule 6: logging" "$hits"

# Rule 6: no disk writes or stderr/stdout writes.
WRITE_RE='\.write\(to:|\.write\(toFile:|createFile\(|FileHandle\(forWriting|FileHandle\(forUpdating|fopen\(|fputs\(|NSKeyedArchiver|standardError|atomically:'
hits="$(grep -rnE --include='*.swift' --exclude-dir=GlideProbe "$WRITE_RE" "$SRC" 2>/dev/null || true)"
[[ -z "$hits" ]] || violation "rule 6: file or stream write" "$hits"

# Rule 8: only the cloud module may use the network.
NET_RE='URLSession|URLRequest|URLConnection|CFNetwork|NWConnection|NWListener|import Network|CFSocket|getaddrinfo'
hits="$(grep -rnE --include='*.swift' --exclude-dir=GlideCloud "$NET_RE" "$SRC" 2>/dev/null || true)"
[[ -z "$hits" ]] || violation "rule 8: network outside GlideCloud" "$hits"

# Rule 6: no analytics or crash-reporting SDKs.
TELEMETRY_RE='(^|[^[:alnum:]])(analytics|sentry|crashlytics|firebase|mixpanel|amplitude|telemetry)([^[:alnum:]]|$)'
hits="$(grep -rniE --include='*.swift' "$TELEMETRY_RE" "$SRC" 2>/dev/null || true)"
[[ -z "$hits" ]] || violation "rule 6: telemetry SDK reference" "$hits"

# Rule 7: API keys never appear in source. The key must start a token: `disk-based` is not a key.
KEY_RE='(^|[^A-Za-z0-9_-])(sk-[A-Za-z0-9_-]{16,}|sk-ant-[A-Za-z0-9_-]{8,})'
hits="$(grep -rnE --include='*.swift' "$KEY_RE" "$SRC" 2>/dev/null || true)"
[[ -z "$hits" ]] || violation "rule 7: API key literal" "$hits"

# Rule 3: any file that reads a text-bearing AX attribute must also check for secure fields. Covers AXValue and the
# selected-text attributes, not only AXValue.
TEXT_ATTR_RE='kAXValueAttribute|kAXSelectedTextAttribute|kAXStringForRange|kAXVisibleCharacters|"AXValue"|"AXSelectedText"'
while IFS= read -r file; do
    [[ -n "$file" ]] || continue
    if ! grep -qE 'AXSecureTextField|isSecure' "$file"; then
        violation "rule 3: text-bearing AX attribute without secure-field check" "$file"
    fi
done < <(grep -rlE --include='*.swift' "$TEXT_ATTR_RE" "$SRC" 2>/dev/null || true)

# Architecture: GlideCore is Foundation-only.
if [[ -d "$SRC/GlideCore" ]]; then
    hits="$(grep -rnE --include='*.swift' '^import (AppKit|SwiftUI|ApplicationServices|Carbon)' "$SRC/GlideCore" 2>/dev/null || true)"
    [[ -z "$hits" ]] || violation "architecture: AppKit-class import in GlideCore" "$hits"
fi

# Rule 6 for the probe: it may print metadata, but never field text unless it is a count or length.
if [[ -d "$SRC/GlideProbe" ]]; then
    PROBE_LOG_RE='(^|[^.[:alnum:]_])(print|debugPrint|dump|NSLog|os_log|Logger)\(|standardOutput'
    TEXT_RE='prefix|value|Value|text|Text|selected|Selected'
    SAFE_RE='count|Count|length|Length|bytes|Bytes|showText|show-text'
    hits="$(grep -rnE --include='*.swift' "$PROBE_LOG_RE" "$SRC/GlideProbe" 2>/dev/null \
        | grep -E "$TEXT_RE" | grep -vE "$SAFE_RE" || true)"
    [[ -z "$hits" ]] || violation "rule 6: probe prints field text" "$hits"
fi

# Rule 3 (warn only until platform lands): secure input must suspend Glide.
if [[ -d "$SRC/GlideAX" || -d "$SRC/GlideTap" ]]; then
    if ! grep -rqE --include='*.swift' 'IsSecureEventInputEnabled' "$SRC" 2>/dev/null; then
        echo "privacy-check: WARN [rule 3] no IsSecureEventInputEnabled check found in platform sources" >&2
    fi
fi

if [[ $failures -gt 0 ]]; then
    echo "privacy-check: $failures rule(s) violated" >&2
    exit 1
fi
echo "privacy-check: PASS ($SRC)"
