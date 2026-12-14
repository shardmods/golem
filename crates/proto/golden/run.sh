#!/usr/bin/env bash
# Compiles Oracle.java against a version's real server classes and runs it.
#   ./run.sh <26.1.2|26.2|26.3> <candidates file> <out file> [--registries <file>]
# Everything heavy goes through the `heavy` job queue.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$here/../../.."
ver="$1"; shift
JAVA_HOME="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
gen="$root/ref/gen/$ver"
cp="$(find "$gen/versions" "$gen/libraries" -name '*.jar' | tr '\n' ':')"
build="$root/target-proto/golden-classes/$ver"
mkdir -p "$build"
heavy "$JAVA_HOME/bin/javac" --release 25 -nowarn -Xlint:-options -proc:none -cp "$cp" -d "$build" "$here/Oracle.java"
work="$root/target-proto/golden-run/$ver"; mkdir -p "$work"
cd "$work"
heavy "$JAVA_HOME/bin/java" -Xmx1500m -cp "$build:$cp" Oracle "$@"
