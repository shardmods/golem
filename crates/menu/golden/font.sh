#!/usr/bin/env bash
# Extracts the default font's glyph advances from the real client jar and writes golden
# Font.width / plainSubstrByWidth cases (FontDump.java).
#   heavy crates/menu/golden/font.sh <ver>... [-- cases]
# The first version writes crates/menu/data/font-advances.txt and golden/data/font.txt; later
# versions write into build/font-<ver> and must be byte-identical (the font is the same in
# 26.1.2, 26.2 and 26.3).
# Env: JAVA_HOME (JDK 25+), GOLEM_REF (ref/jars/<ver>-client.jar), MC_LIBS (client library jars).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
ref="${GOLEM_REF:-$root/ref}"
jdk="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
libs="${MC_LIBS:-$HOME/armorstands/harness/runtime/client/libraries}"
vers=(); while [ $# -gt 0 ] && [ "$1" != "--" ]; do vers+=("$1"); shift; done
[ "${1:-}" = "--" ] && shift
cases="${1:-1500}"
[ ${#vers[@]} -ge 1 ] || { echo "usage: $0 <version>... [-- cases]" >&2; exit 2; }
for ver in "${vers[@]}"; do
  jar="$ref/jars/$ver-client.jar"
  cp="$jar:$(find "$libs" -name '*.jar' | sort | paste -sd:)"
  build="$here/build/font-$ver"
  rm -rf "$build"; mkdir -p "$build" "$here/data"
  if [ "$ver" = "${vers[0]}" ]; then adv="$here/../data/font-advances.txt"; gold="$here/data/font.txt"; else adv="$build/font-advances.txt"; gold="$build/font.txt"; fi
  "$jdk/bin/javac" -nowarn -proc:none -cp "$cp" -d "$build" "$here/FontDump.java" 2>&1 | grep -v 'warning\|^Note\|Unsafe\|^ *\^' || true
  (cd "$build" && "$jdk/bin/java" -Djava.awt.headless=true -cp "$build:$cp" FontDump "$jar" \
      "$adv" "$gold" "$cases" 2>&1 | grep -av 'WARN\|INFO' | tail -n 40)
  if [ "$ver" != "${vers[0]}" ]; then
    cmp -s "$adv" "$here/../data/font-advances.txt" && cmp -s "$gold" "$here/data/font.txt" && echo "$ver: identical to ${vers[0]}" || echo "$ver: DIFFERS from ${vers[0]}"
  fi
done
