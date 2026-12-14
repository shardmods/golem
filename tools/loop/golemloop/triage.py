"""Reading golem-verify's output, first-diff signatures, clustering, and cheap minimisation.

A signature names WHAT diverged, without the numbers that change from run to run:
  packet:MovePlayerPosRot:on_ground,y     a packet both sent, these top-level fields differ
  extra:Swing / missing:UseItemOn          one side sent a packet the other did not
  state:delta,pos                          per-tick player state, these parts differ
  gui:containerInput / gui-extra:... / gui-missing:...
  error:<first words>                      the tape could not be replayed
Clusters group failures by signature across scripts and versions (the versions are listed in the
cluster), so one cause that shows on all three versions is one work item.
"""
import hashlib
import json
import re

TICK_RE = re.compile(r"^tick (\d+) \(\+([\d.]+)s\): ")


def parse_verify(text):
    """golem-verify output -> {tape path: result}. result: {"passed", "error", "divergences": [(kind, msg)]}."""
    res, cur, last = {}, None, None
    for line in text.splitlines():
        if not line.strip():
            continue
        if not line.startswith(" "):
            cur = {"passed": False, "error": None, "divergences": [], "summary": ""}
            res[line.strip()] = cur
            last = None
            continue
        if cur is None:
            continue
        s = line.strip()
        if line.startswith("      ") and last is not None:  # continuation of a multi-line divergence
            kind, msg = cur["divergences"][last]
            cur["divergences"][last] = (kind, msg + "\n" + s)
            continue
        if s.startswith("PASS"):
            cur["passed"], cur["summary"] = True, s
        elif s.startswith("FAIL"):
            cur["passed"], cur["summary"] = False, s
        elif s.startswith("ERROR"):
            cur["passed"], cur["error"] = False, s[len("ERROR"):].strip()
        else:
            m = re.match(r"first (packet|state|gui) divergence: (.*)", s)
            if m:
                cur["divergences"].append((m.group(1), m.group(2)))
                last = len(cur["divergences"]) - 1
            elif s.startswith("clientbound decode errors"):
                cur["divergences"].append(("decode", s))
                last = None
            else:
                last = None
    return res


def first_diff(result):
    """The earliest divergence of a failed result: (kind, tick or None, message)."""
    if result.get("error"):
        return ("error", None, result["error"])
    best = None
    order = {"packet": 0, "state": 1, "gui": 2, "decode": 3}
    for kind, msg in result["divergences"]:
        m = TICK_RE.match(msg)
        tick = int(m.group(1)) if m else None
        key = (tick if tick is not None else 1 << 60, order.get(kind, 9))
        if best is None or key < best[0]:
            best = (key, (kind, tick, msg))
    return best[1] if best else ("unknown", None, result.get("summary", ""))


def _type_and_fields(desc):
    """'Play(MovePlayerPosRot(MovePlayerPosRot { x: 1.0, on_ground: true }))' -> ('MovePlayerPosRot', {'x': '1.0', ...})."""
    desc = desc.strip()
    if desc.startswith("<undecodable"):
        return "undecodable", {}
    brace = desc.find("{")
    head = desc[:brace] if brace >= 0 else desc
    names = re.findall(r"[A-Z][A-Za-z0-9_]*", head)
    name = names[-1] if names else head.split("(")[0][:40]
    fields = {}
    if brace >= 0:
        depth, start, parts = 0, brace + 1, []
        for i in range(brace, len(desc)):
            c = desc[i]
            if c in "{([":
                depth += 1
            elif c in "})]":
                depth -= 1
                if depth == 0:
                    parts.append(desc[start:i])
                    break
            elif c == "," and depth == 1:
                parts.append(desc[start:i])
                start = i + 1
        for p in parts:
            k, sep, v = p.partition(":")
            if sep:
                fields[k.strip()] = v.strip()
    elif "(" in desc:
        # tuple-like: Name(value)
        inner = desc[desc.rfind("(") + 1:].rstrip(")")
        fields["0"] = inner
    return name, fields


def _strip_numbers(s):
    return re.sub(r"-?\d+(\.\d+)?", "#", s)


