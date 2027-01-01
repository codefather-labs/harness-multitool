#!/usr/bin/env bash
# Ad-hoc (or Developer ID) signs Harness Ultimatool.app on macOS, verifies the
# bundle signature strictly, and rebuilds the .dmg so macOS Sequoia Gatekeeper
# never rejects the bundle with "code has no resources but signature indicates
# they must be present" ("app is damaged and can't be opened").
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <path-to-app> <output-dmg> [signing-identity]" >&2
  exit 2
fi

APP_PATH="$1"
DMG_PATH="$2"
IDENTITY="${3:--}"

if [ ! -d "$APP_PATH" ]; then
  echo "error: app bundle not found: $APP_PATH" >&2
  exit 1
fi

APP_NAME="$(basename "$APP_PATH")"
VOL_NAME="${APP_NAME%.app}"

echo "=== Signing $APP_PATH (identity: $IDENTITY) ==="
xattr -cr "$APP_PATH" 2>/dev/null || true
if [ "$IDENTITY" = "-" ]; then
  codesign --force --deep --sign - "$APP_PATH"
else
  codesign --force --deep --options runtime --timestamp --sign "$IDENTITY" "$APP_PATH"
fi

echo "=== Verifying signed .app ==="
codesign --verify --deep --strict --verbose=4 "$APP_PATH"

STAGE="$(mktemp -d)"
MOUNT_DIR="$(mktemp -d)"
cleanup() {
  hdiutil detach "$MOUNT_DIR" -force >/dev/null 2>&1 || true
  rm -rf "$STAGE" "$MOUNT_DIR"
}
trap cleanup EXIT

cp -R "$APP_PATH" "$STAGE/$APP_NAME"
ln -s /Applications "$STAGE/Applications"

echo "=== Rebuilding DMG: $DMG_PATH ==="
mkdir -p "$(dirname "$DMG_PATH")"
rm -f "$DMG_PATH"
hdiutil create \
  -volname "$VOL_NAME" \
  -srcfolder "$STAGE" \
  -ov \
  -format UDZO \
  "$DMG_PATH"

echo "=== Verifying DMG checksum and mounted .app signature ==="
hdiutil verify "$DMG_PATH"
hdiutil attach "$DMG_PATH" -nobrowse -readonly -mountpoint "$MOUNT_DIR" >/dev/null
codesign --verify --deep --strict --verbose=4 "$MOUNT_DIR/$APP_NAME"
hdiutil detach "$MOUNT_DIR" >/dev/null
echo "OK: $DMG_PATH verified cleanly."
