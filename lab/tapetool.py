#!/usr/bin/env python3
"""Reads golem tapes (format: recorder/TAPE.md). Stdlib only; an independent second reader next to
golem/src/tape (Rust).

  tapetool.py info  a.tape [b.tape ...]     one line of counts per tape (+ notes/anomalies)
  tapetool.py dump  a.tape [--from N --to N] [--no-in] [--no-frames]
                                            every event as text; ticks are script-relative with --rel
  tapetool.py out   a.tape                  serverbound packets per tick, with names
  tapetool.py diff  a.tape b.tape [-v]      determinism report: are the serverbound packets of two
                                            recordings of the same script identical? Which fields vary?
  tapetool.py detdir DIR                    the same for every group of <name>.r1.tape, <name>.r2.tape, ...
"""
import collections
import json
import struct
import sys
from pathlib import Path

MAGIC = b"GOLEMTP1"
TAGS = ["Meta", "FrameStart", "TickStart", "TickEnd", "PacketIn", "PacketOut", "Input", "State", "Gui", "Note", "End", "Mark"]
PROTOS = {0: "handshake", 1: "status", 2: "login", 3: "configuration", 4: "play"}
HERE = Path(__file__).resolve().parent


class Cur:
    __slots__ = ("b", "p", "end")

    def __init__(self, b, p, end):
        self.b, self.p, self.end = b, p, end

    def u8(self):
        v = self.b[self.p]
        self.p += 1
        return v

    def varint(self):
        v = shift = 0
        while True:
            x = self.b[self.p]
            self.p += 1
            v |= (x & 0x7F) << shift
            if not x & 0x80:
                return v
            shift += 7

    def zigzag(self):
        v = self.varint()
        return (v >> 1) ^ -(v & 1)

    def f64(self):
        v = struct.unpack_from("<d", self.b, self.p)[0]
        self.p += 8
        return v

    def f32(self):
        v = struct.unpack_from("<f", self.b, self.p)[0]
        self.p += 4
        return v

    def i64(self):
        v = struct.unpack_from("<q", self.b, self.p)[0]
        self.p += 8
        return v

    def remaining(self):
        return self.end - self.p

    def raw(self, n):
        v = self.b[self.p:self.p + n]
        self.p += n
        return v

    def str(self):
        return self.raw(self.varint()).decode()

    def strs(self):
        return [self.str() for _ in range(self.varint())]

    def rest(self):
        return self.raw(self.end - self.p)


def mc_varint(b):
    v = 0
    for i in range(min(5, len(b))):
        v |= (b[i] & 0x7F) << (7 * i)
        if not b[i] & 0x80:
            return v, i + 1
    return -1, 0


def parse_state(c):
    s = {"tick": c.varint()}
    if not c.u8():
        return s
    s["pos"] = (c.f64(), c.f64(), c.f64())
    s["delta"] = (c.f64(), c.f64(), c.f64())
    s["yRot"], s["xRot"] = c.f32(), c.f32()
    s["rotBits"] = c.b[c.p - 8:c.p].hex()
    s["flags"] = c.varint()
    s["pose"], s["gameMode"], s["input"] = c.u8(), c.u8() - 1, c.u8()
    s["slot"] = c.varint()
    s["health"], s["food"], s["saturation"] = c.f32(), c.varint(), c.f32()
    s["fallDistance"] = c.f64()
    s["vehicle"] = c.zigzag()
    t = c.u8()
    if t == 0:
        s["hit"] = None
    elif t == 1:
        s["hit"] = ("miss", (c.f64(), c.f64(), c.f64()))
    elif t == 2:
        s["hit"] = ("block", (c.zigzag(), c.zigzag(), c.zigzag()), c.u8(), c.u8(), (c.f64(), c.f64(), c.f64()))
    else:
        s["hit"] = ("entity", c.varint(), (c.f64(), c.f64(), c.f64()))
    s["container"], s["stateId"] = c.zigzag(), c.varint()
    s["invHash"] = c.raw(8).hex()
    s["containerHash"] = c.raw(8).hex()
    s["carried"] = (c.raw(4).hex(), c.varint())
    s["entityId"] = c.zigzag()
    s["xp"] = (c.varint(), c.f32())
    return s


