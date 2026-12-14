#!/usr/bin/env bash
# mkworld.sh <version> <preset>   builds the template server dir $LAB/worlds/<version>/<preset>
# Presets: flat (superflat), default (normal world, fixed seed), course (superflat + lab/worlds/course.cmds).
# A recording copies the template, so every run starts from byte-identical world files.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib.sh"
v="$1"; preset="$2"
dir="$LAB/worlds/$v/$preset"
[ -d "$dir" ] && mv "$dir" "$(mktemp -d /tmp/oldworld.XXXXXX)/"
mkdir -p "$dir"
case "$preset" in
  flat|course) type='minecraft\:flat' ;;
  default) type='minecraft\:normal' ;;
  *) echo "unknown preset $preset"; exit 2 ;;
esac
server_props "$dir" "${PORT:-25570}" "$type"
SERVER_PID=
trap 'if [ -n "$SERVER_PID" ]; then kill -9 $SERVER_PID 2>/dev/null || true; fi' EXIT
server_start "$v" "$dir"
for f in common "$preset"; do
  grep -v '^#' "$here/../worlds/$f.cmds" | grep -v '^$' | while read -r line; do
    server_cmd "$dir" "$line"
    # forceload needs a moment before blocks can be placed there
    case "$line" in *"forceload add"*) sleep "${FORCELOAD_WAIT:-8}" ;; esac
    sleep 0.05
  done || true   # a preset file may hold no commands
done
# Pre-generate 20x25 chunks around the world spawn (the console's position is the world spawn, so ~ is
# relative to it): a join then never waits on world generation, and every run sees the same chunks.
for area in "~-160 ~-160 ~-1 ~-1" "~0 ~-160 ~159 ~-1" "~-160 ~0 ~-1 ~159" "~0 ~0 ~159 ~159" "~-160 ~160 ~-1 ~239" "~0 ~160 ~159 ~239"; do
  server_cmd "$dir" "forceload add $area"
  sleep 0.2
done
# generation is done when the saved world stops growing
last=-1; same=0
for i in $(seq 60); do
  sleep 10
  kill -0 $SERVER_PID 2>/dev/null || { echo "server died while generating $v/$preset"; tail -5 "$dir/server.log"; exit 5; }
  server_cmd "$dir" "save-all flush"; sleep 3
  size=$(find "$dir/world" -type d -name region -exec du -sbc {} + | tail -1 | cut -f1)  # level.dat changes on every save
  if [ "$size" = "$last" ]; then same=$((same + 1)); else same=0; fi
  last=$size
  [ $same -ge 2 ] && break
done
server_cmd "$dir" "forceload remove all"
sleep 3
server_cmd "$dir" "save-all flush"
sleep 3
server_stop "$dir"
mv "$dir/server.log" "$dir/template-build.log"
mv "$dir/logs" "$dir/console.in" "$(mktemp -d /tmp/oldworld.XXXXXX)/" 2>/dev/null || true
echo "== problems reported while building $v/$preset:"
grep -iE "unknown|incorrect|error|not loaded|invalid|expected|failed|that position" "$dir/template-build.log" | head -40 || true
du -sh "$dir"
