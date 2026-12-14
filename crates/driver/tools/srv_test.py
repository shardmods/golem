#!/usr/bin/env python3
"""SRV redirects and the handshake host/port, against a local DNS stub. No Minecraft server: a fake
listener records each connection's handshake packet.

    python3 crates/driver/tools/srv_test.py

Expected (vanilla: ServerAddress, ServerNameResolver, ServerRedirectHandler, ConnectScreen):
* "mc.golem.test" (no port = 25565): SRV _minecraft._tcp.mc.golem.test -> "0 5 P localhost." ->
  connect to 127.0.0.1:P (IPv4 preferred), handshake host "localhost." (JNDI's trailing dot), port P
* "mc.golem.test:25565": the same (the port is 25565)
* "localhost:P" / "127.0.0.1:P": no SRV lookup; host "localhost" (127.0.0.1 via reverse DNS)
* two SRV records: the first in the answer wins (no priority/weight ordering)
* no SRV record and an unresolvable name: "unknown host"
* an SRV target that does not resolve: "unknown host", even though the original name had a record
"""
import json, socket, struct, sys, threading, time
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from golemctl import Golem


def read_name(msg, pos):
    labels = []
    while msg[pos]:
        n = msg[pos]
        labels.append(msg[pos + 1:pos + 1 + n].decode())
        pos += 1 + n
    return ".".join(labels), pos + 1


def enc_name(name):
    return b"".join(bytes([len(l)]) + l.encode() for l in name.rstrip(".").split(".")) + b"\0"


class DnsStub:
    def __init__(self, records):
        self.records, self.queries = records, []
        self.s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.s.bind(("127.0.0.1", 0))
        self.port = self.s.getsockname()[1]
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            q, addr = self.s.recvfrom(4096)
            name, pos = read_name(q, 12)
            qtype = struct.unpack(">H", q[pos:pos + 2])[0]
            self.queries.append((name, qtype))
            answers = self.records.get(name.lower(), []) if qtype == 33 else []
            rcode = 0 if name.lower() in self.records else 3
            hdr = q[:2] + struct.pack(">HHHHH", 0x8180 | rcode, 1, len(answers), 0, 0)
            body = q[12:pos + 4]
            for prio, weight, port, target in answers:
                rdata = struct.pack(">HHH", prio, weight, port) + enc_name(target)
                body += b"\xc0\x0c" + struct.pack(">HHIH", 33, 1, 60, len(rdata)) + rdata
            self.s.sendto(hdr + body, addr)


class FakeServer:
    """Accepts connections and decodes the handshake (intention) packet of each."""

    def __init__(self):
        self.s = socket.socket()
        self.s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.s.bind(("127.0.0.1", 0))
        self.s.listen(16)
        self.port = self.s.getsockname()[1]
        self.handshakes = []
        threading.Thread(target=self.run, daemon=True).start()

    @staticmethod
    def varint(b, pos):
        v = shift = 0
        while True:
            x = b[pos]
            pos += 1
            v |= (x & 0x7f) << shift
            shift += 7
            if not x & 0x80:
                return v, pos

    def run(self):
        while True:
            c, _ = self.s.accept()
            c.settimeout(5)
            data = b""
            try:
                while len(data) < 600:
                    chunk = c.recv(4096)
                    if not chunk:
                        break
                    data += chunk
                    try:
                        n, p = self.varint(data, 0)
                        if len(data) >= p + n:
                            break
                    except IndexError:
                        pass
            except OSError:
                pass
            c.close()
            n, p = self.varint(data, 0)
            pid, p = self.varint(data, p)
            proto, p = self.varint(data, p)
            hl, p = self.varint(data, p)
            host = data[p:p + hl].decode()
            p += hl
            port = struct.unpack(">H", data[p:p + 2])[0]
            self.handshakes.append({"host": host, "port": port})


def main():
    srv = FakeServer()
    other = FakeServer()
    P = srv.port
    dns = DnsStub({
        "_minecraft._tcp.mc.golem.test": [(0, 5, P, "localhost.")],
        "_minecraft._tcp.two.golem.test": [(10, 0, P, "localhost."), (0, 0, other.port, "localhost.")],
        "_minecraft._tcp.dead.golem.test": [(0, 0, P, "nowhere.invalid.")],
    })
    g = Golem.launch("--shards", "1", "--dns", f"127.0.0.1:{dns.port}", "--no-blocklist")
    ok = True

    def check(name, cond, detail=""):
        nonlocal ok
        ok &= bool(cond)
        print(f"  [{'ok' if cond else 'FAIL'}] {name} {detail}", flush=True)

    def connect(bot, addr, server):
        n0 = len(server.handshakes)
        try:
            g.call("spawn", name=bot, addr=addr, version="26.2", fps=60)
        except RuntimeError as e:
            return str(e)
        for _ in range(100):
            if len(server.handshakes) > n0:
                return server.handshakes[-1]
            time.sleep(0.05)
        return None

    try:
        h = connect("A", "mc.golem.test", srv)
        check("SRV redirect: host and port from the record, JNDI's trailing dot", h == {"host": "localhost.", "port": P}, json.dumps(h))
        check("SRV queried for the ASCII host", ("_minecraft._tcp.mc.golem.test", 33) in dns.queries)
        h = connect("B", "mc.golem.test:25565", srv)
        check("explicit :25565 also redirects", h == {"host": "localhost.", "port": P}, json.dumps(h))
        nq = len(dns.queries)
        h = connect("C", f"localhost:{P}", srv)
        check("other port: no SRV lookup, host as typed", h == {"host": "localhost", "port": P} and len(dns.queries) == nq, json.dumps(h))
        h = connect("D", f"127.0.0.1:{P}", srv)
        check("IP literal: reverse DNS name", h == {"host": "localhost", "port": P}, json.dumps(h))
        h = connect("E", "two.golem.test", srv)
        check("two records: the first in the answer wins", h == {"host": "localhost.", "port": P} and not other.handshakes, json.dumps(h))
        h = connect("F", "nosrv.golem.test", srv)
        check("no record, no address: unknown host", isinstance(h, str) and "unknown host" in h, json.dumps(h))
        h = connect("G", "dead.golem.test", srv)
        check("record whose target does not resolve: unknown host", isinstance(h, str) and "unknown host" in h, json.dumps(h))
    finally:
        g.close()
    print("PASS" if ok else "FAIL")
    sys.exit(0 if ok else 1)


if __name__ == "__main__":
    main()