def parse_input(c):
    k = c.u8()
    if k == 0:
        return {"kind": "Key", "action": c.u8(), "key": c.zigzag(), "aux": c.zigzag(), "mods": c.varint(), "screen": bool(c.u8()), "mappings": c.strs()}
    if k == 1:
        return {"kind": "Char", "char": chr(c.varint())}
    if k == 2:
        e = {"kind": "MouseButton", "action": c.u8(), "button": c.varint(), "mods": c.varint(), "x": c.f64(), "y": c.f64(),
             "screen": bool(c.u8()), "mappings": c.strs()}
        if c.remaining() >= 8:
            e["nanos"] = c.i64()
        return e
    if k == 3:
        return {"kind": "MouseMove", "x": c.f64(), "y": c.f64(), "flags": c.u8()}
    if k == 4:
        return {"kind": "Scroll", "dx": c.f64(), "dy": c.f64()}
    if k == 5:
        return {"kind": "Turn", "dx": c.f64(), "dy": c.f64(), "dt": c.f64(), "flags": c.u8()}
    if k == 6:
        return {"kind": "Focus", "focused": bool(c.u8())}
    if k in (7, 8, 9):
        return {"kind": ("Chat", "Command", "UnattendedCommand")[k - 7], "text": c.str()}
    if k == 10:
        return {"kind": "MouseMoveRel", "x": c.f64(), "y": c.f64(), "xrel": c.f64(), "yrel": c.f64(), "flags": c.u8()}
    return {"kind": f"Unknown{k}"}


def records(data):
    """Yields (nanos, tag name, event dict). Stops quietly at a truncated tail (sets records.truncated)."""
    if data[:8] != MAGIC:
        raise SystemExit("not a golem tape")
    p, nanos, n = 8, 0, len(data)
    while p < n:
        try:
            c = Cur(data, p, n)
            tag, ln = c.varint(), c.varint()
            if c.p + ln > n:
                raise IndexError
            c.end = c.p + ln
            p = c.end
            nanos += c.varint()
            if tag == 0:
                ev = {"kv": dict((c.str(), c.str()) for _ in range(c.varint()))}
            elif tag == 1:
                ev = {"frame": c.varint(), "advance": bool(c.u8())}
            elif tag in (2, 3):
                ev = {"tick": c.varint()}
            elif tag == 4:
                ev = {"conn": c.varint(), "proto": c.u8(), "flags": c.u8(), "frame": c.rest()}
            elif tag == 5:
                ev = {"conn": c.varint(), "proto": c.u8(), "flags": c.u8(), "seq": c.varint(), "frame": c.rest()}
            elif tag == 6:
                ev = parse_input(c)
            elif tag == 7:
                ev = parse_state(c)
            elif tag == 8:
                if c.u8() == 0:
                    ev = {"kind": "Screen", "class": c.str(), "container": c.zigzag(), "title": c.str()}
                else:
                    ev = {"kind": "Action", "name": c.str(), "ints": [c.zigzag() for _ in range(c.varint())], "strs": c.strs()}
            elif tag in (9, 10):
                ev = {"text": c.str()}
            elif tag == 11:
                ev = {"name": c.str(), "offThread": bool(c.u8() & 1)}
            else:
                ev = {"body": c.rest()}
        except (IndexError, struct.error):
            return
        yield nanos, TAGS[tag] if tag < len(TAGS) else f"Tag{tag}", ev


def load(path):
    return list(records(Path(path).read_bytes()))


class Names:
    def __init__(self, version):
        f = HERE / "packets" / f"{version}.json"
        self.t = {}
        if f.exists():
            for proto, flows in json.loads(f.read_text()).items():
                for flow, pk in flows.items():
                    for name, v in pk.items():
                        self.t[(proto, flow, v["protocol_id"])] = name.removeprefix("minecraft:")

    def get(self, proto, flow, pid):
        return self.t.get((PROTOS.get(proto, "?"), flow, pid), f"{pid:#04x}")


def meta_of(recs):
    return next((e["kv"] for _, t, e in recs if t == "Meta"), {})


def pname(names, ev, flow):
    pid, _ = mc_varint(ev["frame"])
    return names.get(ev["proto"], flow, pid)


def cmd_info(paths):
    for path in paths:
        recs = load(path)
        m = meta_of(recs)
        h = collections.Counter(t for _, t, _ in recs)
        notes = [e["text"] for _, t, e in recs if t == "Note"]
        bad = [x for x in notes if x.startswith(("encode-mismatch", "hook-error", "packet-in without", "script-failed", "encode-at-send"))]
        reorder = sum(1 for x in notes if x.startswith("wire-reorder"))
        end = next((e["text"] for _, t, e in recs if t == "End"), "NO-END")
        secs = recs[-1][0] / 1e9 if recs else 0
        print(f"{Path(path).name}: {m.get('game.version', '?')} end={end} {secs:.1f}s records={len(recs)} ticks={h['TickStart']} "
              f"frames={h['FrameStart']} in={h['PacketIn']} out={h['PacketOut']} input={h['Input']} gui={h['Gui']} "
              f"anomalies={len(bad)} wire-reorders={reorder}")
        for x in bad[:10]:
            print("   !", x[:300])


