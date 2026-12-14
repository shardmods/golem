#!/usr/bin/env python3
"""Round four: every inbound player_position on both sides, with its teleport id (the same id
twice = vanilla resending an unconfirmed teleport) and tick, from a boat_grim2.py run directory.

    python3 r4_analyze.py RUN_DIR

real client:  outA/run*/<script>.tape (synced runs) and outF/run*/farpen.tape (far pen);
golem:        compare/run*/<script>.golem1/server.log (GolemSync position_out lines) and
              the far-pen bots' packet traces fptrace/run*/L*.trace plus the far-pen server logs.
"""
import json, re, struct, sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "lab"))
import tapetool as T

run = Path(sys.argv[1])
PP = json.load(open(ROOT / "lab/packets/26.2.json"))["play"]["clientbound"]["minecraft:player_position"]["protocol_id"]
POS = re.compile(r"golemsync position_out (\S+) ms (\d+) client_tick (-?\d+) chunks_3s (\d+) id (\S+) pos (\S+) (\S+) (\S+) rel (\d+) writer (.*)$")
TP = re.compile(r"^script: server (tp|teleport|spreadplayers|kill) ")


def varint(b, i=0):
    v = s = 0
    while True:
        x = b[i]
        i += 1
        v |= (x & 0x7f) << s
        s += 7
        if not x & 0x80:
            return v, i


def tape_positions(tape):
    """[(script tick or None, teleport id, x, y, z)] for every inbound player_position, and the
    number of script teleports (console tp steps)."""
    out, tick, start, tps = [], None, None, 0
    for _, tag, e in T.records(tape.read_bytes()):
        if tag == "TickStart":
            tick = e["tick"]
        elif tag == "Note" and e["text"].startswith("script-start tick="):
            start = int(e["text"].split("tick=")[1].split()[0])
        elif tag == "Note" and TP.match(e["text"]):
            tps += 1
        elif tag == "PacketIn" and e["proto"] == 4:
            pid, i = varint(e["frame"])
            if pid == PP:
                tid, i = varint(e["frame"], i)
                x, y, z = struct.unpack(">ddd", e["frame"][i:i + 24])
                out.append((None if start is None or tick is None else tick - start, tid, round(x, 3), round(y, 3), round(z, 3)))
    return out, tps


def resends(rows, key=1):
    ids = Counter(r[key] for r in rows)
    return sum(c - 1 for c in ids.values() if c > 1)


def server_positions(log, who=None):
    rows = []
    for l in re.sub(r"\x1b\[[0-9;]*m", "", log.read_text(errors="replace")).splitlines():
        m = POS.search(l)
        if m and (who is None or who(m.group(1))):
            rows.append({"player": m.group(1), "ms": int(m.group(2)), "client_tick": int(m.group(3)), "chunks_3s": int(m.group(4)),
                         "id": m.group(5), "pos": m.group(6, 7, 8), "writer": m.group(10).strip()[:160]})
    return rows


def writer_kind(w):
    if "Grim" in w or "grim" in w:
        return "grim"
    if "lambda$sendPacket" in w:
        return "vanilla (main thread)"
    if w.startswith("(queued"):
        return "queued, no frame"
    return w[:60]


