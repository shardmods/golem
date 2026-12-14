#!/usr/bin/env bash
# Regenerates crates/menu/data/<ver>/env.txt and the golden click traces from the real game.
#   heavy crates/menu/golden/run.sh <ver>... [-- scenarios steps [outdir] [only-menu]]
# Defaults write the checked-in compact set (golden/data/<ver>). Env: JAVA_HOME (JDK 25+), GOLEM_REF,
# GOLDEN_CLIENT=1 (run on the client jar: adds the client-only ItemPickerMenu; MC_LIBS).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
ref="${GOLEM_REF:-$root/ref}"
jdk="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
vers=(); while [ $# -gt 0 ] && [ "$1" != "--" ]; do vers+=("$1"); shift; done
[ "${1:-}" = "--" ] && shift
scenarios="${1:-6}"; steps="${2:-220}"; outbase="${3:-$here/data}"; only="${4:-}"
[ ${#vers[@]} -ge 1 ] || { echo "usage: $0 <version>... [-- scenarios steps outdir only]" >&2; exit 2; }
for ver in "${vers[@]}"; do
  bundle="$ref/gen/$ver"
  cp="$(find "$bundle/versions" "$bundle/libraries" -name '*.jar' | sort | paste -sd:)"
  if [ -n "${GOLDEN_CLIENT:-}" ]; then
    # the client jar (it has the server classes and data too) for the client-only menus
    # (ItemPickerMenu); LWJGL and the other client libraries after the server's libraries
    libs="${MC_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
    cp="$ref/jars/$ver-client.jar:$(find "$bundle/libraries" -name '*.jar' | sort | paste -sd:):$(find "$libs" -name '*.jar' | sort | paste -sd:)"
  fi
  build="$here/build/$ver"
  rm -rf "$build/classes" "$build/src"; mkdir -p "$build/classes" "$build/work" "$build/src"
  if [ "$ver" = "26.3" ]; then drop='//@pre'; else drop='//@26.3'; fi
  grep -v "$drop\$" "$here/Harness.java" > "$build/src/Harness.java"
  cp "$here/Patch.java" "$build/src/"
  patched=("$build/classes/FakeLevel.class" "$build/classes/FakePlayer.class")
  if [ -n "${GOLDEN_CLIENT:-}" ]; then
    grep -v "$drop\$" "$here/CreativeGolden.java" > "$build/src/CreativeGolden.java"
    patched+=("$build/classes/FakeLocalPlayer.class" "$build/classes/FakeGameMode.class")
  fi
  "$jdk/bin/javac" -nowarn -proc:none -Xlint:-unchecked -cp "$cp" -d "$build/classes" "$build/src"/*.java
  "$jdk/bin/java" -cp "$build/classes" Patch "${patched[@]}"
  out="$outbase/$ver"; mkdir -p "$out"
  (cd "$build/work" && "$jdk/bin/java" -Xmx3g -Djava.awt.headless=true -cp "$build/classes:$cp" Harness \
      "$ver" "$out" "$here/../data/$ver/env.txt" "$here/items.txt" "$scenarios" "$steps" "$only" 2>&1 \
      | grep -a 'golden\|Exception\|Error\|\tat ' | sed 's/^.*STDOUT\]: //' | tail -n 80)
  du -sh "$out"
done