def fmt_event(names, tag, e):
    if tag == "PacketIn":
        f = "".join(c for bit, c in ((1, "*"), (2, "b"), (4, "D")) if e["flags"] & bit)
        return f"in  {PROTOS.get(e['proto'])}:{pname(names, e, 'clientbound')}{' [' + f + ']' if f else ''} {len(e['frame'])}B"
    if tag == "PacketOut":
        return f"OUT #{e['seq']} {PROTOS.get(e['proto'])}:{pname(names, e, 'serverbound')}{' [*]' if e['flags'] & 1 else ''} {e['frame'].hex()[:120]}"
    if tag == "State":
        if "pos" not in e:
            return "state (no player)"
        return (f"state pos=({e['pos'][0]:.4f},{e['pos'][1]:.4f},{e['pos'][2]:.4f}) rot=({e['yRot']:.2f},{e['xRot']:.2f}) "
                f"flags={e['flags']:#x} in={e['input']:#x} slot={e['slot']} hp={e['health']} hit={e['hit'][0] if e['hit'] else None} "
                f"cont={e['container']}/{e['stateId']}")
    if tag == "Meta":
        return "meta " + " ".join(f"{k}={v}" for k, v in e["kv"].items() if k.startswith(("game.", "player.", "window.gui")))
    return f"{tag} " + " ".join(f"{k}={v}" for k, v in e.items())


def cmd_dump(args):
    path = args[0]
    opt = {a: True for a in args[1:] if a.startswith("--")}
    nums = {args[i]: int(args[i + 1]) for i in range(1, len(args) - 1) if args[i] in ("--from", "--to")}
    recs = load(path)
    names = Names(meta_of(recs).get("game.version", "26.2"))
    tick = -1
    for nanos, tag, e in recs:
        if tag == "TickStart":
            tick = e["tick"]
        if tick < nums.get("--from", -1) or tick > nums.get("--to", 1 << 60):
            continue
        if tag == "PacketIn" and "--no-in" in opt or tag == "FrameStart" and "--no-frames" in opt:
            continue
        print(f"{nanos / 1e6:12.3f}ms t{tick:<6} {fmt_event(names, tag, e)}"[:400])


def out_by_tick(recs):
    """[(tick or None, in_tick, ev)] for every PacketOut; tick is the enclosing or the next TickStart."""
    res, tick, inside, pending = [], -1, False, []
    for _, tag, e in recs:
        if tag == "TickStart":
            tick, inside = e["tick"], True
            res += [(tick, False, p) for p in pending]
            pending = []
        elif tag == "TickEnd":
            inside = False
        elif tag == "PacketOut":
            if inside:
                res.append((tick, True, e))
            else:
                pending.append(e)
    res += [(tick + 1, False, p) for p in pending]
    return res


def script_start(recs):
    for _, tag, e in recs:
        if tag == "Note" and e["text"].startswith("script-start tick="):
            return int(e["text"].split("tick=")[1].split()[0])
    return None


def cmd_out(args):
    recs = load(args[0])
    names = Names(meta_of(recs).get("game.version", "26.2"))
    start = script_start(recs) or 0
    cur, line = None, []
    for tick, inside, e in out_by_tick(recs):
        if tick != cur:
            if line:
                print(f"{cur - start:6}: " + " ".join(line))
            cur, line = tick, []
        line.append(("" if inside else "^") + pname(names, e, "serverbound") + ("*" if e["flags"] & 1 else ""))
    if line:
        print(f"{cur - start:6}: " + " ".join(line))


