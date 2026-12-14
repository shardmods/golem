#!/usr/bin/env python3
"""Summarise a boat_grim.py run: Grim flags per check for the real client (each recorded script's
server log) and for golem (soak results), and setbacks (server teleports beyond the expected ones).

    python3 crates/driver/tools/grim/analyze.py RUN_DIR

Vanilla setbacks: `player_position` packets the client received after its script started, minus
the script's own console `tp` steps.
"""
import json, re, sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "lab"))
import tapetool as T

FLAG = re.compile(r"Grim\s*\S*\s+(\S+) failed (\S+?)(\*?) \(x([\d.]+)\)\s*(.*)$")
run = Path(sys.argv[1])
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


vanilla = {}
total = Counter()
for log in sorted((run / "outA").glob("*.server.log")):
    name = log.name[: -len(".server.log")]
    text = re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace"))
    flags = Counter(m.group(2) for l in text.splitlines() if (m := FLAG.search(l)))
    samples = [l[-250:] for l in text.splitlines() if FLAG.search(l)][:6]
    tape = run / "outA" / f"{name}.tape"
    tele, started, tps = 0, False, 0
    status = json.loads((run / "outA" / f"{name}.job.json").read_text()).get("status") if (run / "outA" / f"{name}.job.json").exists() else "?"
    if tape.exists():
        for _, tag, ev in T.records(tape.read_bytes()):
            if tag == "Note" and ev.get("text", "").startswith("script-start"):
                started = True
            elif tag == "Note" and re.match(r"script: server (tp|teleport|spreadplayers|kill) ", ev.get("text", "")):
                tps += 1
            elif started and tag == "PacketIn" and ev["proto"] == 4 and varint(ev["frame"]) == pp_id:
                tele += 1
    vanilla[name] = {"status": status, "flags": dict(flags), "teleports_after_start": tele, "script_teleports": tps, "setbacks": max(0, tele - tps), "samples": samples}
    total.update(flags)

golem = {}
for d in ("soak_flat", "soak_course"):
    p = run / d / "result.json"
    if p.exists():
        golem[d] = json.loads(p.read_text())

print("== real vanilla client against Paper + GrimAC")
for k, v in vanilla.items():
    print(f"  {k:24s} {v['status']:14s} flags={v['flags'] or '-'} setbacks={v['setbacks']} (teleports after start {v['teleports_after_start']}, by the script {v['script_teleports']})")
print("  total flags by check:", dict(total) or "none")
for d, r in golem.items():
    print(f"== golem {d}: {r['spawned']} bots, {r['bot_hours']} bot-hours, runs {r['runs']}")
    print("  flags by check:", r["flags_by_check"] or "none")
    print("  extra teleports (setbacks):", r["extra_teleports_total"], r["extra_teleports"])
    print("  server movement warnings:", r["moved_warnings"], " disconnects:", len(r["disconnects"]), " kicks:", len(r["kicks"]))
    for check, lines in r.get("flag_samples", {}).items():
        print(f"  sample {check}:")
        for l in lines[:3]:
            print("     ", l)
json.dump({"vanilla": vanilla, "golem": golem}, open(run / "summary.json", "w"), indent=1)