def signature(kind, msg):
    body = TICK_RE.sub("", msg.split("\n", 1)[0])
    body = re.sub(r"^end of tape: ", "", body)
    if kind == "packet":
        if "differs" in body:
            lines = msg.split("\n")
            van = next((l.split("vanilla:", 1)[1] for l in lines if l.strip().startswith("vanilla:")), "")
            gol = next((l.split("golem:", 1)[1] for l in lines if l.strip().startswith("golem:")), "")
            tv, fv = _type_and_fields(van)
            tg, fg = _type_and_fields(gol)
            if tv != tg:
                return f"packet:{tv}->{tg}"
            diff = sorted(k for k in set(fv) | set(fg) if fv.get(k) != fg.get(k))
            return f"packet:{tv}:{','.join(diff) or 'bytes'}"
        m = re.search(r"golem sent a packet vanilla did not(?: \([^)]*\))?: (.*)", body)
        if m:
            return f"extra:{_type_and_fields(m.group(1))[0]}"
        m = re.search(r"vanilla sent a packet golem did not: (.*)", body)
        if m:
            return f"missing:{_type_and_fields(m.group(1))[0]}"
        return "packet:" + _strip_numbers(body)[:60]
    if kind == "state":
        m = re.search(r"diverges after tick \d+: (.*)", body)
        if m:
            keys = sorted({p.strip().split(" ")[0] for p in m.group(1).split(";") if p.strip()})
            return "state:" + ",".join(keys)
        return "state:" + _strip_numbers(body)[:60]
    if kind == "gui":
        m = re.match(r"vanilla called (\w+) .*, golem did not", body)
        if m:
            return f"gui-missing:{m.group(1)}"
        m = re.match(r"golem called (\w+) .*, vanilla did not", body)
        if m:
            return f"gui-extra:{m.group(1)}"
        m = re.match(r"vanilla called (\w+) ", body)
        if m:
            return f"gui:{m.group(1)}"
        return "gui:" + _strip_numbers(body)[:60]
    if kind == "error":
        return "error:" + " ".join(_strip_numbers(body).split()[:8])
    return f"{kind}:" + _strip_numbers(body)[:60]


def cluster_id(sig):
    return hashlib.sha1(sig.encode()).hexdigest()[:8]


def cluster(failures):
    """failures: [{"script", "version", "sig", "kind", "tick", "msg", "tape"}] -> {sig: cluster}.
    One cluster per signature; versions and scripts are collected in it."""
    out = {}
    for f in failures:
        c = out.setdefault(f["sig"], {"id": cluster_id(f["sig"]), "sig": f["sig"], "versions": set(), "scripts": set(), "members": []})
        c["versions"].add(f["version"])
        c["scripts"].add(f["script"])
        c["members"].append(f)
    for c in out.values():
        c["versions"] = sorted(c["versions"])
        c["scripts"] = sorted(c["scripts"])
        c["members"].sort(key=lambda f: (f["tick"] if f["tick"] is not None else 1 << 60, f["version"], f["script"]))
        c["label"] = f"{c['sig']} [{'/'.join(c['versions'])}]"
    return out


def classify_rerecord(first_sig, second):
    """Re-recording separates real divergences from real-client variance.
    second: the re-recorded tape's signature, "PASS", or None (re-record failed / not run)."""
    if second is None:
        return "unconfirmed"
    if second == "PASS":
        return "flaky"
    return "real" if second == first_sig else "flaky"


# ---------------------------------------------------------------------- minimisation
def fuzz_start_tick(tape_path):
    """The client tick at which the generated script's fuzz step started (the `note` step
    `fuzz-start` writes Note "script: fuzz-start"), from the tape. None if absent."""
    import sys
    from .paths import ROOT
    sys.path.insert(0, str(ROOT / "lab"))
    import tapetool  # noqa: E402
    tick = -1
    for _, tag, e in tapetool.records(open(tape_path, "rb").read()):
        if tag == "TickStart":
            tick = e["tick"]
        elif tag == "Note" and e["text"] == "script: fuzz-start":
            return tick + 1
    return None


def truncate_script(lines, keep_fuzz_ticks, slack=40):
    """The shortest-prefix candidate of a generated script: everything up to the fuzz step, the fuzz
    step cut to `keep_fuzz_ticks + slack` ticks, and nothing after it. The fuzzer's decisions depend
    only on seed, tick and screen, so the cut script replays the same play up to the divergence."""
    out, cut = [], False
    for line in lines:
        s = line.strip()
        if cut:
            break
        if s.startswith("{") and '"fuzz"' in s:
            step = json.loads(s)
            if "fuzz" in step:
                n = max(20, int(keep_fuzz_ticks) + slack)
                if n >= int(step["fuzz"].get("ticks", 600)):
                    return None  # nothing to gain
                step["fuzz"]["ticks"] = n
                out.append(json.dumps(step))
                out.append(json.dumps({"wait": 20}))
                cut = True
                continue
        out.append(line.rstrip("\n"))
    return out if cut else None
