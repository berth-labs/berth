#!/usr/bin/env bash
# Creates a fake home with invented worst-case Claude Code transcripts for layout and list
# stress testing. The directory is recreated from scratch: do not point it at real data.
#
# Usage: scripts/demo-data-worst-case.sh DIRECTORY [--bulk N]
# Then:  BERTH_HOME=DIRECTORY build/Berth.app/Contents/MacOS/berth
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MAX_BULK=1500
USAGE="usage: scripts/demo-data-worst-case.sh DIRECTORY [--bulk N]"
TARGET=""
BULK=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bulk)
      if [ "$#" -lt 2 ] || [ -z "$2" ]; then
        echo "$USAGE" >&2
        exit 2
      fi
      BULK="$2"
      shift 2
      ;;
    --bulk=*)
      BULK="${1#--bulk=}"
      if [ -z "$BULK" ]; then
        echo "$USAGE" >&2
        exit 2
      fi
      shift
      ;;
    -h|--help)
      echo "$USAGE"
      exit 0
      ;;
    -*)
      echo "unknown option: $1" >&2
      echo "$USAGE" >&2
      exit 2
      ;;
    *)
      if [ -n "$TARGET" ]; then
        echo "unexpected argument: $1" >&2
        echo "$USAGE" >&2
        exit 2
      fi
      TARGET="$1"
      shift
      ;;
  esac
done

if [ -z "$TARGET" ]; then
  echo "$USAGE" >&2
  exit 2
fi

case "$TARGET" in
  "/"|"."|"..")
    echo "refusing to use '$TARGET' as DIRECTORY" >&2
    exit 2
    ;;
esac

if [ -n "$BULK" ]; then
  case "$BULK" in
    ''|*[!0-9]*)
      echo "--bulk must be an integer between 0 and $MAX_BULK" >&2
      exit 2
      ;;
  esac
  BULK=$((10#$BULK))
  if [ "$BULK" -gt "$MAX_BULK" ]; then
    echo "--bulk must be between 0 and $MAX_BULK" >&2
    exit 2
  fi
fi

rm -rf "$TARGET"
mkdir -p "$TARGET/.claude/projects"
if [ -n "$BULK" ]; then
  python3 -B "$ROOT/scripts/demo-data-worst-case.py" "$TARGET" --bulk "$BULK"
else
  python3 -B "$ROOT/scripts/demo-data-worst-case.py" "$TARGET"
fi
echo "worst-case demo home ready: $TARGET"
echo "next: BERTH_HOME=\"$TARGET\" build/Berth.app/Contents/MacOS/berth"
