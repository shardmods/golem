#!/usr/bin/env python3
"""Golem bots that push the real client while the lab records it (runs on a lab sandbox, started
by lib.sh here right after the job's server is up).

    pusher.py --dir SERVER_DIR --port P --version V --scenario NAME [--bots 2] [--log FILE]

Waits for the scenario's `tp golem x y z` in the server log (push-*.jsonl), spawns the bots next
to the player and then, in step with the script's phases:
  15 s  each bot walks into the player (re-aimed every half second at its current position)
   6 s  bots stand still while the player walks into them
  10 s  bots walk into the player again (the player sneaks)
then stand until the player leaves. Positions come from golem's own entity table (the bot sees
the player entity), never from the server.
"""
import argparse, math, os, re, sys, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from golemctl import Golem

ap = argparse.ArgumentParser()
ap.add_argument("--dir", required=True)
ap.add_argument("--port", type=int, required=True)
ap.add_argument("--version", default="26.2")
ap.add_argument("--scenario", required=True)
ap.add_argument("--bots", type=int, default=2)
ap.add_argument("--player", default="golem")
a = ap.parse_args()
d = Path(a.dir)
log = lambda *m: print(time.strftime("%H:%M:%S"), *m, flush=True)


def server_log():
    p = d / "server.log"
    return p.read_text(errors="replace") if p.exists() else ""


def console(cmd):
    with open(d / "console.in", "a") as f:
        f.write(cmd + "\n")


deadline = time.time() + 240
m = None
while time.time() < deadline:
    m = re.search(rf"Teleported {a.player} to (-?[\d.]+), (-?[\d.]+), (-?[\d.]+)", server_log())
    if m:
        break
    time.sleep(0.2)
if not m:
    sys.exit("no scenario teleport seen")
px, py, pz = map(float, m.groups())
log(f"scenario {a.scenario}: player at {px} {py} {pz}")
t0 = time.time()

g = Golem.launch("--shards", "1", "--no-blocklist")
try:
    bots = [f"p{i}" for i in range(a.bots)]
    for b in bots:
        g.call("spawn", name=b, addr=f"127.0.0.1:{a.port}", version=a.version, fps=60)
    for b in bots:
        log(b, g.one("wait", b, cond={"type": "spawned"}, timeout_ms=30000))
    # Place the bots 2.5 blocks from the player (on the platform's inner side for the ledge).
    offsets = [(-2.5, 0.0), (0.0, -2.5), (0.0, 2.5), (-2.5, 2.5)]
    for b, (ox, oz) in zip(bots, offsets):
        console(f"tp {b} {px + ox:.2f} {py} {pz + oz:.2f} 0 0")
    time.sleep(1.0)

    def player_pos(b):
        ents = g.one("entities", b, within=32)
        best = None
        for e in ents if isinstance(ents, list) else []:
            if e.get("type") == "minecraft:player":
                if best is None or e.get("distance", 99) < best.get("distance", 99):
                    best = e
        return best["pos"] if best else None

    def push(seconds):
        end = time.time() + seconds
        while time.time() < end:
            for b in bots:
                p = player_pos(b)
                if p:
                    g.call("cancel", bots=b)
                    g.one("walk_to", b, x=p[0], z=p[2], tolerance=0.1)
            time.sleep(0.5)
        for b in bots:
            g.call("cancel", bots=b)

    # The script: tp, then 20 ticks, then phase 1 (300 ticks).
    while time.time() - t0 < 1.0:
        time.sleep(0.1)
    log("phase 1: bots push"); push(15)
    log("phase 2: bots stand"); time.sleep(6)
    log("phase 3: bots push (player sneaking)"); push(10)
    log("bots stand until the player leaves")
    end = time.time() + 120
    while time.time() < end and f"{a.player} left the game" not in server_log():
        time.sleep(0.5)
    st = {b: g.one("state", b) for b in bots}
    log("bot states:", {b: {k: s.get(k) for k in ("pos", "teleports", "phase")} for b, s in st.items()})
finally:
    g.close()
