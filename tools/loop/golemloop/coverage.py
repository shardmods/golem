"""The coverage ledger: which features the passing corpus exercises, counted in passing tapes.

Features come from two places:
  the script next to the tape:  world:, family:, step:, block: (setblock/fill), entity: (summon),
                                item: (give/item replace/fuzz kit), fuzz:gui/actions/rich
  the tape itself:              sb:<serverbound packet>, cb:<clientbound packet>, screen:<class>,
                                gui:<action>
Every tape in lab/tapes/<version>/ is in the gated corpus (the gate fails if one does not pass),
so it counts as passing. Per-tape results are cached by (size, mtime) in state/coverage-cache.json.
"""
import collections
import json
import re
import struct
import sys
from pathlib import Path

from .paths import ROOT, STATE, TAPES

ID_RE = re.compile(r"(?:minecraft:)?([a-z0-9_]+)")


def _mc(name):
    m = ID_RE.match(name.strip())
    return m.group(1) if m else None


def script_features(lines):
    feats = set()
    meta = {}
    for line in lines:
        s = line.strip()
        if not s.startswith("{"):
            continue
        try:
            step = json.loads(s)
        except json.JSONDecodeError:
            continue
        if "meta" in step:
            meta = step["meta"]
            feats.add("world:" + meta.get("world", "flat"))
            if meta.get("gen"):
                feats.add("family:" + meta["gen"].get("family", "?"))
            continue
        for k in step:
            if k not in ("after", "timeout", "ticks", "down"):
                feats.add("step:" + k)
        cmd = step.get("server") or step.get("cmd") or ""
        if cmd:
            words = cmd.split()
            if words[0] == "setblock" and len(words) >= 5:
                b = _mc(words[4].split("[")[0])
                b and feats.add("block:" + b)
            elif words[0] == "fill" and len(words) >= 8:
                b = _mc(words[7].split("[")[0])
                b and feats.add("block:" + b)
            elif words[0] == "summon" and len(words) >= 2:
                e = _mc(words[1])
                e and feats.add("entity:" + e)
            elif words[0] == "give" and len(words) >= 3:
                i = _mc(words[2].split("[")[0])
                i and feats.add("item:" + i)
            elif words[0] == "item" and " with " in cmd:
                i = _mc(cmd.split(" with ", 1)[1].split("[")[0])
                i and feats.add("item:" + i)
            elif words[0] == "gamemode":
                feats.add("gamemode:" + words[1])
            elif words[0] == "effect" and len(words) >= 4:
                e = _mc(words[3])
                e and feats.add("effect:" + e)
        if "fuzz" in step:
            f = step["fuzz"]
            feats.add("fuzz:gui" if f.get("gui", True) else "fuzz:nogui")
            feats.add("fuzz:actions" if f.get("actions", True) else "fuzz:noactions")
            if "rich" in f:
                feats.add("fuzz:rich")
                for it in f["rich"].get("kit", []):
                    i = _mc(it.split("[")[0].split()[0])
                    i and feats.add("item:" + i)
    return feats


def _tapetool():
    sys.path.insert(0, str(ROOT / "lab"))
    import tapetool
    return tapetool


def tape_features(path):
    """Packet names, screens and GUI actions on one tape. Skips record bodies it does not need."""
    tt = _tapetool()
    data = Path(path).read_bytes()
    if data[:8] != tt.MAGIC:
        return set()
    feats, version, raw = set(), None, []
    p, n = 8, len(data)
    while p < n:
        try:
            c = tt.Cur(data, p, n)
            tag, ln = c.varint(), c.varint()
            if c.p + ln > n:
                break
            end = c.p + ln
            c.end = end
            if tag == 0:
                c.varint()
                kv = dict((c.str(), c.str()) for _ in range(c.varint()))
                version = version or kv.get("game.version")
            elif tag in (4, 5):
                c.varint()
                c.varint()
                proto = c.u8()
                c.u8()
                if tag == 5:
                    c.varint()
                pid, _ = tt.mc_varint(data[c.p:end])
                raw.append(("sb" if tag == 5 else "cb", proto, pid))
            elif tag == 8:
                c.varint()
                if c.u8() == 0:
                    feats.add("screen:" + c.str())
                else:
                    feats.add("gui:" + c.str())
            p = end
        except (IndexError, struct.error, UnicodeDecodeError):
            break
    names = tt.Names(version or "26.2")
    for flow, proto, pid in set(raw):
        feats.add(f"{flow}:{names.get(proto, 'serverbound' if flow == 'sb' else 'clientbound', pid)}")
    return feats


class Coverage:
    def __init__(self, counts=None, families=None):
        self.counts = collections.Counter(counts or {})
        self.families = collections.Counter(families or {})

    def count(self, feature):
        return self.counts.get(feature, 0)

    def weight(self, feature):
        """Generation weight: uncovered features are favoured."""
        return 1.0 / (1.0 + self.count(feature))

    def digest(self):
        import hashlib
        return hashlib.sha1(json.dumps(sorted(self.counts.items())).encode()).hexdigest()[:10]

    def to_json(self):
        return {"counts": dict(sorted(self.counts.items())), "families": dict(self.families)}

    @classmethod
    def from_json(cls, d):
        return cls(d.get("counts"), d.get("families"))


def build(versions, cache_path=None, log=lambda *a: None):
    cache_path = Path(cache_path or STATE / "coverage-cache.json")
    try:
        cache = json.loads(cache_path.read_text())
    except (OSError, json.JSONDecodeError):
        cache = {}
    cov = Coverage()
    fresh = 0
    for v in versions:
        for tape in sorted((TAPES / v).glob("*.tape")):
            st = tape.stat()
            key = str(tape)
            ent = cache.get(key)
            if not ent or ent.get("size") != st.st_size or ent.get("mtime") != st.st_mtime:
                script = tape.with_suffix(".jsonl")
                feats = set()
                if script.exists():
                    feats |= script_features(script.read_text().splitlines())
                feats |= tape_features(tape)
                ent = {"size": st.st_size, "mtime": st.st_mtime, "features": sorted(feats)}
                cache[key] = ent
                fresh += 1
            for f in ent["features"]:
                cov.counts[f] += 1
                if f.startswith("family:"):
                    cov.families[f[7:]] += 1
    if fresh:
        log(f"coverage: scanned {fresh} new or changed tapes")
        cache_path.parent.mkdir(parents=True, exist_ok=True)
        cache_path.write_text(json.dumps(cache))
    return cov
