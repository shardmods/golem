#!/usr/bin/env bash
# Runs a one-off analysis tool from crates/sim/golden/tools against the game classpath:
#   heavy crates/sim/golden/tool.sh <version> <ToolClass> [args]
set -euo pipefail
VER="$1"; TOOL="$2"; shift 2
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
JDK="${JDK:-$HOME/re-tools/jdk-25.0.5+8}"
CLIENT_LIBS="${CLIENT_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
OUT="${TMPDIR:-/tmp}/golem-golden-tools/$VER"
mkdir -p "$OUT"
CP="$ROOT/ref/jars/$VER-client.jar"
for j in $(find "$ROOT/ref/gen/$VER/libraries" -name '*.jar' | sort); do CP="$CP:$j"; done
if [ -d "$CLIENT_LIBS" ]; then
  for j in $(find "$CLIENT_LIBS" -name '*.jar' ! -name '*natives*' | sort); do CP="$CP:$j"; done
fi
"$JDK/bin/javac" -nowarn -proc:none -d "$OUT" -cp "$CP" "$HERE/tools/$TOOL.java"
"$JDK/bin/java" -Xmx2g -cp "$OUT:$CP" "$TOOL" "$@"
