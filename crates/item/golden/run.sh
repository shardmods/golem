#!/usr/bin/env bash
# Regenerates crates/item/data/<ver>/ (registries, enums, default components, golden samples)
# from the real game.   Heavy: `heavy crates/item/golden/run.sh 26.2 [26.1.2 26.3]`
# Env: JAVA_HOME (JDK 25+), GOLEM_REF (default <repo>/ref).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
ref="${GOLEM_REF:-$root/ref}"
jdk="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
[ $# -ge 1 ] || { echo "usage: $0 <version>..." >&2; exit 2; }
for ver in "$@"; do
  bundle="$ref/gen/$ver"
  cp="$(find "$bundle/versions" "$bundle/libraries" -name '*.jar' | sort | paste -sd:)"
  build="$here/build/$ver"
  rm -rf "$build/classes"; mkdir -p "$build/classes" "$build/work" "$build/debug"
  "$jdk/bin/javac" -nowarn -proc:none -Xlint:-unchecked -cp "$cp" -d "$build/classes" "$here"/Golden*.java
  out="$here/../data/$ver"; mkdir -p "$out"
  (cd "$build/work" && "$jdk/bin/java" -Xmx3g -Djava.awt.headless=true ${GOLDEN_PROBE:+-Dgolden.probe="$GOLDEN_PROBE"} -cp "$build/classes:$cp" Golden \
      "$ver" "$out" "$build/debug" "$here/give.txt" 2>&1 | grep -a 'golden\|Exception\|Error\|\tat ' | sed 's/^.*STDOUT\]: //' | tail -n 120)
  ls -l "$out"
done
