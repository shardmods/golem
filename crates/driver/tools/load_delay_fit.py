#!/usr/bin/env python3
"""Fit the `player_loaded` delay (TIMING.md, "player_loaded") from real-client tapes.

    python3 load_delay_fit.py TAPE_OR_DIR ... [--json OUT]

For every join on every tape: t0 = the later of the arrival of the `level_chunk_with_light` that
holds the player (column of the login position) and of `game_event` 13 (the client starts waiting
for the player's section then; LevelLoadTracker.loadingPacketsReceived). `player_loaded` leaves in
the first client tick after the render thread reported the section compiled, so the compile
finished between the start of the tick before and the start of the tick that sent it: the delay
is interval-censored, [prev TickStart - t0, TickStart - t0]. Reported: the distribution of the
interval midpoints, and a log-normal fitted to them (mu, sigma of ln ms), plus the frames between
the chunk and `player_loaded`.
"""
import glob, json, math, struct, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "lab"))
import tapetool as T

ids = {}


def pid(version, flow, name):
    if version not in ids:
        ids[version] = json.load(open(ROOT / f"lab/packets/{version}.json"))["play"]
    return ids[version][flow][f"minecraft:{name}"]["protocol_id"]


def varint(b, i=0):
    v = s = 0
    while True:
        x = b[i]
        i += 1
        v |= (x & 0x7f) << s
        s += 7
        if not x & 0x80:
            return v, i


def joins(path):
    recs = T.load(path)
    meta = T.meta_of(recs)
    v = meta.get("game.version") or Path(path).parent.name
    CH, PP, GE = pid(v, "clientbound", "level_chunk_with_light"), pid(v, "clientbound", "player_position"), pid(v, "clientbound", "game_event")
    LOGIN, PL = pid(v, "clientbound", "login"), pid(v, "serverbound", "player_loaded")
    out = []
    st = None
    ticks = []  # TickStart times
    frames = 0
    for ns, tag, e in recs:
        if tag == "TickStart":
            ticks.append(ns)
        elif tag == "FrameStart":
            frames += 1
        elif tag in ("PacketIn", "PacketOut") and e["proto"] == 4:
            f = e["frame"]
            p, i = varint(f)
            if tag == "PacketIn":
                if p in (LOGIN,):
                    st = {"col": None, "chunk": None, "ge13": None}
                elif st is None:
                    continue
                elif p == PP and st["col"] is None:
                    _, j = varint(f, i)
                    x, y, z = struct.unpack(">ddd", f[j:j + 24])
                    st["col"] = (math.floor(x) >> 4, math.floor(z) >> 4)
                elif p == CH and st["col"] is not None and st["chunk"] is None:
                    cx, cz = struct.unpack(">ii", f[i:i + 8])
                    if (cx, cz) == st["col"]:
                        st["chunk"], st["chunk_frames"] = ns, frames
                elif p == GE and st["ge13"] is None and f[i] == 13:
                    st["ge13"] = ns
            elif p == PL and st is not None and st["chunk"] is not None and st["ge13"] is not None:
                t0 = max(st["chunk"], st["ge13"])
                prev = [t for t in ticks if t <= ns]
                hi = prev[-1] - t0 if prev else ns - t0
                lo = prev[-2] - t0 if len(prev) > 1 else hi - 50e6
                out.append({"tape": str(path), "version": v, "lo_ms": max(0.0, lo / 1e6), "hi_ms": max(0.0, hi / 1e6),
                            "to_player_loaded_ms": (ns - t0) / 1e6, "frames": frames - st["chunk_frames"]})
                st = None
    return out


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(q * (len(xs) - 1) + 0.5))]


args = [a for a in sys.argv[1:] if not a.startswith("--")]
jout = sys.argv[sys.argv.index("--json") + 1] if "--json" in sys.argv else None
if jout:
    args.remove(jout)
paths = []
for a in args:
    paths += sorted(glob.glob(f"{a}/**/*.tape", recursive=True)) if Path(a).is_dir() else [a]
rows, bad = [], 0
for p in paths:
    try:
        rows += joins(p)
    except Exception as e:
        bad += 1
mids = [(r["lo_ms"] + r["hi_ms"]) / 2 for r in rows]
logs = [math.log(max(m, 1.0)) for m in mids]
mu = sum(logs) / len(logs)
sigma = math.sqrt(sum((l - mu) ** 2 for l in logs) / (len(logs) - 1))
by_v = {}
for r, m in zip(rows, mids):
    by_v.setdefault(r["version"], []).append(m)
print(f"{len(paths)} tapes ({bad} unreadable), {len(rows)} joins")
for name, xs in [("all", mids)] + sorted(by_v.items()):
    print(f"  {name:7s} n={len(xs):4d}  min {min(xs):7.1f}  p10 {pct(xs, .1):7.1f}  median {pct(xs, .5):7.1f}  p90 {pct(xs, .9):7.1f}  max {max(xs):7.1f} ms")
fr = [r["frames"] for r in rows]
print(f"  frames chunk -> player_loaded: min {min(fr)} median {pct(fr, .5)} max {max(fr)}")
print(f"  log-normal fit of the midpoints: median exp(mu) = {math.exp(mu):.1f} ms, sigma = {sigma:.3f} (mu = {mu:.4f})")
if jout:
    json.dump({"n": len(rows), "tapes": len(paths), "mu": mu, "sigma": sigma, "min_ms": min(mids), "rows": rows}, open(jout, "w"), indent=1)
