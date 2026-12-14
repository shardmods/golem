#!/usr/bin/env python3
"""Soak golem against Paper 26.2 + GrimAC (runs ON a sandbox prepared by setup.sh).

    python3 golem_soak.py --world flat --bots 50 --minutes 40 --tapes a.tape,b.tape [--fuzz 0.5] --out DIR

One Paper server (offline, the lab's world template, Grim with verbose console output), one
`golem serve`, N bots joining at 5/s, each op (scripts type commands) and moved to its own spot.
Every bot then loops until the time is up: with probability --fuzz a 2-minute random-input run
(`fuzz`, no attack/use), else the replay of a random recorded tape (the inputs the real client
consumed, with the tape's server console steps issued for this bot). At the end: Grim's flags per
check and per bot (from the console), server teleports per bot beyond the ones we caused (a
setback is a teleport), disconnects, and kicks.
"""
import argparse, json, os, random, re, shutil, subprocess, sys, threading, time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from golemctl import Golem

ap = argparse.ArgumentParser()
ap.add_argument("--world", default="flat")
ap.add_argument("--bots", type=int, default=20)
ap.add_argument("--minutes", type=float, default=10)
ap.add_argument("--tapes", default="")
ap.add_argument("--fuzz", type=float, default=0.5)
ap.add_argument("--port", type=int, default=25600)
ap.add_argument("--xmx", default="6G")
ap.add_argument("--out", default="soak")
ap.add_argument("--seed", type=int, default=1)
ap.add_argument("--course-copies", type=int, default=0, help="course world: build this many copies of the course 128 blocks apart; bot i replays on copy i %% N")
ap.add_argument("--pens", type=int, default=0, help="flat world: glass pens of 5x5 blocks, bots shared out over them (they keep bumping into each other)")
ap.add_argument("--sync", action="store_true", help="replays started by the GolemSync plugin ($GRIM/golemsync.jar), console steps on their recorded ticks")
ap.add_argument("--replay-fps", default=None, help="frame rate for the bots (e.g. fast); default: each bot's ordinary rate")
a = ap.parse_args()
rnd = random.Random(a.seed)
LAB = Path(os.environ.get("LAB", "/home/user/lab"))
GRIM = Path(os.environ.get("GRIM", "/home/user/grim"))
out = Path(a.out)
out.mkdir(parents=True, exist_ok=True)
sdir = out / "server"
if sdir.exists():
    shutil.rmtree(sdir)
shutil.copytree(LAB / "worlds" / "26.2" / a.world, sdir)
props = (sdir / "server.properties").read_text()
for k, v in {"server-port": a.port, "max-players": 1000, "player-idle-timeout": 0, "spawn-protection": 0}.items():
    props = re.sub(rf"^{k}=.*$", f"{k}={v}", props, flags=re.M) if re.search(rf"^{k}=", props, re.M) else props + f"{k}={v}\n"
(sdir / "server.properties").write_text(props)
subprocess.run(["bash", "-c", f'. {GRIM}/lib.sh; grim_prepare "{sdir}"' + (f'; cp {GRIM}/golemsync.jar "{sdir}/plugins/"' if a.sync else "")], check=True)
sys.path.insert(0, str(HERE))
import worlds
java = str(LAB / "jdk" / "bin" / "java")
log = open(sdir / "server.log", "w")
srv = subprocess.Popen([java, "-Xms1G", f"-Xmx{a.xmx}", "-jar", str(GRIM / "paper.jar"), "nogui"], cwd=sdir, stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT, text=True)
console_lock = threading.Lock()


def console(cmd):
    with console_lock:
        srv.stdin.write(cmd + "\n")
        srv.stdin.flush()


def server_log():
    return (sdir / "server.log").read_text(errors="replace")


deadline = time.time() + 900
while "Done (" not in server_log():
    if srv.poll() is not None or time.time() > deadline:
        print(server_log()[-3000:])
        sys.exit("server did not start")
    time.sleep(1)
console("gamerule spawn_mobs false")
pen_centres = []
if a.course_copies > 1:
    for line in worlds.course_copies(a.course_copies):
        if line.startswith(("forceload", "setworldspawn")) or "-48 -16 47 95" in line:
            pass
        console(line)
        if line.startswith("forceload"):
            time.sleep(8)
    print(f"built {a.course_copies} course copies", flush=True)
if a.pens:
    cmds, pen_centres = worlds.pens(a.pens)
    for line in cmds:
        console(line)
        if line.startswith("forceload"):
            time.sleep(15)
    print(f"built {a.pens} pens", flush=True)

tapes = [t for t in a.tapes.split(",") if t]
g = Golem.launch("--shards", "1", "--no-blocklist")
g.call("subscribe", events=["lifecycle", "actions"])
names = [f"g{i}" for i in range(a.bots)]
spawn_opts = {"fps": a.replay_fps} if a.replay_fps else {}
g.call("spawn", name="g{}", count=a.bots, addr=f"127.0.0.1:{a.port}", version="26.2", joins_per_second=5, view_distance=6, **spawn_opts)

ours = Counter()      # teleports we caused (tp, and tapes' console steps that move the player)
spawned, actions, kinds = set(), {}, Counter()
disconnects = []
start = time.time()
end = start + a.minutes * 60


