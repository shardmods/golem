"""A throwaway vanilla server for driver tests: offline mode, RCON, small heap. Stdlib only.

    with Server("26.2", port=25641, level_type="flat") as s:
        s.rcon("time set noon"); ...; s.log()

The server is started through the `heavy` job queue when that exists (this machine's rule for
java), and is always stopped on exit.
"""
import os, shutil, socket, struct, subprocess, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
JAVA = os.environ.get("GOLEM_JAVA", str(Path.home() / "re-tools/jdk-25.0.5+8/bin/java"))


class Rcon:
    def __init__(self, port, password):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=10)
        self.n = 0
        self._send(3, password)
        rid, _, _ = self._recv()
        if rid == -1:
            raise RuntimeError("rcon auth failed")

    def _send(self, kind, body):
        self.n += 1
        payload = struct.pack("<ii", self.n, kind) + body.encode() + b"\0\0"
        self.s.sendall(struct.pack("<i", len(payload)) + payload)

    def _recv(self):
        def rd(n):
            b = b""
            while len(b) < n:
                c = self.s.recv(n - len(b))
                if not c:
                    raise RuntimeError("rcon closed")
                b += c
            return b
        (ln,) = struct.unpack("<i", rd(4))
        d = rd(ln)
        rid, kind = struct.unpack("<ii", d[:8])
        return rid, kind, d[8:-2].decode(errors="replace")

    def cmd(self, text):
        self._send(2, text)
        return self._recv()[2]


class Server:
    def __init__(self, version, port=25641, level_type="flat", view_distance=8, xmx="1g", fresh=True, name=None, extra_props=None):
        self.version, self.port, self.rport = version, port, port + 1
        self.dir = ROOT / "target-driver" / "live" / (name or f"{version}-{level_type}")
        self.level_type, self.view_distance, self.xmx, self.fresh = level_type, view_distance, xmx, fresh
        self.extra = extra_props or {}
        self.proc = None
        self._rcon = None

    def __enter__(self):
        if self.fresh and self.dir.exists():
            shutil.rmtree(self.dir)
        self.dir.mkdir(parents=True, exist_ok=True)
        (self.dir / "eula.txt").write_text("eula=true\n")
        props = {
            "online-mode": "false", "server-port": self.port, "server-ip": "127.0.0.1", "enable-rcon": "true", "rcon.port": self.rport,
            "rcon.password": "golem", "level-type": "minecraft\\:" + ("flat" if self.level_type == "flat" else "normal"), "level-seed": "20261110",
            "view-distance": self.view_distance, "simulation-distance": min(self.view_distance, 6), "spawn-protection": 0, "max-players": 20000,
            "pause-when-empty-seconds": -1, "generate-structures": "false", "sync-chunk-writes": "false", "difficulty": "peaceful",
            "network-compression-threshold": 256, "broadcast-rcon-to-ops": "false", "max-tick-time": -1, "enforce-secure-profile": "false",
            "player-idle-timeout": 0, "allow-flight": "true", "white-list": "false",  # 26.3 defaults it to true

        }
        props.update(self.extra)
        (self.dir / "server.properties").write_text("".join(f"{k}={v}\n" for k, v in props.items()))
        jar = ROOT / "ref" / "jars" / f"{self.version}-server.jar"
        cmd = [JAVA, f"-Xmx{self.xmx}", "-Xms256m", "-XX:+UseSerialGC" if self.xmx.endswith("m") else "-XX:+UseG1GC", "-jar", str(jar), "nogui"]
        heavy = shutil.which("heavy") or str(Path.home() / ".local/bin/heavy")
        if os.path.exists(heavy):
            cmd = [heavy] + cmd
        self.out = open(self.dir / "server.out", "w")
        self.proc = subprocess.Popen(cmd, cwd=self.dir, stdout=self.out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, start_new_session=True)
        deadline = time.time() + 600
        while time.time() < deadline:
            if self.proc.poll() is not None:
                raise RuntimeError("server exited:\n" + self.log()[-2000:])
            if "RCON running" in self.log() and "Done (" in self.log():
                break
            time.sleep(0.5)
        else:
            self.__exit__(None, None, None)
            raise RuntimeError("server did not start:\n" + self.log()[-2000:])
        return self

    def log(self):
        p = self.dir / "logs" / "latest.log"
        return p.read_text(errors="replace") if p.exists() else (self.dir / "server.out").read_text(errors="replace")

    def rcon(self, text):
        if self._rcon is None:
            self._rcon = Rcon(self.rport, "golem")
        return self._rcon.cmd(text)

    def pid(self):
        """Pid of the java process (the heavy wrapper's child)."""
        out = subprocess.run(["pgrep", "-f", f"{self.version}-server.jar nogui"], capture_output=True, text=True).stdout.split()
        me = str(self.dir)
        for p in out:
            try:
                if os.readlink(f"/proc/{p}/cwd") == me and "java" in os.readlink(f"/proc/{p}/exe"):
                    return int(p)
            except OSError:
                pass
        return None

    def __exit__(self, *exc):
        try:
            self.rcon("stop")
        except Exception:
            pass
        try:
            self.proc.wait(timeout=60)
        except Exception:
            try:
                os.killpg(self.proc.pid, 9)
            except OSError:
                pass
        self.out.close()
        return False
