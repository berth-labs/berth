#!/usr/bin/env bash
# Launches the bundled app against a generated demo home and waits until it has indexed the demo sessions.
# The real home directory is never read: BERTH_HOME isolates the app.
# Usage: scripts/smoke-test.sh [path-to-Berth.app]   (default: build/Berth.app)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${1:-$ROOT/build/Berth.app}"
EXPECTED_SESSIONS=8
WORK="$(mktemp -d)"
HOME_DIR="$WORK/home"
DB="$HOME_DIR/Library/Application Support/Berth/berth.sqlite"
PID=""

cleanup() {
  if [[ -n "$PID" ]]; then kill "$PID" 2>/dev/null || true; wait "$PID" 2>/dev/null || true; fi
  rm -rf "$WORK"
}
trap cleanup EXIT

BIN="$APP/Contents/MacOS/Berth"
[[ -x "$BIN" ]] || BIN="$APP/Contents/MacOS/berth"
[[ -x "$BIN" ]] || { echo "✗ executable not found in $APP" >&2; exit 1; }

"$ROOT/scripts/demo-data.sh" "$HOME_DIR" > /dev/null
BERTH_HOME="$HOME_DIR" "$BIN" > "$WORK/app.log" 2>&1 &
PID=$!

count=0
for _ in $(seq 1 120); do
  count="$(sqlite3 "$DB" "SELECT count(*) FROM session" 2>/dev/null || echo 0)"
  if (( count >= EXPECTED_SESSIONS )); then
    echo "✓ the bundled app indexed $count sessions from the demo home"
    exit 0
  fi
  if ! kill -0 "$PID" 2>/dev/null; then
    echo "✗ the app exited before it indexed the demo home"
    cat "$WORK/app.log"
    exit 1
  fi
  sleep 1
done
echo "✗ only $count of $EXPECTED_SESSIONS sessions were indexed within 120 s"
cat "$WORK/app.log"
exit 1
