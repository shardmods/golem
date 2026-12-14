#!/usr/bin/env python3
"""Live end-to-end test: a vanilla server (offline mode), one golem bot, a 10 block walk, and
the server's own view of it.

    python3 crates/driver/tools/live_test.py [26.2 26.1.2 26.3] [--port 25641] [--keep]

Passes for a version when: the bot reaches play and is spawned; walks ~10 blocks with input events
only; the server's position for the player (`data get entity`, over RCON) equals the bot's own; and
the server log has no "moved wrongly", "moved too quickly", kick or decoder error for the bot.
"""
import re, sys, time, json
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mcserver import Server
from golemctl import Golem

BAD = re.compile(r"moved wrongly|moved too quickly|Kicked|kicked|lost connection|Disconnecting|DecoderException|exception|Invalid move|floating", re.I)


def server_pos(s, name):
    out = s.rcon(f"data get entity {name} Pos")
    m = re.search(r"\[(-?[\d.]+)d, (-?[\d.]+)d, (-?[\d.]+)d\]", out)
    return [float(x) for x in m.groups()] if m else None


def run(version, port):
    res = {"version": version, "steps": []}
    step = lambda name, ok, detail="": (res["steps"].append({"step": name, "ok": bool(ok), "detail": detail}), print(f"  [{'ok' if ok else 'FAIL'}] {name} {detail}", flush=True))
    with Server(version, port=port, level_type="flat") as s:
        g = Golem.launch("--shards", "1")
        try:
            g.call("subscribe", events=["lifecycle", "chat"])
            g.call("spawn", name="Walker", addr=f"127.0.0.1:{port}", version=version, fps=120, view_distance=8, seed=7)
            w = g.one("wait", "Walker", cond={"type": "spawned"}, timeout_ms=30000)
            st = g.one("state", "Walker")
            step("login and spawn", w.get("met"), json.dumps({k: st[k] for k in ("phase", "spawned", "pos", "chunks")}) + ("" if w.get("met") else " " + json.dumps(w)))
            if not w.get("met"):
                return res
            g.one("wait", "Walker", cond={"type": "ticks", "n": 40})
            g.one("wait", "Walker", cond={"type": "on_ground"}, timeout_ms=10000)
            p0 = g.one("state", "Walker")["pos"]
            sp0 = server_pos(s, "Walker")
            step("server knows the player", sp0 is not None and max(abs(a - b) for a, b in zip(p0, sp0)) < 1e-6, f"bot {p0} server {sp0}")
            # Walk 10 blocks diagonally-ish: needs a real turn first.
            tx, tz = p0[0] + 8.0, p0[2] + 6.0
            r = g.one("walk_to", "Walker", x=tx, z=tz, wait=True, timeout_ms=30000)
            p1 = r.get("state", {}).get("pos", p0)
            dist = ((p1[0] - p0[0]) ** 2 + (p1[2] - p0[2]) ** 2) ** 0.5
            err = ((p1[0] - tx) ** 2 + (p1[2] - tz) ** 2) ** 0.5
            step("walk 10 blocks", r.get("ok") and dist > 9.5 and err < 0.4, f"moved {dist:.2f}, {err:.2f} from target, yaw {r.get('state', {}).get('yaw')} {r.get('detail', '')}")
            # Sprint-jump back, then sneak: more of the movement code.
            g.one("act", "Walker", actions=[{"do": "look_at", "x": p0[0], "y": p0[1] + 1.62, "z": p0[2]}, {"do": "hold", "keys": ["key.forward", "key.sprint", "key.jump"], "ticks": 30},
                                              {"do": "hold", "keys": ["key.sneak", "key.back"], "ticks": 15}, {"do": "wait_ticks", "ticks": 15}], wait=True, timeout_ms=30000)
            g.one("wait", "Walker", cond={"type": "on_ground"}, timeout_ms=5000)
            g.one("wait", "Walker", cond={"type": "ticks", "n": 5})
            p2 = g.one("state", "Walker")["pos"]
            sp2 = server_pos(s, "Walker")
            step("server agrees on the final position", sp2 is not None and max(abs(a - b) for a, b in zip(p2, sp2)) < 1e-6, f"bot {p2} server {sp2}")
            # Chat round trip.
            seq = g.one("state", "Walker")["chat_seq"]
            g.one("chat", "Walker", text="hello from golem")
            c = g.one("wait", "Walker", cond={"type": "chat", "contains": "hello from golem", "after": seq}, timeout_ms=5000)
            step("chat echoed by the server", c.get("met"))
            st = g.one("state", "Walker")
            step("still connected", st["phase"] == "online", f"tick {st['tick']}")
            time.sleep(0.5)
            log = s.log()
            bad = [l for l in log.splitlines() if BAD.search(l)]
            step("server log clean", not bad, "; ".join(bad[:4]))
            step("server saw the chat", "hello from golem" in log)
            g.call("disconnect", bots="Walker")
        finally:
            g.close()
        time.sleep(0.5)
        res["log_tail"] = s.log().splitlines()[-6:]
    res["ok"] = all(x["ok"] for x in res["steps"])
    return res


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    port = int(sys.argv[sys.argv.index("--port") + 1]) if "--port" in sys.argv else 25641
    if "--port" in sys.argv:
        args.remove(str(port))
    results = []
    for v in args or ["26.2", "26.1.2", "26.3"]:
        print(f"== {v}", flush=True)
        try:
            results.append(run(v, port))
        except Exception as e:
            print(f"  [FAIL] {type(e).__name__}: {e}")
            results.append({"version": v, "ok": False, "error": str(e)})
    print()
    for r in results:
        print(f"{r['version']}: {'PASS' if r.get('ok') else 'FAIL'}")
    sys.exit(0 if all(r.get("ok") for r in results) else 1)
