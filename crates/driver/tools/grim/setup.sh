#!/usr/bin/env bash
# setup.sh: on a golem-lab sandbox, put Paper 26.2 (official download API, sha256-checked) and the
# uploaded plugins in $GRIM, run Paper once to fetch its libraries and write Grim's default
# config, then turn on Grim's verbose console output (every flag, not only alerts).
set -euo pipefail
GRIM="${GRIM:-/home/user/grim}"
. "$GRIM/lib.sh"
cd "$GRIM"
meta=$(curl -sf https://fill.papermc.io/v3/projects/paper/versions/26.2/builds/latest)
url=$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["downloads"]["server:default"]["url"])' "$meta")
sha=$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["downloads"]["server:default"]["checksums"]["sha256"])' "$meta")
build=$(python3 -c 'import json,sys; print(json.loads(sys.argv[1])["id"])' "$meta")
curl -sfL "$url" -o paper.jar
echo "$sha  paper.jar" | sha256sum -c -
echo "paper 26.2 build $build"
sha256sum plugins/*.jar
mkdir -p base && cd base
server_props . 25599 flat
echo "eula=true" > eula.txt
mkdir -p plugins && cp ../plugins/*.jar plugins/
( exec "$JAVA" -Xmx2G -jar ../paper.jar nogui < <(sleep 600) > first.log 2>&1 ) &
pid=$!
for i in $(seq 600); do grep -q 'Done (' first.log && break; kill -0 $pid || { tail -30 first.log; exit 1; }; sleep 1; done
kill $pid; wait $pid 2>/dev/null || true
python3 - plugins/GrimAC/config.yml "$GRIM/grim-config.yml" <<'PY'
import re, sys
s = open(sys.argv[1]).read()
s2 = re.sub(r"(verbose:\s*\n\s*print-to-console:\s*)false", r"\1true", s, count=1)
assert s2 != s, "verbose.print-to-console not found"
open(sys.argv[2], "w").write(s2)
PY
grep -A1 "^verbose:" "$GRIM/grim-config.yml"; grep -A1 "^alerts:" "$GRIM/grim-config.yml"
grep -iE "grim|packetevents" first.log | head -5
