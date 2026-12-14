#!/usr/bin/env bash
# Builds recorder/build/golem-rec.jar (the -javaagent) and checks its hook table against every client jar.
#   JAVA_HOME   JDK 25 (default ~/re-tools/jdk-25.0.5+8, or $LAB/jdk on a lab sandbox)
#   MC_JARS     directory with <version>-client.jar files (default ../ref/jars), or $LAB/versions/*/client.jar
#   MC_LIBS     directory tree with the client's library jars (netty, gson, authlib, ...)
set -euo pipefail
cd "$(dirname "$0")"
LAB="${LAB:-/home/user/lab}"
if [ -z "${JAVA_HOME:-}" ]; then
  for j in "$HOME/re-tools/jdk-25.0.5+8" "$LAB/jdk"; do [ -x "$j/bin/javac" ] && JAVA_HOME="$j" && break; done
fi
COMPILE_VERSION="${COMPILE_VERSION:-26.2}"
clients=()
if [ -d "${MC_JARS:-../ref/jars}" ]; then
  for f in "${MC_JARS:-../ref/jars}"/*-client.jar; do clients+=("$f"); done
  compile_jar="${MC_JARS:-../ref/jars}/$COMPILE_VERSION-client.jar"
else
  for f in "$LAB"/versions/*/client.jar; do clients+=("$f"); done
  compile_jar="$LAB/versions/$COMPILE_VERSION/client.jar"
fi
if [ -z "${MC_LIBS:-}" ]; then
  for d in "$HOME/armorstands/harness/runtime/client/libraries" "$LAB/libraries"; do [ -d "$d" ] && MC_LIBS="$d" && break; done
fi
cp="$compile_jar:$(find "$MC_LIBS" -name '*.jar' | tr '\n' ':')"
rm -rf build && mkdir -p build/classes
"$JAVA_HOME/bin/javac" --release 25 -nowarn -Xlint:-options -proc:none -cp "$cp" -d build/classes src/golem/rec/*.java
printf 'Premain-Class: golem.rec.Agent\nCan-Retransform-Classes: false\n' > build/manifest.txt
"$JAVA_HOME/bin/jar" --create --file build/golem-rec.jar --manifest build/manifest.txt -C build/classes .
for c in "${clients[@]}"; do
  "$JAVA_HOME/bin/java" -cp build/golem-rec.jar golem.rec.Agent --check "$c"
done
echo "built $(pwd)/build/golem-rec.jar"
