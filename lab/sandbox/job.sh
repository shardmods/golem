#!/usr/bin/env bash
# job.sh <version> <script.jsonl> <outdir> [port]
# Records one tape: fresh copy of the world template named in the script's meta line, a vanilla server on
# 127.0.0.1:<port>, and the unmodified vanilla client under Xvfb with the golem-rec javaagent driving
# the script. Writes <outdir>/<name>.tape plus <name>.client.log / .server.log / .job.json.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
. "$here/lib.sh"
v="$1"; script="$(realpath "$2")"; out="$(mkdir -p "$3" && realpath "$3")"; port="${4:-25570}"
name="$(basename "$script" .jsonl)"
AGENT="${AGENT:-$LAB/recorder/golem-rec.jar}"
meta() { python3 -c 'import json,sys
m={}
for l in open(sys.argv[1]):
    l=l.strip()
    if l and not l.startswith(("#","//")):
        o=json.loads(l); m=o.get("meta",{}) if "meta" in o else {}; break
print(m.get(sys.argv[2], sys.argv[3]))' "$script" "$1" "$2"; }
world="$(meta world flat)"
timeout_s="$(meta timeout 600)"
width="$(meta width 640)"; height="$(meta height 480)"; gui="$(meta guiScale 2)"
extra_opts="$(meta options '')"
extra_props="$(meta properties '')"     # server.properties overrides, key=value,key=value
dev_cmds="$(meta devCommands False)"     # True: -DMC_DEBUG_ENABLED -DMC_DEBUG_DEV_COMMANDS (serverpack, debugconfig)
packs="$(meta packs False)"              # True: serve lab/sandbox/packs on http://127.0.0.1:8000/
job="$(mktemp -d /tmp/job.XXXXXX)"
CLIENT_PID=; SERVER_PID=; XVFB_PID=; HTTP_PID=
cleanup() {
  kill -9 $CLIENT_PID $SERVER_PID $XVFB_PID $HTTP_PID 2>/dev/null
  pkill -f "tail -n +1 -f console.in" 2>/dev/null
  [ -n "${KEEP_JOB:-}" ] || mv "$job" "/tmp/done.$(basename "$job")" 2>/dev/null
}
trap cleanup EXIT
start=$(date +%s)

[ -d "$LAB/worlds/$v/$world" ] || { echo "no world template $v/$world (run mkworld.sh)"; exit 3; }
cp -r "$LAB/worlds/$v/$world" "$job/server"
sed -i "s/^server-port=.*/server-port=$port/" "$job/server/server.properties"
for kv in $(echo "$extra_props" | tr ',' ' '); do
  k="${kv%%=*}"
  if grep -q "^$k=" "$job/server/server.properties"; then sed -i "s|^$k=.*|$kv|" "$job/server/server.properties"
  else echo "$kv" >> "$job/server/server.properties"; fi
done
[ "$dev_cmds" = True ] && export SERVER_JVM_FLAGS="-DMC_DEBUG_ENABLED -DMC_DEBUG_DEV_COMMANDS"
if [ "$packs" = True ]; then
  ( cd "$here/packs" && exec python3 -m http.server 8000 --bind 127.0.0.1 ) > "$job/http.log" 2>&1 &
  HTTP_PID=$!
fi
server_start "$v" "$job/server" || { cp "$job/server/server.log" "$out/$name.server.log"; exit 4; }

disp=$((100 + port % 400))
Xvfb ":$disp" -screen 0 "${width}x${height}x24" -nolisten tcp -noreset > "$job/xvfb.log" 2>&1 &
XVFB_PID=$!
for i in $(seq 50); do [ -e "/tmp/.X11-unix/X$disp" ] && break; sleep 0.1; done

game="$job/game"; mkdir -p "$game"
python3 - "$LAB/versions/$v/launch.json" "$game/options.txt" "$gui" "$extra_opts" <<'PY'
import json, sys
launch = json.load(open(sys.argv[1]))
o = {"version": str(launch["dataVersion"]), "lang": "en_us", "onboardAccessibility": "false", "joinedFirstServer": "true",
     "pauseOnLostFocus": "false", "renderDistance": "5", "simulationDistance": "5", "maxFps": "60", "enableVsync": "false",
     "graphicsPreset": '"custom"', "soundCategory_master": "0.0", "tutorialStep": "none", "narrator": "0",
     "skipMultiplayerWarning": "true", "guiScale": sys.argv[3], "telemetryOptInExtra": "false", "fullscreen": "false",
     "renderClouds": '"false"', "entityShadows": "false", "ao": "false", "mipmapLevels": "0", "biomeBlendRadius": "0",
     "inactivityFpsLimit": '"minimized"'}
for kv in filter(None, sys.argv[4].split(",")):
    k, _, val = kv.partition("=")
    o[k] = val
open(sys.argv[2], "w").write("".join(f"{k}:{val}\n" for k, val in o.items()))
PY
cp="$(python3 -c 'import json,sys; print(":".join(json.load(open(sys.argv[1]))["classpath"]))' "$LAB/versions/$v/launch.json")"
main="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["mainClass"])' "$LAB/versions/$v/launch.json")"
assets="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["assetIndex"])' "$LAB/versions/$v/launch.json")"
uuid="$(offline_uuid "$PLAYER" | tr -d -)"
tape="$job/$name.tape"
( cd "$game" && DISPLAY=":$disp" ALSOFT_DRIVERS=null LIBGL_ALWAYS_SOFTWARE=1 exec "$JAVA" -Xmx2G \
    -javaagent:"$AGENT" -Dgolem.tape="$tape" -Dgolem.script="$script" -Dgolem.server.fifo="$job/server/console.in" \
    -Dgolem.label="$name" -Dgolem.world="$world" -Dgolem.seed="$SEED" \
    -cp "$cp" "$main" --username "$PLAYER" --version "$v" --gameDir "$game" \
    --assetsDir "$LAB/assets" --assetIndex "$assets" --uuid "$uuid" --accessToken 0 --userType legacy \
    --versionType release --width "$width" --height "$height" --quickPlayMultiplayer "127.0.0.1:$port" \
    > "$job/client.log" 2>&1 ) &
CLIENT_PID=$!
status=ok
while kill -0 $CLIENT_PID 2>/dev/null; do
  if [ $(( $(date +%s) - start )) -gt "$timeout_s" ]; then status=timeout; kill -9 $CLIENT_PID; break; fi
  sleep 1
done
wait $CLIENT_PID 2>/dev/null; code=$?
[ "$status" = ok ] && [ $code -ne 0 ] && status="client-exit-$code"
grep -q "script finished: ok" "$job/client.log" || { [ "$status" = ok ] && status=script-not-finished; }
grep -q "script failed" "$job/client.log" && status=script-failed
server_stop "$job/server"
kill $XVFB_PID 2>/dev/null
[ -f "$tape" ] && cp "$tape" "$out/$name.tape"
cp "$job/client.log" "$out/$name.client.log"
cp "$job/server/server.log" "$out/$name.server.log"
[ -f "$job/http.log" ] && cp "$job/http.log" "$out/$name.http.log"
size=$(stat -c %s "$out/$name.tape" 2>/dev/null || echo 0)
echo "{\"name\":\"$name\",\"version\":\"$v\",\"world\":\"$world\",\"status\":\"$status\",\"seconds\":$(( $(date +%s) - start )),\"tapeBytes\":$size}" | tee "$out/$name.job.json"
[ "$status" = ok ]
