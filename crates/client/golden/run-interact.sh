#!/usr/bin/env bash
# Interaction goldens: runs the REAL client's Minecraft.startUseItem / startAttack on a rig for a large
# set of (block, held item, hit, player state) cases and writes what it sent and changed.
#   heavy crates/client/golden/run-interact.sh <version>      -> crates/client/data/interact_<version>.bin
# Options go through GOLDEN_JAVA_OPTS, e.g. "-Dgolden.sets=use -Dgolden.only=DoorBlock -Dgolden.errors=1";
# GOLDEN_OUT redirects the output file (for experiments). Format: crates/client/golden/INTERACT_GOLDEN.md.
set -euo pipefail
VER="${1:-26.2}"
HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
JDK="${JDK:-$HOME/re-tools/jdk-25.0.5+8}"
CLIENT_LIBS="${CLIENT_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
OUT="${GOLDEN_BUILD:-${TMPDIR:-/tmp}/golem-igolden-classes/$VER}"
mkdir -p "$OUT"
CP="$ROOT/ref/jars/$VER-client.jar"
for j in $(find "$ROOT/ref/gen/$VER/libraries" -name '*.jar' | sort); do CP="$CP:$j"; done
if [ -d "$CLIENT_LIBS" ]; then
  for j in $(find "$CLIENT_LIBS" -name '*.jar' ! -name '*natives*' | sort); do CP="$CP:$j"; done
fi
SRC="$(find "$HERE/java/igolden" -name '*.java')"
# java/igolden_gui: classes that only compile from 26.2 on (Gui.setScreen)
if [ "$VER" != "26.1.2" ]; then SRC="$SRC $(find "$HERE/java/igolden_gui" -name '*.java')"; fi
# java/igolden_mc: 26.1.2 only (screens through Minecraft.setScreen)
if [ "$VER" = "26.1.2" ]; then SRC="$SRC $(find "$HERE/java/igolden_mc" -name '*.java')"; fi
rm -rf "$OUT/igolden"
"$JDK/bin/javac" -nowarn -proc:none -d "$OUT" -cp "$CP" $SRC
# GOLDEN_MAIN=GenStateFacts dumps per-state facts (note block instruments) instead of the cases;
# GOLDEN_MAIN=GenEntityDefaults the default attribute values of every living entity type;
# GOLDEN_MAIN=GenLight the light golden (GenLight.java; -Dgolden.steps / -Dgolden.seed).
MAIN="${GOLDEN_MAIN:-GenInteract}"
case "$MAIN" in
  GenStateFacts) DEFAULT_OUT="$ROOT/crates/client/data/state_facts_$VER.txt" ;;
  GenEntityDefaults) DEFAULT_OUT="$ROOT/crates/client/data/interact_entity_defaults_$VER.txt" ;;
  GenLight) DEFAULT_OUT="$ROOT/crates/client/data/light_$VER.bin.gz" ;;
  *) DEFAULT_OUT="$ROOT/crates/client/data/interact_$VER.bin" ;;
esac
"$JDK/bin/java" -Xmx3g -Dgolden.ver="$VER" ${GOLDEN_JAVA_OPTS:-} -cp "$OUT:$CP" "igolden.$MAIN" "${GOLDEN_OUT:-$DEFAULT_OUT}"
