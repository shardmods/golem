#!/usr/bin/env bash
# Regenerates golem/data/<ver>.bin from the real game.
#   extractor/run.sh 26.1.2 [26.2 26.3 ...]
# Env: JAVA_HOME (JDK 25+), GOLEM_REF (default <repo>/ref).
# Heavy: run it through the job queue, e.g. `heavy extractor/run.sh 26.1.2 26.2 26.3`.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(dirname "$here")"
ref="${GOLEM_REF:-$root/ref}"
jdk="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
[ $# -ge 1 ] || { echo "usage: $0 <version>..." >&2; exit 2; }

for ver in "$@"; do
  bundle="$ref/gen/$ver"
  if [ ! -d "$bundle/libraries" ] || [ ! -d "$bundle/versions" ]; then
    # Unpack the bundler jar ourselves (same layout the game's own bundler produces).
    jar="$ref/jars/$ver-server.jar"
    [ -f "$jar" ] || { echo "missing $jar" >&2; exit 1; }
    bundle="$here/build/$ver/bundle"
    rm -rf "$bundle"; mkdir -p "$bundle"
    unzip -q "$jar" 'META-INF/libraries/*' 'META-INF/versions/*' -d "$bundle"
    mv "$bundle/META-INF/libraries" "$bundle/META-INF/versions" "$bundle/"
  fi
  cp="$(find "$bundle/versions" "$bundle/libraries" -name '*.jar' | sort | paste -sd:)"
  classes="$here/build/$ver/classes"
  rm -rf "$classes"; mkdir -p "$classes" "$here/out" "$root/golem/data"
  "$jdk/bin/javac" -nowarn -proc:none -cp "$cp" -d "$classes" "$here/Extract.java"
  # Run from a scratch dir: the game writes logs/ into the working directory.
  work="$here/build/$ver/work"; mkdir -p "$work"
  (cd "$work" && "$jdk/bin/java" -Xmx2g -Djava.awt.headless=true -cp "$classes:$cp" Extract \
      "$ver" "$root/golem/data/$ver.bin" "$here/out/$ver.summary.txt")
  ls -l "$root/golem/data/$ver.bin"
done
