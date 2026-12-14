#!/usr/bin/env bash
# Real-traffic check against a vanilla server we start ourselves (offline mode, throwaway world):
#   ./live.sh <26.1.2|26.2|26.3> [port] [seconds]
# Starts the server jar through `heavy`, waits until it is ready, runs the live_session example
# against it, then stops the server. Output: the per-packet audit table.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
ver="$1"; port="${2:-25801}"; secs="${3:-30}"
JAVA_HOME="${JAVA_HOME:-$HOME/re-tools/jdk-25.0.5+8}"
target="${CARGO_TARGET_DIR:-$root/target-proto}"
dir="$target/live/$ver"
mkdir -p "$dir"; cd "$dir"
echo "eula=true" > eula.txt
cat > server.properties <<P
online-mode=false
server-port=$port
server-ip=127.0.0.1
level-seed=golem
view-distance=8
simulation-distance=6
spawn-protection=0
enable-rcon=false
max-players=4
white-list=false
enforce-whitelist=false
motd=golem-proto live probe
P
rm -f server.log
( heavy "$JAVA_HOME/bin/java" -Xmx2g -jar "$root/ref/jars/$ver-server.jar" nogui > server.log 2>&1 < <(tail -f /dev/null) ) &
launcher=$!
ready=0
for i in $(seq 1 600); do
  if grep -q 'Done (' server.log 2>/dev/null; then ready=1; break; fi
  if ! kill -0 $launcher 2>/dev/null; then break; fi
  sleep 1
done
if [ $ready = 1 ]; then
  "$target/release/examples/live_session" "$ver" "127.0.0.1:$port" "$secs" GolemProbe
  rc=$?
else
  echo "server did not start; tail of log:"; tail -20 server.log; rc=3
fi
# stop the server (the java process listening on our port)
pid=$(ss -ltnp 2>/dev/null | grep ":$port " | sed -n 's/.*pid=\([0-9]*\).*/\1/p' | head -1)
[ -n "$pid" ] && kill "$pid" 2>/dev/null
wait $launcher 2>/dev/null
grep -E "GolemProbe|lost connection|Exception" server.log | tail -8
exit $rc
