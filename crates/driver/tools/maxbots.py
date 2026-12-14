#!/usr/bin/env python3
"""How many bots one golem core sustains. Runs ON a big machine (a boat sandbox: see boat_maxbots.py).

    python3 maxbots.py --steps 400,800,1200,1600 [--view 2] [--xmx 10g] [--golem-cpu 0] [--server-cpus 1-7]

One vanilla server (offline, flat, the given heap) stays up; for each step `golem bench` runs with
one shard and the whole golem process pinned to one CPU (taskset), the bots are spread out with
spreadplayers so each sees a few neighbours rather than all of them, and the measurement window
starts after everyone joined and settled. A step is "sustained" when every bot stayed connected,
ticks ran at 20/s per bot, and the shard's frames were not late (the bots behaved like clients on
an unloaded machine). The server's own tick rate is reported too: past some point the vanilla
server, not golem, is the limit.
"""
import argparse, json, os, re, subprocess, sys, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mcserver import Server
from golemctl import BIN

ap = argparse.ArgumentParser()
ap.add_argument("--steps", default="400,800,1200,1600")
ap.add_argument("--view", type=int, default=2)
ap.add_argument("--version", default="26.2")
ap.add_argument("--xmx", default="10g")
ap.add_argument("--seconds", type=int, default=30)
ap.add_argument("--settle", type=int, default=40)
ap.add_argument("--joins-per-second", type=float, default=25)
ap.add_argument("--spread-range", type=int, default=800)
ap.add_argument("--golem-cpu", default="0")
ap.add_argument("--server-cpus", default="1-7")
ap.add_argument("--port", type=int, default=25700)
a = ap.parse_args()

rows = []
with Server(a.version, port=a.port, level_type="flat", view_distance=a.view, xmx=a.xmx, name="maxbots",
            extra_props={"max-players": 20000, "network-compression-threshold": 256}) as s:
    try:
        jpid = s.pid()
        if jpid:
            subprocess.run(["taskset", "-a", "-p", "-c", a.server_cpus, str(jpid)], capture_output=True)
    except Exception as e:
        print("could not pin the server:", e, file=sys.stderr)
    s.rcon("gamerule spawn_mobs false")
    for i, n in enumerate(int(x) for x in a.steps.split(",")):
        cmd = ["taskset", "-c", a.golem_cpu, BIN, "bench", f"127.0.0.1:{a.port}", "--bots", str(n), "--seconds", str(a.seconds),
               "--settle", str(a.settle), "--view", str(a.view), "--version", a.version, "--shards", "1",
               "--joins-per-second", str(a.joins_per_second), "--prefix", f"s{i}_", "--json", "--join-timeout", str(int(n / a.joins_per_second) + 120)]
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
        time.sleep(n / a.joins_per_second + 5)
        def rcon(cmd):
            try:
                return s.rcon(cmd)
            except Exception as e:  # a lagging server answers late; the old socket is useless then
                s._rcon = None
                return f"(rcon: {e})"
        print("  " + rcon(f"spreadplayers 0 0 16 {a.spread_range} false @a")[:120], file=sys.stderr, flush=True)
        time.sleep(max(0, a.settle - 8))
        mspt = rcon("tick query")
        out = p.communicate()[0]
        try:
            r = json.loads(out.strip().splitlines()[-1])
        except Exception:
            print(f"bench failed at {n}:", out[-500:], file=sys.stderr)
            break
        m = re.search(r"Average time per tick: ([\d.]+)ms", mspt)
        r.update(view=a.view, server_mspt=float(m.group(1)) if m else None, server_tick_query=mspt[:200])
        frames = r["frames_run_per_bot_second"] * r["window_seconds"] * max(1, r["online_at_end"])
        r["late_fraction"] = r["late_frames"] / max(1.0, frames)
        # Sustained: everyone stayed, ticks at 20/s, the core not saturated, and fewer than 1 % of
        # frames started more than 2 ms late.
        ok = r["online_at_end"] == n and r["lost_during_window"] == 0 and r["ticks_per_bot_second"] > 19.8 and r["busiest_shard_utilisation"] < 0.95 and r["late_fraction"] < 0.01
        r["sustained"] = ok
        rows.append(r)
        print(f"bots={n:5d} online={r['online_at_end']} cpu={r['cpu_ms_per_bot_second']:.3f} ms/bot/s shard={100*r['busiest_shard_utilisation']:.1f}% "
              f"ticks={r['ticks_per_bot_second']:.2f}/s late={r['late_frames']:.0f} ({100*r['late_fraction']:.2f}%, max {r['max_late_ms']:.1f} ms) rss={r['rss_mb']:.0f} MB "
              f"({r['rss_kb_per_bot']:.0f} kB/bot) join={r['join_seconds']:.1f}s server_mspt={r['server_mspt']} sustained={ok}", flush=True)
        time.sleep(5)
print(json.dumps(rows))
