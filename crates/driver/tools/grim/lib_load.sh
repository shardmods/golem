# Sourced by a copy of lab/sandbox/job.sh: Paper + Grim (lib.sh here) plus loader.py's 40 fuzzing
# golem bots started once the server is up, so the real client is recorded on a busy server.
. "${GRIM:-/home/user/grim}/lib.sh"
eval "$(declare -f server_start | sed '1s/server_start/grim_server_start/')"
server_start() {
  sed -i "s/^max-players=.*/max-players=100/" "$2/server.properties"   # the lab template allows 4
  [ -f "${GRIM:-/home/user/grim}/golemsync.jar" ] && { mkdir -p "$2/plugins"; cp "${GRIM:-/home/user/grim}/golemsync.jar" "$2/plugins/"; }   # logs every teleport with its cause
  grim_server_start "$@" || return 1
  local port; port=$(grep '^server-port=' "$2/server.properties" | cut -d= -f2)
  mkdir -p /home/user/load-logs
  ( cd /home/user/g/crates/driver/tools/grim && exec python3 -u loader.py --dir "$2" --port "$port" --bots "${LOAD_BOTS:-40}" ) > "/home/user/load-logs/$(date +%H%M%S).log" 2>&1 &
  sleep "${LOAD_SETTLE:-40}"   # let the bots join and start before the real client connects
  return 0
}
