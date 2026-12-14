# Shared by mkworld.sh and job.sh (runs on a lab sandbox; also works locally with LAB set).
export LAB="${LAB:-/home/user/lab}"
JAVA="$LAB/jdk/bin/java"
PLAYER="${PLAYER:-golem}"
SEED="${SEED:-20261110}"

offline_uuid() {  # the UUID an offline-mode server gives a name
  python3 -c 'import hashlib,sys,uuid
d=bytearray(hashlib.md5(("OfflinePlayer:"+sys.argv[1]).encode()).digest()); d[6]=d[6]&0x0f|0x30; d[8]=d[8]&0x3f|0x80
print(uuid.UUID(bytes=bytes(d)))' "$1"
}

# server_props <dir> <port> <level-type>
server_props() {
  cat > "$1/server.properties" <<P
online-mode=false
server-ip=127.0.0.1
server-port=$2
level-name=world
level-seed=$SEED
level-type=$3
generate-structures=true
spawn-protection=0
view-distance=6
simulation-distance=5
gamemode=survival
force-gamemode=false
difficulty=normal
enforce-secure-profile=false
allow-flight=true
max-tick-time=-1
sync-chunk-writes=false
pause-when-empty-seconds=-1
enable-rcon=false
enable-query=false
enable-status=true
motd=golem lab
max-players=4
player-idle-timeout=0
white-list=false
network-compression-threshold=256
log-ips=false
accepts-transfers=false
P
  echo "eula=true" > "$1/eula.txt"
  echo "[{\"uuid\":\"$(offline_uuid "$PLAYER")\",\"name\":\"$PLAYER\",\"level\":4,\"bypassesPlayerLimit\":false}]" > "$1/ops.json"
}

# server_start <version> <dir>: starts the server reading console commands from <dir>/console.in
server_start() {
  local v="$1" dir="$2"
  : > "$dir/console.in"
  ( cd "$dir" && exec "$JAVA" ${SERVER_JVM_FLAGS:-} -Xms512M -Xmx1536M -DbundlerRepoDir="$LAB/versions/$v/bundle" \
      -jar "$LAB/versions/$v/server.jar" nogui < <(tail -n +1 -f console.in) > server.log 2>&1 ) &
  SERVER_PID=$!
  for i in $(seq 600); do
    grep -q 'Done (' "$dir/server.log" 2>/dev/null && return 0
    kill -0 $SERVER_PID 2>/dev/null || { echo "server exited early"; tail -20 "$dir/server.log"; return 1; }
    sleep 0.5
  done
  echo "server did not start"; tail -20 "$dir/server.log"; return 1
}

server_cmd() { echo "$2" >> "$1/console.in"; }

# server_stop <dir>
server_stop() {
  server_cmd "$1" "stop"
  for i in $(seq 120); do kill -0 $SERVER_PID 2>/dev/null || break; sleep 0.5; done
  kill -9 $SERVER_PID 2>/dev/null || true
  pkill -f "tail -n +1 -f console.in" 2>/dev/null || true
}
