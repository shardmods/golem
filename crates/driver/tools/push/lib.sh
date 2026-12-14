# Sourced by a copy of lab/sandbox/job.sh on a lab sandbox: the lab's helpers, unchanged, plus the
# pusher (golem bots that walk into the recording player) started once the server is up.
# PUSH_SCENARIO names the scenario (push-<name>.jsonl); unset: no bots.
. /home/user/lab/sandbox/lib.sh
eval "$(declare -f server_start | sed '1s/server_start/lab_server_start/')"
server_start() {
  lab_server_start "$@" || return 1
  if [ -n "${PUSH_SCENARIO:-}" ]; then
    local port; port=$(grep '^server-port=' "$2/server.properties" | cut -d= -f2)
    mkdir -p /home/user/push-logs
    ( cd /home/user/g/crates/driver/tools/push && exec python3 -u pusher.py --dir "$2" --port "$port" --version "$1" --scenario "$PUSH_SCENARIO" ) \
      > "/home/user/push-logs/$PUSH_SCENARIO-$1.log" 2>&1 &
  fi
  return 0
}