def cmd_diff(args):
    verbose = "-v" in args
    a, b = [load(p) for p in args if not p.startswith("-")][:2]
    names = Names(meta_of(a).get("game.version", "26.2"))
    report = {}

    def phase(recs):
        start = script_start(recs)
        outs = out_by_tick(recs)
        pre = [e for t, _, e in outs if start is None or t < start]
        main = [(t - start, inside, e) for t, inside, e in outs if start is not None and t >= start and not e["flags"] & 1]
        off = [e for t, _, e in outs if start is not None and t >= start and e["flags"] & 1]
        return start, pre, main, off

    sa, pre_a, main_a, off_a = phase(a)
    sb, pre_b, main_b, off_b = phase(b)
    print(f"script start: client tick {sa} vs {sb}")

    def seq_cmp(label, xs, ys):
        nx = [pname(names, e, "serverbound") for e in xs]
        ny = [pname(names, e, "serverbound") for e in ys]
        same_names = nx == ny
        same_bytes = same_names and all(x["frame"] == y["frame"] for x, y in zip(xs, ys))
        print(f"{label}: {len(xs)} vs {len(ys)} packets; same id sequence: {same_names}; byte-identical: {same_bytes}")
        if not same_names:
            ca, cb = collections.Counter(nx), collections.Counter(ny)
            d = {k: (ca[k], cb[k]) for k in set(ca) | set(cb) if ca[k] != cb[k]}
            print(f"   count differences (a, b): {d}")
        return same_names

    seq_cmp("before script start (login/configuration/join; tick alignment not expected)", pre_a, pre_b)
    if seq_cmp("off-thread sends after start (keep-alive, chunk-batch acks)", off_a, off_b):
        vary = collections.Counter(pname(names, x, "serverbound") for x, y in zip(off_a, off_b) if x["frame"] != y["frame"])
        if vary:
            print(f"   differing payloads: {dict(vary)}")

    # main-thread packets, tick by tick
    ta, tb = collections.defaultdict(list), collections.defaultdict(list)
    for t, inside, e in main_a:
        ta[t].append((inside, e))
    for t, inside, e in main_b:
        tb[t].append((inside, e))
    ticks = sorted(set(ta) | set(tb))
    first_struct = first_bytes = None
    diff_names = collections.Counter()
    byte_masks = collections.defaultdict(lambda: collections.Counter())
    n_same = 0
    for t in ticks:
        xa, xb = ta.get(t, []), tb.get(t, [])
        na = [(i, pname(names, e, "serverbound")) for i, e in xa]
        nb = [(i, pname(names, e, "serverbound")) for i, e in xb]
        if na != nb:
            if first_struct is None:
                first_struct = (t, [n for _, n in na], [n for _, n in nb])
            continue
        if first_struct is not None:
            continue
        ok = True
        for (_, x), (_, y) in zip(xa, xb):
            if x["frame"] != y["frame"]:
                ok = False
                nm = pname(names, x, "serverbound")
                diff_names[nm] += 1
                if len(x["frame"]) == len(y["frame"]):
                    for i, (p, q) in enumerate(zip(x["frame"], y["frame"])):
                        if p != q:
                            byte_masks[nm][i] += 1
                else:
                    byte_masks[nm]["length"] += 1
                if first_bytes is None:
                    first_bytes = (t, nm, x["frame"].hex(), y["frame"].hex())
        n_same += ok
    total = len(ticks)
    print(f"main-thread sends after start: {len(main_a)} vs {len(main_b)} packets over {total} script ticks")
    if first_struct:
        t, na, nb = first_struct
        print(f"   STRUCTURE DIVERGES at script tick {t}: a={na} b={nb}")
        print(f"   ({sum(1 for x in ticks if x < t)} ticks before that had the same packet ids in the same order)")
    else:
        print("   same packet ids in the same order on every tick")
    print(f"   ticks byte-identical before any structural divergence: {n_same}")
    if diff_names:
        print(f"   packets with differing bytes: {dict(diff_names)}")
        for nm, mask in byte_masks.items():
            print(f"      {nm}: differing byte offsets (offset: count) {dict(sorted(mask.items(), key=lambda kv: str(kv[0])))}")
        if first_bytes:
            print(f"   first: tick {first_bytes[0]} {first_bytes[1]}\n      a={first_bytes[2][:160]}\n      b={first_bytes[3][:160]}")
    # state comparison
    def states(recs, start):
        return {e["tick"] - start: e for _, t, e in recs if t == "State" and start is not None and e["tick"] >= start}
    st_a, st_b = states(a, sa), states(b, sb)
    first_state = None
    for t in sorted(set(st_a) & set(st_b)):
        x, y = dict(st_a[t]), dict(st_b[t])
        x.pop("tick"), y.pop("tick")
        if x != y:
            first_state = (t, {k: (x.get(k), y.get(k)) for k in x if x.get(k) != y.get(k)})
            break
    print("player state identical on every common script tick" if first_state is None
          else f"player state first differs at script tick {first_state[0]}: {str(first_state[1])[:600]}")
    if verbose and first_struct:
        t = first_struct[0]
        for label, recs, start in (("a", a, sa), ("b", b, sb)):
            print(f"--- {label} around tick {t}")
            tick = -1
            for nanos, tag, e in recs:
                if tag == "TickStart":
                    tick = e["tick"] - start
                if t - 2 <= tick <= t + 1 and tag not in ("FrameStart",):
                    print(f"   t{tick} {fmt_event(names, tag, e)}"[:300])
    report["identical"] = first_struct is None and not diff_names
    return report


