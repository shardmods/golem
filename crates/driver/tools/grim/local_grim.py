#!/usr/bin/env python3
"""Reproduce GrimAC findings locally with full golem-side context (small: one Paper server at
-Xmx1g, a few bots). Run through the job queue: `heavy python3 crates/driver/tools/grim/local_grim.py ...`

    python3 local_grim.py --base target-driver/live/paper-base --tapes a.tape,b.tape --minutes 10 [--fuzz-bots 1]

--base holds paper.jar and plugins/ (grimac + packetevents). Grim's default config is written with
verbose console output on. Bot R replays the tapes in turn (their console steps issued for it), bots
F0.. run golem's fuzzer. Every bot is polled at 20 Hz; each server teleport (player_position) is
logged with time, tick, position, velocity, game mode and the action running, and Grim's console
lines are logged as they appear, so each flag and setback can be matched with what the bot did.
"""
import argparse, json, os, re, shutil, socket, struct, subprocess, sys, threading, time, zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
sys.path.insert(0, str(HERE.parent))
from golemctl import Golem
from mcserver import Rcon

ap = argparse.ArgumentParser()
ap.add_argument("--base", default=str(ROOT / "target-driver/live/paper-base"))
ap.add_argument("--tapes", default="")
ap.add_argument("--minutes", type=float, default=10)
ap.add_argument("--fuzz-bots", type=int, default=1)
ap.add_argument("--port", type=int, default=25710)
ap.add_argument("--fps", default="60", help="frame rate of the bots, or fast (1 ms frames: every input on its own tick)")
ap.add_argument("--sync", default=None, help="a GolemSync plugin jar: console steps run by the server on their recorded ticks")
ap.add_argument("--world-cmds", default="", help="lab/worlds presets to apply over RCON first, e.g. common,course")
ap.add_argument("--out", default=str(ROOT / "target-driver/live/local-grim"))
a = ap.parse_args()
JAVA = os.environ.get("GOLEM_JAVA", str(Path.home() / "re-tools/jdk-25.0.5+8/bin/java"))
base, out = Path(a.base), Path(a.out)
if out.exists():
    shutil.rmtree(out)
(out / "plugins" / "GrimAC").mkdir(parents=True)
for j in (base / "plugins").glob("*.jar"):
    shutil.copy(j, out / "plugins")
if a.sync:
    shutil.copy(a.sync, out / "plugins" / "golemsync.jar")
grim = next((base / "plugins").glob("grimac-*.jar"))
cfg = zipfile.ZipFile(grim).read("config/en.yml").decode()
cfg2 = re.sub(r"(verbose:\s*\n\s*print-to-console:\s*)false", r"\1true", cfg, count=1)
assert cfg2 != cfg
(out / "plugins" / "GrimAC" / "config.yml").write_text(cfg2)
for d in ("cache", "libraries", "versions"):
    if (base / d).exists():
        os.symlink((base / d).resolve(), out / d)
(out / "eula.txt").write_text("eula=true\n")
props = {"online-mode": "false", "server-port": a.port, "server-ip": "127.0.0.1", "enable-rcon": "true", "rcon.port": a.port + 1, "rcon.password": "golem",
         "level-type": "minecraft\\:flat", "level-seed": "20261110", "view-distance": 6, "simulation-distance": 5, "spawn-protection": 0, "max-players": 50,
         "pause-when-empty-seconds": -1, "difficulty": "normal", "allow-flight": "true", "enforce-secure-profile": "false", "player-idle-timeout": 0, "white-list": "false"}
(out / "server.properties").write_text("".join(f"{k}={v}\n" for k, v in props.items()))
log = open(out / "server.out", "w")
srv = subprocess.Popen([JAVA, "-Xmx1g", "-Xms256m", "-jar", str(base / "paper.jar"), "nogui"], cwd=out, stdout=log, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)
t_start = time.time()


def server_text():
    return re.sub(r"\x1b\[[0-9;]*m", "", (out / "server.out").read_text(errors="replace"))


events = []  # (time, source, text)
lock = threading.Lock()


def note(src, text):
    with lock:
        events.append((time.time() - t_start, src, text))
    print(f"{time.time() - t_start:8.2f} {src:6s} {text}", flush=True)


while "Done (" not in server_text():
    if srv.poll() is not None or time.time() - t_start > 900:
        print(server_text()[-3000:])
        sys.exit("server did not start")
    time.sleep(1)