report = {}
print("== (2) synced replays: inbound player_position after the script start (beyond the script's own tp steps)")
for script in ("walk-jump-sprint-sneak", "swim", "elytra-flight"):
    real, gol = [], []
    for rd in sorted((run / "outA").glob("run*"), key=lambda p: int(p.name[3:])):
        t = rd / f"{script}.tape"
        if t.exists():
            rows, tps = tape_positions(t)
            after = [r for r in rows if r[0] is not None and r[0] >= 0]
            real.append({"run": rd.name, "extra": max(0, len(after) - tps), "after_start": after, "before_start": len([r for r in rows if r not in after]), "resends": resends(rows)})
    for rd in sorted((run / "compare").glob("run*"), key=lambda p: int(p.name[3:])):
        res = json.loads((rd / "result.json").read_text()) if (rd / "result.json").exists() else []
        r = next((x for x in res if x["tape"] == script), None)
        sl = rd / f"{script}.golem1" / "server.log"
        rows = server_positions(sl) if sl.exists() else []
        base = None
        if sl.exists():
            m = re.search(r"golemsync armed \S+ base (\d+)", sl.read_text(errors="replace"))
            base = int(m.group(1)) if m else None
        after = [p for p in rows if base is not None and p["client_tick"] > base]
        gol.append({"run": rd.name, "extra": r and r.get("setbacks"), "extra_by_server_log": None if base is None else len(after), "base": base, "flags": r and r.get("flags"), "positions": rows,
                    "resends": sum(c - 1 for c in Counter(x["id"] for x in rows).values() if c > 1)})
    rx = [x["extra"] for x in real]
    gx = [x["extra"] for x in gol]
    print(f"{script:24s} real {sum(1 for v in rx if v)}/{len(rx)} runs with extras {rx} | golem {sum(1 for v in gx if v)}/{len(gx)} runs with extras {gx}")
    gl = [x["extra_by_server_log"] for x in gol]
    print(f"{'':24s} golem, counted from the server's position_out log after the sync start tick: {gl}")
    for x in real:
        if x["extra"]:
            print(f"    real {x['run']}: {x['after_start']} resends {x['resends']}")
    for x in gol:
        if x["extra"]:
            print(f"    golem {x['run']}: " + f"base {x['base']}: " + "; ".join(f"t{p['client_tick']} id {p['id']} {writer_kind(p['writer'])} chunks {p['chunks_3s']}" for p in x["positions"]))
    report[script] = {"real": real, "golem": gol}

print()
print("== (1) far pen on a busy server: inbound player_position after the pen teleport")
fp = {}
for rd in sorted((run / "outF").glob("run*"), key=lambda p: int(p.name[3:])):
    t = rd / "farpen.tape"
    sl = rd / "farpen.server.log"
    srv = server_positions(sl) if sl.exists() else []
    if t.exists():
        rows, tps = tape_positions(t)
        after = [r for r in rows if r[0] is not None and r[0] >= 0]
        real_extra = max(0, len(after) - tps)
    else:
        rows, after, real_extra = [], [], None
    # Per golem bot: position packets after its own pen teleport (the loader's first tp), from the server log.
    per = defaultdict(list)
    for p in srv:
        per[p["player"]].append(p)
    bots = {}
    for b, ps in per.items():
        if b == "golem":
            continue
        # Packets 1-2: join and the loader's pen tp; the rest happen in the pen.
        bots[b] = ps[2:]
    golem_rows = per.get("golem", [])
    pen0 = {b for b in bots if b in ("L0", "L1", "L2")}
    near = {b: v for b, v in bots.items() if b in pen0}
    far = {b: v for b, v in bots.items() if b not in pen0}
    kinds = Counter(writer_kind(p["writer"]) for v in bots.values() for p in v) + Counter(writer_kind(p["writer"]) for p in golem_rows[2:])
    print(f"{rd.name}: real client {real_extra} extra (tape) / server log {len(golem_rows)} incl. join+tp; "
          f"its 3 pen mates {[len(v) for v in near.values()]}; other {len(far)} bots: total {sum(len(v) for v in far.values())}, "
          f"per bot {sorted(Counter(len(v) for v in far.values()).items())}; writers {dict(kinds)}")
    for p in golem_rows:
        print(f"    real client: t{p['client_tick']} id {p['id']} pos {' '.join(p['pos'])} chunks {p['chunks_3s']} {writer_kind(p['writer'])}")
    ex = [p for v in bots.values() for p in v][:12]
    for p in ex:
        print(f"    bot {p['player']}: t{p['client_tick']} id {p['id']} pos {' '.join(p['pos'])} chunks {p['chunks_3s']} {p['writer'][:120]}")
    fp[rd.name] = {"real_extra": real_extra, "real_rows": after, "server_real": golem_rows, "bots": bots}
report["farpen"] = fp
json.dump(report, open(run / "r4_report.json", "w"), indent=1, default=str)
