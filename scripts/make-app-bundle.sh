#!/usr/bin/env bash
# Builds Berth.app with Tauri and packages it as a zip with a SHA-256.
# Usage: scripts/make-app-bundle.sh [output-directory]   (default: build/)
#
# Environment:
#   TAURI_TARGET   Rust target triple or "universal-apple-darwin". Defaults to universal when
#                  both macOS Rust targets are installed, otherwise the host target.
#   SIGN_IDENTITY  codesign identity. Default "-" (ad-hoc).
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/build}"
VERSION="$(node -p "require('$ROOT/package.json').version")"
TARGET="${TAURI_TARGET:-}"
if [[ -z "$TARGET" ]]; then
  if command -v rustup >/dev/null 2>&1 \
    && rustup target list --installed 2>/dev/null | grep -qx x86_64-apple-darwin \
    && rustup target list --installed 2>/dev/null | grep -qx aarch64-apple-darwin; then
    TARGET="universal-apple-darwin"
  else
    TARGET="$(rustc -vV | awk '/^host:/ { print $2 }')"
  fi
fi
SIGN_IDENTITY="${SIGN_IDENTITY:--}"

cd "$ROOT"
echo "▸ Building Berth $VERSION ($TARGET)"
npx tauri build --target "$TARGET" --bundles app

APP_BUILT="$ROOT/target/$TARGET/release/bundle/macos/Berth.app"
if [[ ! -d "$APP_BUILT" ]]; then
  # Tauri puts host-target output directly under target/release on some versions.
  APP_BUILT="$ROOT/target/release/bundle/macos/Berth.app"
fi
[[ -d "$APP_BUILT" ]] || { echo "✗ Berth.app was not produced at $APP_BUILT" >&2; exit 1; }

OUT_APP="$OUT/Berth.app"
echo "▸ Assembling $OUT_APP"
rm -rf "$OUT_APP"
mkdir -p "$OUT"
cp -R "$APP_BUILT" "$OUT_APP"

echo "▸ Signing ($SIGN_IDENTITY)"
if [[ "$SIGN_IDENTITY" == "-" ]]; then
  codesign --force --sign - --timestamp=none "$OUT_APP"
else
  codesign --force --sign "$SIGN_IDENTITY" --options runtime --timestamp "$OUT_APP"
fi
codesign --verify --deep --strict "$OUT_APP"

echo "▸ Packaging"
( cd "$OUT" && rm -f "Berth-$VERSION.zip" && ditto -c -k --keepParent Berth.app "Berth-$VERSION.zip" )
( cd "$OUT" && shasum -a 256 "Berth-$VERSION.zip" > "Berth-$VERSION.zip.sha256" )
echo "✓ $OUT_APP and $OUT/Berth-$VERSION.zip"
