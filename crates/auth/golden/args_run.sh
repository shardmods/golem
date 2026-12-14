#!/usr/bin/env bash
# Regenerates crates/auth/golden/data/<ver>.args.json (ArgsGolden.java) from the REAL game classes.
#   heavy crates/auth/golden/args_run.sh 26.1.2 26.2 26.3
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
  build="$here/build/args-$ver"
  rm -rf "$build"; mkdir -p "$build/classes" "$build/work"
  "$jdk/bin/javac" -nowarn -proc:none -cp "$cp" -d "$build/classes" "$here"/ArgsGolden.java
  (cd "$build/work" && "$jdk/bin/java" -Xmx2g -Djava.awt.headless=true -cp "$build/classes:$cp" ArgsGolden \
      "$ver" "$here/data/$ver.args.json" 2>&1 | grep -a 'golden\|Exception\|Error\|\tat ' | tail -n 30)
done
