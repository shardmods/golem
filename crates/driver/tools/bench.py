#!/usr/bin/env python3
"""Benchmark: a vanilla server plus `golem bench`, one line of results per configuration.

    python3 crates/driver/tools/bench.py --bots 100 --views 2,8,12 --worlds flat,default [--move] [--seconds 30]
                                         [--xmx 1g] [--shards 1] [--flush packet] [--perf out.data]

For each world and view distance: start a fresh server (offline, the given heap), connect the bots
at --joins-per-second, let them settle, then measure over --seconds. CPU is the shard threads'
own CPU time (CLOCK_THREAD_CPUTIME_ID), memory is the golem process's RSS growth per spawned bot.
"""
import argparse, json, subprocess, sys, os
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mcserver import Server
from golemctl import BIN

ap = argparse.ArgumentParser()
ap.add_argument("--bots", type=int, default=100)
ap.add_argument("--views", default="2,8,12")
ap.add_argument("--worlds", default="flat")
ap.add_argument("--version", default="26.2")
ap.add_argument("--seconds", type=int, default=30)
ap.add_argument("--settle", type=int, default=15)
ap.add_argument("--joins-per-second", type=float, default=20)
ap.add_argument("--shards", type=int, default=1)
ap.add_argument("--xmx", default="1g")
ap.add_argument("--flush", default="packet")
ap.add_argument("--fps", default=None)
ap.add_argument("--move", action="store_true")
ap.add_argument("--spread", type=int, default=0, help="spreadplayers radius after joining (0 = everyone at spawn)")
ap.add_argument("--port", type=int, default=25651)
ap.add_argument("--perf", default=None, help="record a perf profile of the measurement window into this file")
a = ap.parse_args()
rows = []
for world in a.worlds.split(","):
    for vd in map(int, a.views.split(",")):
        with Server(a.version, port=a.port, level_type=world, view_distance=vd, xmx=a.xmx, name=f"bench-{world}") as s:
            s.rcon("gamerule spawn_mobs false") if a.version != "26.1.2" else None
            cmd = [BIN, "bench", f"127.0.0.1:{a.port}", "--bots", str(a.bots), "--seconds", str(a.seconds), "--settle", str(a.settle), "--view", str(vd),
                   "--version", a.version, "--shards", str(a.shards), "--joins-per-second", str(a.joins_per_second), "--flush", a.flush, "--json"]
            if a.fps:
                cmd += ["--fps", a.fps]
            if a.move:
                cmd += ["--move"]
            if a.perf:
                cmd = ["perf", "record", "-F", os.environ.get("PERF_FREQ", "999"), os.environ.get("PERF_G", "-g"), "-D", os.environ.get("PERF_DELAY_MS", str(int(1000 * (a.bots / a.joins_per_second + 3 + a.settle)))) or "1", "-o", a.perf, "--"] + cmd
            p = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
            if a.spread:
                import time
                time.sleep(a.bots / a.joins_per_second + 5)
                print("  " + s.rcon(f"spreadplayers 0 0 3 {a.spread} false @a")[:100], file=sys.stderr)
            out = p.communicate()[0]
            try:
                r = json.loads(out.strip().splitlines()[-1])
            except Exception:
                print("bench failed:", out[-500:], file=sys.stderr)
                continue
            bad = [l for l in s.log().splitlines() if "moved wrongly" in l or "moved too quickly" in l]
            r.update(world=world, view=vd, server_move_warnings=len(bad))
            rows.append(r)
            print(f"{world:8s} vd={vd:2d} bots={r['online_at_end']}/{a.bots} cpu={r['cpu_ms_per_bot_second']:.3f} ms/bot/s  rss={r['rss_kb_per_bot']:.0f} kB/bot  "
                  f"in={r['packets_in_per_bot_second']:.1f} pkt/s {r['kb_in_per_bot_second']:.1f} kB/s  out={r['packets_out_per_bot_second']:.1f} pkt/s  writes={r['writes_per_bot_second']:.1f}/s  "
                  f"ticks={r['ticks_per_bot_second']:.2f}/s  late={r['late_frames']:.0f} (max {r['max_late_ms']:.1f} ms)  shard={100*r['busiest_shard_utilisation']:.1f}%  "
                  f"join={r['join_seconds']:.1f}s lost={r['lost_while_joining']}+{r['lost_during_window']} warn={len(bad)}", flush=True)
print(json.dumps(rows))
