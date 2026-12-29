#!/bin/zsh
# Regenerates the Tauri app icons from the flat logo preview.
# For the source Icon Composer document, edit design/logo/AppIcon.icon and re-export preview.png.
set -euo pipefail
cd "$(dirname "$0")/.."
npx tauri icon design/logo/preview.png
# Berth ships as a macOS app; drop the mobile icon sets that tauri icon also emits.
rm -rf src-tauri/icons/android src-tauri/icons/ios
echo "✓ src-tauri/icons regenerated"