for _ in range(60):
    try:
        rc = Rcon(a.port + 1, "golem")
        break
    except OSError:
        time.sleep(1)
rc.cmd("gamerule spawn_mobs false")
for preset in [p for p in a.world_cmds.split(",") if p]:
    for line in (ROOT / "lab" / "worlds" / f"{preset}.cmds").read_text().splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        rc.cmd(line)
        if "forceload add" in line:
            time.sleep(8)  # the area has to load before blocks can be placed
    note("server", f"applied lab/worlds/{preset}.cmds")
seen_lines = 0


def follow_server():
    global seen_lines
    lines = server_text().splitlines()
    for l in lines[seen_lines:]:
        if " failed " in l or "moved" in l or "Teleported" in l or "kicked" in l.lower():
            note("server", l[-200:])
    seen_lines = len(lines)


tapes = [t for t in a.tapes.split(",") if t]
g = Golem.launch("--shards", "1", "--no-blocklist")
try:
    g.call("subscribe", events=["actions"])
    bots = (["R"] if tapes else []) + [f"F{i}" for i in range(a.fuzz_bots)]
    for b in bots:
        g.call("spawn", name=b, addr=f"127.0.0.1:{a.port}", version="26.2", fps=(a.fps if a.fps == "fast" else int(a.fps)))
    for i, b in enumerate(bots):
        g.one("wait", b, cond={"type": "spawned"}, timeout_ms=60000)
        rc.cmd(f"op {b}")
        rc.cmd(f"tp {b} {i * 40}.5 -60 0.5 0 0")
    current, tp_seen, ti = {}, {}, 0
    for b in bots:
        tp_seen[b] = g.one("state", b)["teleports"]

    def start(b):
        global ti
        if b == "R":
            t = tapes[ti % len(tapes)]
            ti += 1
            # The recording started from a fresh player at spawn: same state, same inputs.
            for cmd in (f"clear {b}", f"gamemode survival {b}", f"effect clear {b}", f"tp {b} 0.5 -60 0.5 0 0"):
                rc.cmd(cmd)
            time.sleep(1.0)
            tp_seen[b] = g.one("state", b)["teleports"]
            if a.sync:
                info = g.call("replay_steps", tape=t)
                sched = out / f"sched-{b}.tsv"
                sched.write_text("".join(f"{k}\t{re.sub(rf'\b{re.escape(info['player'])}\b', b, c)}\n" for k, c in info["server_steps"]))
                current[b] = (Path(t).stem + " (synced)", g.one("replay", b, tape=t, sync="golem-sync")["action"])
                note(b, "arm: " + rc.cmd(f"golemsync arm {b} {sched.resolve()}"))
            else:
                current[b] = (Path(t).stem, g.one("replay", b, tape=t)["action"])
        else:
            seed = int(time.time() * 1000) % (1 << 40)
            current[b] = (f"fuzz seed={seed}", g.one("fuzz", b, seed=seed, ticks=2400, combat=False)["action"])
        note(b, f"start {current[b][0]}")

    for b in bots:
        start(b)
    end = time.time() + a.minutes * 60
    while time.time() < end:
        for e in list(g.events):
            g.events.remove(e)
            if e.get("event") == "server_command":
                cmd = re.sub(rf"\b{re.escape(e.get('recorded_player', 'golem'))}\b", e["bot"], e["command"])
                note(e["bot"], f"console: {cmd}")
                rc.cmd(cmd)
            elif e.get("event") == "action_done" and current.get(e["bot"], (None, None))[1] == e.get("action"):
                note(e["bot"], f"done {current[e['bot']][0]} ok={e.get('ok')} {e.get('detail', '')}")
                start(e["bot"])
        for b in bots:
            st = g.one("state", b)
            if st["teleports"] != tp_seen[b]:
                note(b, f"TELEPORT #{st['teleports']} tick={st['tick']} pos={[round(x, 3) for x in st['pos']]} vel={[round(x, 4) for x in st.get('vel', [0, 0, 0])]} "
                        f"gm={st['game_mode']} fly={st.get('flying')} ground={st.get('on_ground')} water={st.get('in_water')} during {current[b][0]}")
                tp_seen[b] = st["teleports"]
        follow_server()
        time.sleep(0.05)
finally:
    g.close()
    try:
        rc.cmd("stop")
        srv.wait(timeout=60)
    except Exception:
        os.killpg(srv.pid, 9)
json.dump(events, open(out / "events.json", "w"))