def next_action(bot):
    if not tapes or rnd.random() < a.fuzz:
        r = g.one("fuzz", bot, seed=rnd.randrange(1 << 40), ticks=2400, combat=False)["action"]
        kinds["fuzz"] += 1
    else:
        t = rnd.choice(tapes)
        # The recording started from a fresh player: same state, same inputs (the tp is ours).
        for cmd in (f"clear {bot}", f"gamemode survival {bot}", f"effect clear {bot}"):
            console(cmd)
        place(bot, names.index(bot))
        dx = copy_dx(bot)
        if a.sync:
            info = g.call("replay_steps", tape=t)
            sched = out / f"sched-{bot}.tsv"
            sched.write_text("".join(f"{k}\t{worlds.shift_command(re.sub(rf'\b{re.escape(info['player'])}\b', bot, c), dx)}\n" for k, c in info["server_steps"]))
            ours[bot] += sum(1 for _, c in info["server_steps"] if c.split()[0] in ("tp", "teleport", "spreadplayers", "kill"))
            r = g.one("replay", bot, tape=t, sync="golem-sync")["action"]
            console(f"golemsync arm {bot} {sched.resolve()}")
        else:
            r = g.one("replay", bot, tape=t)["action"]
        kinds[Path(t).stem] += 1
    actions[r] = bot


def copy_dx(bot):
    return (names.index(bot) % a.course_copies) * worlds.COURSE_SPACING if a.course_copies > 1 else 0


def place(bot, i):
    # Each bot on its own spot: its pen, its course copy's start (where a fresh player spawns,
    # facing +z like the recording), or a flat grid 24 blocks apart, facing a random way.
    if pen_centres:
        x, y, z = pen_centres[i % len(pen_centres)]
        console(f"tp {bot} {x + rnd.uniform(-1.5, 1.5):.2f} {y} {z + rnd.uniform(-1.5, 1.5):.2f} {rnd.uniform(-180, 180):.1f} 0")
        ours[bot] += 1
    elif a.world == "course":
        console(f"tp {bot} {copy_dx(bot) + 0.5} -60 0.5 0 0")
        ours[bot] += 1
    elif a.world == "flat":
        x, z = (i % 10) * 24 + 0.5, (i // 10) * 24 + 0.5
        console(f"tp {bot} {x} -60 {z} {rnd.uniform(-180, 180):.1f} 0")
        ours[bot] += 1


due = []  # (time, bot): start its first action then
while time.time() < end:
    now = time.time()
    for t, b in [d for d in due if d[0] <= now]:
        due.remove((t, b))
        next_action(b)
    if g.events:
        m = g.events.pop(0)
    else:
        try:
            m = g._line(1)
        except Exception:
            continue
    ev, bot = m.get("event"), m.get("bot")
    if ev == "spawned" and bot not in spawned:
        spawned.add(bot)
        console(f"op {bot}")
        place(bot, names.index(bot))
        due.append((time.time() + 2.0, bot))
    elif ev == "action_done":
        b = actions.pop(m.get("action"), None)
        if b and time.time() < end:
            next_action(b)
    elif ev == "server_command":
        cmd = worlds.shift_command(re.sub(rf"\b{re.escape(m.get('recorded_player', 'golem'))}\b", bot, m["command"]), copy_dx(bot))
        if cmd.split()[0] in ("tp", "teleport", "spreadplayers", "kill"):
            ours[bot] += 1
        console(cmd)
    elif ev == "disconnected":
        disconnects.append((bot, m.get("reason")))
    elif ev == "spawned":
        pass

elapsed_h = (time.time() - start) / 3600
states = g.call("state", bots="*")
g.close()
console("stop")
try:
    srv.wait(timeout=120)
except Exception:
    srv.kill()

text = re.sub(r"\x1b\[[0-9;]*m", "", server_log())
flag = re.compile(r"Grim\s*\S*\s+(\S+) failed (\S+?)(\*?) \(x([\d.]+)\)\s*(.*)$")
by_check, by_bot, samples = Counter(), defaultdict(Counter), defaultdict(list)
for line in text.splitlines():
    m = flag.search(line)
    if m:
        who, check, _, vl, verbose = m.groups()
        by_check[check] += 1
        by_bot[who][check] += 1
        if len(samples[check]) < 8:
            samples[check].append(line[-300:])
extra_tp = {}
for b, st in (states or {}).items():
    if isinstance(st, dict) and "teleports" in st:
        # one teleport at join, plus the ones we caused
        extra_tp[b] = st["teleports"] - 1 - ours[b]
kicks = [l for l in text.splitlines() if re.search(r"kicked|Kicked|lost connection: (?!Disconnected)", l)]
moved = [l for l in text.splitlines() if "moved wrongly" in l or "moved too quickly" in l]
res = {
    "world": a.world, "bots": a.bots, "spawned": len(spawned), "hours": round(elapsed_h, 3), "bot_hours": round(elapsed_h * len(spawned), 2),
    "runs": dict(kinds), "flags_by_check": dict(by_check), "flags_by_bot": {k: dict(v) for k, v in by_bot.items()},
    "extra_teleports": {k: v for k, v in extra_tp.items() if v}, "extra_teleports_total": sum(v for v in extra_tp.values() if v > 0),
    "disconnects": disconnects[:50], "kicks": kicks[:20], "moved_warnings": len(moved), "flag_samples": dict(samples),
}
(out / "result.json").write_text(json.dumps(res, indent=1))
print(json.dumps({k: res[k] for k in ("world", "spawned", "bot_hours", "runs", "flags_by_check", "extra_teleports_total", "moved_warnings")}))
print("disconnects:", len(disconnects), "kicks:", len(kicks))
