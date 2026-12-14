#!/usr/bin/env python3
"""Live test of the client's driver requests (requests.rs) against real vanilla servers.

    python3 crates/driver/tools/requests_test.py [26.2 ...] [--port 25661]

1. Online-mode server, no account: the session join is refused ("Invalid session"), as for an
   offline launch, and the bot disconnects itself before sending the key packet.
2. Online-mode server, `lan: true`: a failed join is only logged, so the client sends the key
   packet and turns encryption on; the server then fails to verify the session and kicks us with
   an encrypted disconnect, which the bot must decrypt and decode to report.
3. Offline server with a required resource pack served from a local HTTP server: the bot downloads
   it (with vanilla's X-Minecraft-* headers), reports it loaded, and spawns.
4. `transfer` to the same server (accepts-transfers=true): the bot reconnects with the transfer
   intent and spawns again.
"""
import hashlib, http.server, io, json, re, sys, threading, time, zipfile
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from mcserver import Server
from golemctl import Golem


def wait_event(g, kind, bot, timeout=30):
    deadline = time.time() + timeout
    while time.time() < deadline:
        for e in g.events:
            if e.get("event") == kind and e.get("bot") == bot:
                g.events.remove(e)
                return e
        try:
            g.events.append(g._line(max(0.1, deadline - time.time())))
        except Exception:
            pass
    return None


def pack_bytes(version):
    fmt = {"26.1.2": 84, "26.2": 88, "26.3": 97}[version]
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w") as z:
        z.writestr("pack.mcmeta", json.dumps({"pack": {"description": "golem test", "min_format": fmt, "max_format": fmt}}))
    return b.getvalue()


def run(version, port):
    steps = []
    step = lambda name, ok, detail="": (steps.append(bool(ok)), print(f"  [{'ok' if ok else 'FAIL'}] {name} {detail}", flush=True))

    with Server(version, port=port, level_type="flat", name=f"req-online-{version}", extra_props={"online-mode": "true"}) as s:
        g = Golem.launch("--shards", "1")
        try:
            g.call("subscribe", events=["lifecycle"])
            g.call("spawn", name="NoAccount", addr=f"127.0.0.1:{port}", version=version, fps=60)
            e = wait_event(g, "disconnected", "NoAccount")
            step("online server, no account: join refused", e and "Invalid session" in e.get("reason", ""), json.dumps(e))
            g.call("spawn", name="LanBot", addr=f"127.0.0.1:{port}", version=version, fps=60, lan=True)
            e = wait_event(g, "disconnected", "LanBot", timeout=60)
            reason = (e or {}).get("reason", "")
            # The server's kick arrives encrypted: decoding its text proves the cipher is right.
            step("online server, lan: key sent, encrypted kick decoded", e and ("verify" in reason.lower() or "authentication" in reason.lower() or "multiplayer.disconnect" in reason), json.dumps(e))
            time.sleep(0.5)
            log = s.log()
            step("server saw the encrypted login", "LanBot" in log, "; ".join(l for l in log.splitlines() if "LanBot" in l)[:300])
        finally:
            g.close()

    pack = pack_bytes(version)
    sha = hashlib.sha1(pack).hexdigest()
    seen = []

    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            seen.append({k: v for k, v in self.headers.items()})
            self.send_response(200)
            self.send_header("Content-Type", "application/zip")
            self.send_header("Content-Length", str(len(pack)))
            self.end_headers()
            self.wfile.write(pack)

        def log_message(self, *a):
            pass

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{httpd.server_address[1]}/pack.zip"
    props = {"resource-pack": url.replace(":", "\\:"), "resource-pack-sha1": sha, "require-resource-pack": "true", "accepts-transfers": "true"}
    try:
        with Server(version, port=port, level_type="flat", name=f"req-pack-{version}", extra_props=props) as s:
            g = Golem.launch("--shards", "1")
            try:
                g.call("subscribe", events=["lifecycle"])
                g.call("spawn", name="Packer", addr=f"127.0.0.1:{port}", version=version, fps=60)
                w = g.one("wait", "Packer", cond={"type": "spawned"}, timeout_ms=30000)
                step("required pack: downloaded and spawned", w.get("met") and len(seen) == 1, json.dumps(w))
                h = seen[0] if seen else {}
                step("pack request headers", h.get("X-Minecraft-Username") == "Packer" and h.get("User-Agent") == f"Minecraft Java/{version}" and "X-Minecraft-Pack-Format" in h,
                     json.dumps({k: v for k, v in h.items() if k.startswith("X-") or k == "User-Agent"}))
                print("  " + s.rcon("transfer 127.0.0.1 %d Packer" % port))
                e = wait_event(g, "transferring", "Packer")
                step("transfer announced", e is not None, json.dumps(e))
                w = g.one("wait", "Packer", cond={"type": "spawned"}, timeout_ms=30000)
                st = g.one("state", "Packer")
                step("transferred and spawned again", w.get("met") and st["phase"] == "online", json.dumps({k: st[k] for k in ("phase", "spawned", "pos")}))
                step("pack not downloaded twice (cache)", len(seen) == 1, str(len(seen)))
                # The prompt left open for a controller: nothing happens until it is answered.
                g.call("spawn", name="Asker", addr=f"127.0.0.1:{port}", version=version, fps=60, accept_packs="ask")
                opened = False
                for _ in range(100):
                    if g.one("pack_prompt", "Asker").get("open"):
                        opened = True
                        break
                    time.sleep(0.1)
                step("pack prompt waits for an answer", opened and not g.one("state", "Asker")["spawned"])
                g.one("pack_prompt", "Asker", accept=True)
                w = g.one("wait", "Asker", cond={"type": "spawned"}, timeout_ms=30000)
                step("prompt answered yes: spawned", w.get("met"), json.dumps(w))
                time.sleep(1)
                log = s.log()
                bad = [l for l in log.splitlines() if re.search(r"moved wrongly|moved too quickly|DecoderException|exception", l, re.I)]
                step("server log clean", not bad, "; ".join(bad[:4]))
                print("  " + " | ".join(l[-110:] for l in log.splitlines() if "Packer" in l))
            finally:
                g.close()
    finally:
        httpd.shutdown()
    return all(steps)


if __name__ == "__main__":
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    port = int(sys.argv[sys.argv.index("--port") + 1]) if "--port" in sys.argv else 25661
    if "--port" in sys.argv:
        args.remove(str(port))
    res = {}
    for v in args or ["26.2"]:
        print(f"== {v}", flush=True)
        try:
            res[v] = run(v, port)
        except Exception as e:
            print(f"  [FAIL] {type(e).__name__}: {e}")
            res[v] = False
    for v, ok in res.items():
        print(f"{v}: {'PASS' if ok else 'FAIL'}")
    sys.exit(0 if all(res.values()) else 1)
