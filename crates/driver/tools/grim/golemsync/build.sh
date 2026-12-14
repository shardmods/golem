#!/usr/bin/env bash
# build.sh <paper server dir after one run> [out.jar]: compiles GolemSync against that Paper's API
# and the packetevents plugin jar next to it. Runs on a sandbox or locally (through heavy).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
srv="$1"; out="$(realpath -m "${2:-$here/golemsync.jar}")"
JAVAC="${JAVAC:-${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}/bin/javac}"
[ -x "$JAVAC" ] || JAVAC=/home/user/lab/jdk/bin/javac
cp="$(find -L "$srv/libraries" -name '*.jar' | tr '\n' ':')$(ls "$srv"/plugins/packetevents-*.jar)"
tmp="$(mktemp -d)"
"$JAVAC" --release 21 -nowarn -cp "$cp" -d "$tmp" "$here"/src/golem/sync/*.java
cp "$here/plugin.yml" "$tmp/"
(cd "$tmp" && "${JAR:-$(dirname "$JAVAC")/jar}" cf "$out" .)
rm -rf "$tmp"
echo "built $out"
