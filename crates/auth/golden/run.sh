#!/usr/bin/env bash
# Regenerates crates/auth/golden/data/<ver>.json from the REAL game classes.
#   heavy crates/auth/golden/run.sh 26.1.2 26.2 26.3
# Env: JAVA_HOME (JDK 25+), GOLEM_REF (default <repo>/ref).
# The RSA keys used are generated once into golden/data/keys.json and reused (test-only keys, not secrets).
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
ref="${GOLEM_REF:-$root/ref}"
jdk="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
[ $# -ge 1 ] || { echo "usage: $0 <version>..." >&2; exit 2; }
mkdir -p "$here/data"
for ver in "$@"; do
  bundle="$ref/gen/$ver"
  cp="$(find "$bundle/versions" "$bundle/libraries" -name '*.jar' | sort | paste -sd:)"
  build="$here/build/$ver"
  rm -rf "$build"; mkdir -p "$build/classes" "$build/work"
  "$jdk/bin/javac" -nowarn -proc:none -Xlint:-unchecked -cp "$cp" -d "$build/classes" "$here"/Golden.java
  (cd "$build/work" && "$jdk/bin/java" -Xmx2g -Djava.awt.headless=true ${GOLDEN_TRACE:+-Dgolden.trace=true} -cp "$build/classes:$cp" Golden \
      "$ver" "$here/data/$ver.json" "$here/data/keys.json" 2>&1 | grep -a 'golden\|Exception\|Error\|\tat ' | sed 's/^.*STDOUT\]: //' | tail -n ${GOLDEN_TAIL:-60})
  ls -l "$here/data/$ver.json"
done
