# Sourced by a copy of lab/sandbox/job.sh on a GrimAC sandbox: the lab's helpers, with the
# vanilla server replaced by Paper 26.2 + packetevents + GrimAC (see README.md here).
. /home/user/lab/sandbox/lib.sh
GRIM="${GRIM:-/home/user/grim}"

# grim_prepare <dir>: plugins, Grim's config, and Paper's downloaded libraries shared from the base.
grim_prepare() {
  local dir="$1"
  mkdir -p "$dir/plugins/GrimAC"
  cp "$GRIM"/plugins/*.jar "$dir/plugins/"
  cp "$GRIM/grim-config.yml" "$dir/plugins/GrimAC/config.yml"
  for d in cache libraries versions; do [ -e "$GRIM/base/$d" ] && ln -sfn "$GRIM/base/$d" "$dir/$d"; done
  return 0
}

server_start() {
  local v="$1" dir="$2"
  grim_prepare "$dir"
  : > "$dir/console.in"
  ( cd "$dir" && exec "$JAVA" -Xms1G -Xmx"${GRIM_XMX:-4G}" -jar "$GRIM/paper.jar" nogui < <(tail -n +1 -f console.in) > server.log 2>&1 ) &
  SERVER_PID=$!
  for i in $(seq 900); do
    grep -q 'Done (' "$dir/server.log" 2>/dev/null && return 0
    kill -0 $SERVER_PID 2>/dev/null || { echo "server exited early"; tail -20 "$dir/server.log"; return 1; }
    sleep 0.5
  done
  echo "server did not start"; tail -20 "$dir/server.log"; return 1
}
