"""Minimal Python client for `golem serve` (newline-delimited JSON). Stdlib only.

    g = Golem.launch()                       # starts `golem serve` on a private unix socket
    g.call("spawn", name="Alice", addr="127.0.0.1:25565", version="26.2")
    g.call("wait", bots="Alice", cond={"type": "spawned"})
    g.call("walk_to", bots="Alice", x=10.5, z=0.5, wait=True)
"""
import json, os, socket, subprocess, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
BIN = os.environ.get("GOLEM_BIN", str(ROOT / "target-driver" / "release" / "golem"))


class Golem:
    def __init__(self, sock, proc=None):
        self.s, self.proc, self.buf, self.n, self.events = sock, proc, b"", 0, []

    @classmethod
    def launch(cls, *args):
        path = os.path.join(tempfile.mkdtemp(prefix="golem-"), "ctl.sock")
        proc = subprocess.Popen([BIN, "serve", "--unix", path, *args])
        for _ in range(100):
            if os.path.exists(path):
                break
            time.sleep(0.05)
        s = socket.socket(socket.AF_UNIX)
        s.connect(path)
        return cls(s, proc)

    def _line(self, timeout):
        self.s.settimeout(timeout)
        while b"\n" not in self.buf:
            c = self.s.recv(1 << 16)
            if not c:
                raise RuntimeError("golem closed the connection")
            self.buf += c
        line, self.buf = self.buf.split(b"\n", 1)
        return json.loads(line)

    def call(self, op, timeout=120, **kw):
        """Send one request, return its response; events seen meanwhile go to self.events."""
        self.n += 1
        self.s.sendall((json.dumps({"id": self.n, "op": op, **kw}) + "\n").encode())
        while True:
            m = self._line(timeout)
            if m.get("id") == self.n:
                if not m.get("ok"):
                    raise RuntimeError(f"{op}: {m.get('error')}")
                return m.get("bots", m.get("result"))
            self.events.append(m)

    def one(self, op, bot, **kw):
        """A request for one bot; returns that bot's result."""
        r = self.call(op, bots=bot, **kw)[bot]
        if isinstance(r, dict) and "error" in r:
            raise RuntimeError(f"{op} {bot}: {r['error']}")
        return r

    def close(self):
        self.s.close()
        if self.proc:
            self.proc.terminate()
            self.proc.wait(timeout=10)
