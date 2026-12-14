#!/usr/bin/env bash
# Entity tick goldens: runs egolden.GenEntityTicks against the real game for the given scenario
# classes (egolden/ticks/<NAME>.java) and writes crates/client/data/ticks/<version>/<NAME>.txt,
# checked by crates/client/src/entities/golden.rs.
#
#   heavy crates/client/golden/run-ticks.sh 26.2 FallingBlockTicks ItemEntityTicks
#   heavy crates/client/golden/run-ticks.sh all FallingBlockTicks          (26.1.2, 26.2 and 26.3)
#
# Compiles only the sim rig and java/egolden (not java/igolden*). GOLDEN_BUILD=<dir> picks the
# class output directory (default: a per-user temp dir; give every parallel worker its own).
set -euo pipefail
VER="$1"; shift
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
JDK="${JDK:-$HOME/re-tools/jdk-25.0.5+8}"
CLIENT_LIBS="${CLIENT_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
if [ "$VER" = all ]; then
  for v in 26.1.2 26.2 26.3; do "$0" "$v" "$@"; done
  exit 0
fi
OUT="${GOLDEN_BUILD:-${TMPDIR:-/tmp}/golem-ticks-$(id -u)}/$VER"
mkdir -p "$OUT"
CP="$ROOT/ref/jars/$VER-client.jar"
for j in $(find "$ROOT/ref/gen/$VER/libraries" -name '*.jar' | sort); do CP="$CP:$j"; done
if [ -d "$CLIENT_LIBS" ]; then
  for j in $(find "$CLIENT_LIBS" -name '*.jar' ! -name '*natives*' | sort); do CP="$CP:$j"; done
fi
"$JDK/bin/javac" -nowarn -proc:none -d "$OUT" -cp "$CP" "$ROOT/crates/sim/golden/java/golden/Rig.java" $(find "$HERE/java/egolden" -name "*.java")
"$JDK/bin/java" -Xmx2g -Dgolden.ver="$VER" ${GOLDEN_JAVA_OPTS:-} -cp "$OUT:$CP" egolden.GenEntityTicks "$ROOT/crates/client/data/ticks/$VER" "$@" 2>&1 \
  | grep -v -E '^WARNING|^\[.*INFO\]: \[STDERR\]: (WARNING|$)' || true