def compare(a, b, names):
    """Compact comparison of two recordings of one script. Returns a dict of findings."""
    def split(recs):
        start = script_start(recs)
        outs = out_by_tick(recs)
        pre = [e for t, _, e in outs if start is None or t < start]
        main = collections.defaultdict(list)
        for t, inside, e in outs:
            if start is not None and t >= start and not e["flags"] & 1:
                main[t - start].append((inside, e))
        off = [e for t, _, e in outs if start is not None and t >= start and e["flags"] & 1]
        states = {e["tick"] - start: e for _, t, e in recs if t == "State" and start is not None and e["tick"] >= start}
        return pre, main, off, states

    pa, ma, oa, sa = split(a)
    pb, mb, ob, sb = split(b)
    nm = lambda e: pname(names, e, "serverbound")
    r = {"ticks": max(len(ma), len(mb)), "packets": sum(map(len, ma.values()))}
    r["pre_same_ids"] = [nm(e) for e in pa] == [nm(e) for e in pb]
    solid = lambda xs: [e["frame"] for e in xs if nm(e) not in ("chunk_batch_received", "client_tick_end")]
    r["pre_same_multiset"] = solid(pa) == solid(pb)
    r["off_same_ids"] = [nm(e) for e in oa] == [nm(e) for e in ob]
    r["off_counts"] = (dict(collections.Counter(nm(e) for e in oa)), dict(collections.Counter(nm(e) for e in ob)))
    first, identical_ticks, vary = None, 0, collections.Counter()
    for t in sorted(set(ma) | set(mb)):
        xa, xb = ma.get(t, []), mb.get(t, [])
        if [(i, nm(e)) for i, e in xa] != [(i, nm(e)) for i, e in xb]:
            first = (t, [nm(e) for _, e in xa], [nm(e) for _, e in xb])
            break
        same = True
        for (_, x), (_, y) in zip(xa, xb):
            if x["frame"] != y["frame"]:
                same = False
                vary[nm(x)] += 1
        identical_ticks += same
    r["first_structural"] = first
    r["identical_ticks"] = identical_ticks
    r["byte_diffs"] = dict(vary)
    r["main_multiset_same"] = collections.Counter(e["frame"] for v in ma.values() for _, e in v) == \
        collections.Counter(e["frame"] for v in mb.values() for _, e in v)
    fs = None
    for t in sorted(set(sa) & set(sb)):
        x, y = dict(sa[t]), dict(sb[t])
        x.pop("tick"), y.pop("tick")
        if x != y:
            fs = (t, sorted(k for k in x if x.get(k) != y.get(k)))
            break
    r["first_state_diff"] = fs
    return r


def cmd_detdir(args):
    """Groups <name>.rK.tape in a directory and compares every recording with the first."""
    d = Path(args[0])
    groups = collections.defaultdict(list)
    for f in sorted(d.glob("*.r*.tape")):
        groups[f.name.rsplit(".r", 1)[0]].append(f)
    for name, files in sorted(groups.items()):
        tapes = [load(f) for f in files]
        names = Names(meta_of(tapes[0]).get("game.version", "26.2"))
        for i in range(1, len(tapes)):
            r = compare(tapes[0], tapes[i], names)
            if r["first_structural"] is None and not r["byte_diffs"]:
                verdict = f"IDENTICAL main-thread output on all {r['ticks']} ticks ({r['packets']} packets)"
            elif r["first_structural"] is None:
                verdict = f"same packet order on all {r['ticks']} ticks; bytes differ in {r['byte_diffs']}"
            else:
                t, xa, xb = r["first_structural"]
                verdict = (f"identical for {r['identical_ticks']} ticks, then order differs at tick {t}: {xa} vs {xb}"
                           + (f"; byte diffs before: {r['byte_diffs']}" if r["byte_diffs"] else "")
                           + ("; same packets overall (only timing differs)" if r["main_multiset_same"] else ""))
            print(f"{name} r1 vs r{i + 1}: {verdict}")
            print(f"    login/config/join identical apart from chunk_batch_received and the number of ticks: {r['pre_same_multiset']}; off-thread: same order {r['off_same_ids']} {r['off_counts'][0]} vs {r['off_counts'][1]}")
            print(f"    player state: {'identical on all common ticks' if r['first_state_diff'] is None else 'first differs at tick %d in %s' % r['first_state_diff']}")


if __name__ == "__main__":
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    cmd, rest = sys.argv[1], sys.argv[2:]
    {"info": cmd_info, "dump": cmd_dump, "out": cmd_out, "diff": cmd_diff, "detdir": cmd_detdir}[cmd](rest)
