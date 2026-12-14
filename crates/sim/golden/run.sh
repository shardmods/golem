#!/usr/bin/env bash
# Regenerates the golden vectors from the real game code.
#   crates/sim/golden/run.sh <version> [class ...]     (version: 26.1.2 | 26.2 | 26.3)
#   classes: GenMath (Mth/Vec3/AABB vectors -> crates/math/data), GenShapes (block shapes,
#   collide/join/clip -> data/<ver>/shapes.bin + crates/math/data/shape_overrides_<ver>.bin),
#   GenSim (real LocalPlayer traces -> data/<ver>/traces.bin),
#   GenFuzz (the seeded fuzz campaign -> data/<ver>/fuzz.bin.gz, replayed by
#   crates/sim/tests/golden_traces.rs fuzz_traces_*). Default: all four.
# Must be run through the job queue:  heavy crates/sim/golden/run.sh 26.2
#
# Regenerating the checked-in fuzz campaign (fixed seeds FUZZ_FROM.., FUZZ_COUNT scenarios of
# FUZZ_TICKS ticks; deterministic, so the output is byte-identical on every run):
#   for v in 26.1.2 26.2 26.3; do heavy crates/sim/golden/run.sh $v GenFuzz; done
#
# A much larger randomized campaign (not checked in), replayed with GOLEM_TRACES_DIR:
#   GOLDEN_OUT=/tmp/fuzz GOLDEN_JAVA_OPTS="-Dgolden.fuzz=600 -Dgolden.fuzzTicks=600" \
#     heavy crates/sim/golden/run.sh 26.2 GenSim
#   GOLEM_TRACES_DIR=/tmp/fuzz heavy cargo test --release -p golem-sim --test golden_traces
set -euo pipefail
VER="${1:-26.2}"; shift || true
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
JDK="${JDK:-$HOME/re-tools/jdk-25.0.5+8}"
CLIENT_LIBS="${CLIENT_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
OUT="${GOLDEN_BUILD:-${TMPDIR:-/tmp}/golem-golden-classes/$VER}"
mkdir -p "$OUT"
# The client jar holds the whole game (common + client classes); libraries come from the
# unpacked server bundle plus (for client-only classes) a client libraries directory.
CP="$ROOT/ref/jars/$VER-client.jar"
for j in $(find "$ROOT/ref/gen/$VER/libraries" -name '*.jar' | sort); do CP="$CP:$j"; done
if [ -d "$CLIENT_LIBS" ]; then
  for j in $(find "$CLIENT_LIBS" -name '*.jar' ! -name '*natives*' | sort); do CP="$CP:$j"; done
fi
"$JDK/bin/javac" -nowarn -proc:none -d "$OUT" -cp "$CP" $(find "$HERE/java" -name '*.java')
CLASSES=("$@")
if [ ${#CLASSES[@]} -eq 0 ]; then CLASSES=(GenMath GenShapes GenSim GenFuzz); fi
FUZZ_OPTS="-Dgolden.fuzzOnly=true -Dgolden.fuzzFrom=${FUZZ_FROM:-1000} -Dgolden.fuzz=${FUZZ_COUNT:-300} -Dgolden.fuzzTicks=${FUZZ_TICKS:-300} -Dgolden.out=fuzz.bin.gz"
for c in "${CLASSES[@]}"; do
  if [ "$c" = GenFuzz ]; then
    "$JDK/bin/java" -Xmx2g -Dgolden.ver="$VER" $FUZZ_OPTS ${GOLDEN_JAVA_OPTS:-} -cp "$OUT:$CP" golden.GenSim "$ROOT/crates/math/data" "${GOLDEN_OUT:-$HERE/data}/$VER"
    continue
  fi
  # GOLDEN_OUT redirects the per-version output (e.g. for large local fuzz campaigns);
  # GOLDEN_JAVA_OPTS passes extra -D options (golden.fuzz, golden.fuzzTicks, golden.only, ...).
  "$JDK/bin/java" -Xmx2g -Dgolden.ver="$VER" -Dgolden.scale="${GOLDEN_SCALE:-30}" ${GOLDEN_JAVA_OPTS:-} -cp "$OUT:$CP" "golden.$c" "$ROOT/crates/math/data" "${GOLDEN_OUT:-$HERE/data}/$VER"
done
