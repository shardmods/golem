#!/usr/bin/env python3
"""Measurements behind crates/driver/TIMING.md, taken from tapes of the real client.

  python3 crates/driver/tools/measure_tapes.py lab/tapes/26.2/*.tape

Per tape: the time from the handling of the level_chunk_with_light that contains the player to
player_loaded (in ms, frames and ticks), then over all tapes: frame interval and ticks-per-frame
distributions, and the delay from a main-thread `ping` being handled to the end of that frame.
"""
import struct, sys, statistics, collections
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "lab"))
import tapetool as T

def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, int(len(v) * p / 100))] if v else float("nan")

def main(paths):
    delays, frames_all, tpf = [], [], collections.Counter()
    ev13_to_loaded = []
    for path in paths:
        recs = T.load(path)
        m = T.meta_of(recs)
        names = T.Names(m.get("game.version", "26.2"))
        pos = None; chunk_t = None; chunk_frame = chunk_tick = None; loaded = None; ev13 = None
        frame = tick = 0; last_frame_t = None; ticks_in_frame = 0; started = False
        chunks = {}
        for nanos, tag, e in recs:
            if tag == "FrameStart":
                if last_frame_t is not None and started:
                    frames_all.append((nanos - last_frame_t) / 1e6)
                    tpf[ticks_in_frame] += 1
                last_frame_t = nanos; frame += 1; ticks_in_frame = 0
            elif tag == "TickStart":
                tick = e["tick"]; ticks_in_frame += 1
            elif tag == "PacketIn" and e["proto"] == 4:
                n = T.pname(names, e, "clientbound"); f = e["frame"]; _, k = T.mc_varint(f)
                if n == "level_chunk_with_light":
                    cx, cz = struct.unpack_from(">ii", f, k)
                    chunks.setdefault((cx, cz), (nanos, frame, tick))
                elif n == "player_position" and pos is None:
                    _, k2 = T.mc_varint(f[k:])
                    pos = struct.unpack_from(">ddd", f, k + k2)
                elif n == "game_event" and f[k] == 13 and ev13 is None:
                    ev13 = nanos
            elif tag == "PacketOut" and e["proto"] == 4:
                n = T.pname(names, e, "serverbound")
                if n == "player_loaded" and loaded is None:
                    loaded = (nanos, frame, tick); started = True
        if pos and loaded:
            key = (int(pos[0] // 16), int(pos[2] // 16))
            c = chunks.get(key)
            if c:
                d = ((loaded[0] - c[0]) / 1e6, loaded[1] - c[1], loaded[2] - c[2])
                delays.append(d)
                if ev13: ev13_to_loaded.append((loaded[0] - ev13) / 1e6)
                print(f"{Path(path).name:40s} chunk->player_loaded {d[0]:8.1f} ms  {d[1]:3d} frames  {d[2]:3d} ticks")
    if delays:
        ms = [d[0] for d in delays]; fr = [d[1] for d in delays]; tk = [d[2] for d in delays]
        print(f"\nchunk->player_loaded over {len(delays)} tapes:")
        for nm, v in (("ms", ms), ("frames", fr), ("ticks", tk)):
            print(f"  {nm:7s} min {min(v):.1f}  p10 {pct(v,10):.1f}  median {statistics.median(v):.1f}  p90 {pct(v,90):.1f}  max {max(v):.1f}  mean {statistics.mean(v):.1f}")
    if ev13_to_loaded:
        v = ev13_to_loaded
        print(f"  game_event(13)->player_loaded ms: min {min(v):.1f} median {statistics.median(v):.1f} max {max(v):.1f}")
    if frames_all:
        v = frames_all
        print(f"\nframe interval after player_loaded, {len(v)} frames: min {min(v):.2f}  p5 {pct(v,5):.2f}  median {statistics.median(v):.2f}  mean {statistics.mean(v):.2f}  p95 {pct(v,95):.2f}  p99 {pct(v,99):.2f}  max {max(v):.2f} ms")
        tot = sum(tpf.values())
        print("ticks per frame:", "  ".join(f"{k}: {100*n/tot:.2f}%" for k, n in sorted(tpf.items())))

if __name__ == "__main__":
    main(sys.argv[1:])
