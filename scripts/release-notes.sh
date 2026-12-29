#!/bin/zsh
# Prints the GitHub release notes for VERSION (from CHANGELOG.md) and writes dist/berth.rb,
# a Homebrew cask pinned to this release's zip.
# Usage: scripts/release-notes.sh VERSION
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="$1"
REPO="${GITHUB_REPOSITORY:-berth-labs/berth}"
OWNER="${REPO%%/*}"
ZIP="dist/Berth-$VERSION.zip"
SHA="$(cut -d' ' -f1 "$ZIP.sha256")"

# The CHANGELOG section for this version (until the next "## " heading).
SECTION="$(awk -v v="$VERSION" '
  /^## / { if (found) exit; if (index($0, "## " v " ") == 1 || $0 == "## " v) { found = 1; next } }
  found { print }
' CHANGELOG.md)"
[[ -z "${SECTION//[[:space:]]/}" ]] && SECTION="See CHANGELOG.md."

cat <<EOF
$SECTION

## Install

With [Homebrew](https://brew.sh):

\`\`\`bash
brew tap ${OWNER}/berth
brew trust ${OWNER}/berth
brew install --cask ${OWNER}/berth/berth
\`\`\`

Or by hand: download \`Berth-$VERSION.zip\`, unzip it, and move **Berth.app** to \`/Applications\`.

> **This build is ad-hoc signed, not notarized.** macOS blocks its first launch. Open **System Settings → Privacy & Security**,
> find the message about Berth and click **Open Anyway** (once), or run \`xattr -dr com.apple.quarantine /Applications/Berth.app\`.

**SHA-256** \`Berth-$VERSION.zip\`: \`$SHA\`
EOF

# Homebrew cask for this exact release, generated from the template.
sed -e "s/^  version \".*\"/  version \"$VERSION\"/" \
    -e "s/^  sha256 \".*\"/  sha256 \"$SHA\"/" \
    packaging/homebrew/berth.rb > dist/berth.rb
