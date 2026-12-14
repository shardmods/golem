#!/usr/bin/env python3
"""Flag-for-flag table from a boat_grim2.py run: per script, Grim flags per check for each real-client
run (outA/run*/<script>.server.log) and each golem synced replay (compare/run*/result.json),
setbacks on both sides, and the Simulation offsets (to see whether two flags are the same event).

    python3 compare_table.py RUN_DIR [--join-window 5]

Real-client flags within --join-window seconds of the join are listed separately (the
software-rendered lab client's slow first frames; golem's replay starts after its own join).
"""
import json, re, sys
from collections import Counter, defaultdict
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "lab"))
import tapetool as T

run = Path(sys.argv[1])
JOIN_WINDOW = float(sys.argv[sys.argv.index("--join-window") + 1]) if "--join-window" in sys.argv else 5.0
FLAG = re.compile(r"\[(\d\d:\d\d:\d\d)[^\]]*\]: Grim\s*\S*\s+(\S+) failed (\S+?)(\*?) \(x([\d.]+)\)\s*(\S*)")
JOIN = re.compile(r"\[(\d\d:\d\d:\d\d)[^\]]*\]: (\S+) joined the game")
pp_id = json.load(open(ROOT / "lab/packets/26.2.json"))["play"]["clientbound"]["minecraft:player_position"]["protocol_id"]


def varint(b):
    v = s = i = 0
    while True:
        x = b[i]
        v |= (x & 0x7f) << s
        s += 7
        i += 1
        if not x & 0x80:
            return v


def secs(t):
    return datetime.strptime(t, "%H:%M:%S")


real = defaultdict(list)  # script -> [ {flags, join_flags, setbacks, offsets} per run ]
for rd in sorted((run / "outA").glob("run*")):
    for log in sorted(rd.glob("*.server.log")):
        name = log.name[: -len(".server.log")]
        text = re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace"))
        joined = next((secs(m.group(1)) for l in text.splitlines() if (m := JOIN.search(l))), None)
        flags, early, offs = Counter(), Counter(), []
        for l in text.splitlines():
            m = FLAG.search(l)
            if not m:
                continue
            t, check, off = secs(m.group(1)), m.group(3), m.group(6)
            if joined and (t - joined).total_seconds() <= JOIN_WINDOW:
                early[check] += 1
            else:
                flags[check] += 1
                if check == "Simulation":
                    offs.append(off)
        tele, started, tps = 0, False, 0
        tape = rd / f"{name}.tape"
        if tape.exists():
            for _, tag, ev in T.records(tape.read_bytes()):
                if tag == "Note" and ev.get("text", "").startswith("script-start"):
                    started = True
                elif tag == "Note" and re.match(r"script: server (tp|teleport|spreadplayers|kill) ", ev.get("text", "")):
                    tps += 1
                elif started and tag == "PacketIn" and ev["proto"] == 4 and varint(ev["frame"]) == pp_id:
                    tele += 1
        real[name].append({"run": rd.name, "flags": dict(flags), "join_flags": dict(early), "setbacks": max(0, tele - tps), "offsets": offs})

golem = defaultdict(list)
for rf in sorted((run / "compare").glob("run*/result.json")):
    for r in json.loads(rf.read_text()):
        offs = [m.group(6) for l in r.get("flag_lines", []) if (m := FLAG.search(l)) and m.group(3) == "Simulation"]
        golem[r["tape"]].append({"run": rf.parent.name, "flags": r.get("flags", {}), "setbacks": r.get("setbacks"), "offsets": offs})

fmt = lambda d: ", ".join(f"{k} {v}" for k, v in sorted(d.items())) or "-"
print(f"{'script':24s} {'real client (per run)':52s} | golem (per run)")
for name in sorted(set(real) | set(golem)):
    rs, gs = real.get(name, []), golem.get(name, [])
    for i in range(max(len(rs), len(gs))):
        r = rs[i] if i < len(rs) else None
        g = gs[i] if i < len(gs) else None
        rtxt = f"{fmt(r['flags'])}; setbacks {r['setbacks']}" + (f" [join: {fmt(r['join_flags'])}]" if r and r["join_flags"] else "") if r else ""
        gtxt = f"{fmt(g['flags'])}; setbacks {g['setbacks']}" if g else ""
        print(f"{name if i == 0 else '':24s} {rtxt:52s} | {gtxt}")
tot = lambda rows, key: sum((Counter(x[key]) for x in rows), Counter())
allr = [x for v in real.values() for x in v]
allg = [x for v in golem.values() for x in v]
print()
print("totals, real client (after join):", fmt(tot(allr, "flags")), "| at join:", fmt(tot(allr, "join_flags")), "| setbacks", sum(x["setbacks"] for x in allr))
print("totals, golem:                    ", fmt(tot(allg, "flags")), "| setbacks", sum((x["setbacks"] or 0) for x in allg))
sim_r = Counter(o for x in allr for o in x["offsets"])
sim_g = Counter(o for x in allg for o in x["offsets"])
print("Simulation offsets only on the golem side:", {k: v for k, v in sim_g.items() if k not in sim_r} or "none")
print("Simulation offsets only on the real side: ", {k: v for k, v in sim_r.items() if k not in sim_g} or "none")
json.dump({"real": real, "golem": golem}, open(run / "compare_table.json", "w"), indent=1)
