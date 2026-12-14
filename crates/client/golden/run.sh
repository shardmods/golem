#!/usr/bin/env bash
# Runs a generator of crates/client/golden against the real game (same rig as crates/sim/golden):
#   heavy crates/client/golden/run.sh <version> GenEntityFacts     -> crates/client/data/entity_facts_<version>.txt
#   heavy crates/client/golden/run.sh <version> GenEntityTraces    -> crates/client/data/entity_traces_<version>.bin
set -euo pipefail
VER="${1:-26.2}"; CLASS="${2:-GenEntityFacts}"; shift 2 || true
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
JDK="${JDK:-$HOME/re-tools/jdk-25.0.5+8}"
CLIENT_LIBS="${CLIENT_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
OUT="${GOLDEN_BUILD:-${TMPDIR:-/tmp}/golem-egolden-classes/$VER}"
mkdir -p "$OUT"
CP="$ROOT/ref/jars/$VER-client.jar"
for j in $(find "$ROOT/ref/gen/$VER/libraries" -name '*.jar' | sort); do CP="$CP:$j"; done
if [ -d "$CLIENT_LIBS" ]; then
  for j in $(find "$CLIENT_LIBS" -name '*.jar' ! -name '*natives*' | sort); do CP="$CP:$j"; done
fi
"$JDK/bin/javac" -nowarn -proc:none -d "$OUT" -cp "$CP" "$ROOT/crates/sim/golden/java/golden/Rig.java" $(find "$HERE/java" -name '*.java')
case "$CLASS" in
  GenEntityFacts) TARGET="$ROOT/crates/client/data/entity_facts_$VER.txt" ;;
  *) TARGET="$ROOT/crates/client/data/entity_traces_$VER.bin" ;;
esac
"$JDK/bin/java" -Xmx2g -Dgolden.ver="$VER" ${GOLDEN_JAVA_OPTS:-} -cp "$OUT:$CP" "egolden.$CLASS" "${GOLDEN_OUT:-$TARGET}" "$@"
