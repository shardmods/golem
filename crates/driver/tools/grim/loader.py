#!/usr/bin/env python3
"""Background load for a lab recording (started by lib_load.sh once the job's Paper server is up):
N golem bots in glass pens running golem's fuzzer until the recorded player leaves; the real client
is then measured on a busy server like the golem soaks. Writes per-bot teleports at the end.

    loader.py --dir SERVER_DIR --port P [--bots 40]
"""
import argparse, json, os, random, re, sys, time
from pathlib import Path
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent)); sys.path.insert(0, str(HERE))
from golemctl import Golem
import worlds

ap = argparse.ArgumentParser()
ap.add_argument("--dir", required=True); ap.add_argument("--port", type=int, required=True); ap.add_argument("--bots", type=int, default=40)
a = ap.parse_args()
d = Path(a.dir)
log = lambda *m: print(time.strftime("%H:%M:%S"), *m, flush=True)
console = lambda c: open(d / "console.in", "a").write(c + "\n")
slog = lambda: (d / "server.log").read_text(errors="replace") if (d / "server.log").exists() else ""
spawn_pen = [] if not os.environ.get("LOAD_SPAWN_PEN") else [(-1.0, -60, -1.0), (1.5, -60, -1.0), (-1.0, -60, 1.5)]
real_pen = bool(os.environ.get("LOAD_REAL_PEN"))
cmds, centres = worlds.pens((a.bots - len(spawn_pen)) // 4 + (1 if real_pen else 0))
if real_pen:
    # The first far pen (centre 203.5 -60 203.5, where farpen.jsonl teleports the recorded player)
    # holds the player and 3 bots, like its neighbours' 4 bots.
    cx, cy, cz = centres[0]
    spawn_pen = [(cx - 1.5, cy, cz - 1.5), (cx + 1.5, cy, cz - 1.5), (cx - 1.5, cy, cz + 1.5)]
    centres = centres[1:]
if spawn_pen and not real_pen:
    # A 5x5 pen around the world spawn, where the recorded player appears: it shares it with 3 bots.
    cmds = ["forceload add -16 -16 16 16", "fill -3 -60 -3 3 -58 3 minecraft:glass", "fill -2 -60 -2 2 -58 2 minecraft:air"] + cmds
for c in cmds:
    console(c)
    if c.startswith("forceload"):
        time.sleep(10)
g = Golem.launch("--shards", "1", "--no-blocklist")
rnd = random.Random(7)
try:
    g.call("subscribe", events=["actions"])
    g.call("spawn", name="L{}", count=a.bots, addr=f"127.0.0.1:{a.port}", version="26.2", joins_per_second=10, view_distance=6)
    bots = [f"L{i}" for i in range(a.bots)]
    for i, b in enumerate(bots):
        g.one("wait", b, cond={"type": "spawned"}, timeout_ms=60000)
        if i < len(spawn_pen):
            x, y, z = spawn_pen[i]
            console(f"tp {b} {x} {y} {z} {rnd.uniform(-180, 180):.1f} 0")
        else:
            x, y, z = centres[(i - len(spawn_pen)) % len(centres)]
            console(f"tp {b} {x + rnd.uniform(-1.5, 1.5):.2f} {y} {z + rnd.uniform(-1.5, 1.5):.2f} {rnd.uniform(-180, 180):.1f} 0")
    t0 = {b: g.one("state", b)["teleports"] for b in bots}
    acts = {g.one("fuzz", b, seed=rnd.randrange(1 << 40), ticks=2400)["action"]: b for b in bots}
    log(f"{a.bots} bots fuzzing in {len(centres)} pens")
    while "golem left the game" not in slog():
        for e in list(g.events):
            g.events.remove(e)
            if e.get("event") == "action_done" and e.get("action") in acts:
                b = acts.pop(e["action"])
                acts[g.one("fuzz", b, seed=rnd.randrange(1 << 40), ticks=2400)["action"]] = b
        try:
            g.events.append(g._line(1))
        except Exception:
            pass
    tele = {b: g.one("state", b)["teleports"] - t0[b] for b in bots}
    log("teleports per bot during the recording (minus the pen tp):", json.dumps(tele))
finally:
    g.close()
