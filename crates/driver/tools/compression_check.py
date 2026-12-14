#!/usr/bin/env python3
"""Is golem's zlib output byte-identical to the JDK's Deflater (vanilla's CompressionEncoder)?

    python3 crates/driver/tools/compression_check.py [tape ...]

Builds a sample set (synthetic payloads over many sizes and kinds of content, plus real packet
frames from tapes: every serverbound frame and a spread of clientbound ones), deflates it with
tools/DeflateRef.java on the JDK and with golem::net::Outbound, and compares byte for byte.
"""
import os, random, struct, subprocess, sys, shutil
from pathlib import Path
HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "lab"))
import tapetool as T

JAVA = os.environ.get("GOLEM_JAVA", str(Path.home() / "re-tools/jdk-25.0.5+8/bin/java"))
out = ROOT / "target-driver" / "compression"
out.mkdir(parents=True, exist_ok=True)
rnd = random.Random(20261110)
samples = []
sizes = [0, 1, 2, 16, 255, 256, 257, 300, 511, 512, 1000, 1024, 4095, 4096, 8191, 8192, 8193, 16384, 32767, 32768, 32769, 65535, 65536, 100000, 262144, 1 << 20, 2097151]
for n in sizes:
    samples.append(bytes(n))                                                   # zeros
    samples.append(rnd.randbytes(n))                                           # incompressible
    samples.append(bytes(rnd.choice(b"abcdefgh ") for _ in range(n)))          # small alphabet
    samples.append((b"minecraft:stone[facing=north,waterlogged=false]" * (n // 40 + 1))[:n])  # repeats
    samples.append(bytes((i * 7 + (i >> 8)) & 0xFF for i in range(n)))         # ramps
    w = [rnd.randbytes(rnd.randint(3, 12)) for _ in range(50)]                 # dictionary-like
    b = b"".join(rnd.choice(w) for _ in range(n // 6 + 1))[:n]
    samples.append(b)
for _ in range(300):                                                           # random sizes, mixed content
    n = rnd.randint(256, 20000)
    parts = []
    while sum(map(len, parts)) < n:
        k = rnd.randint(1, 400)
        parts.append(rnd.choice([bytes(k), rnd.randbytes(k), bytes([rnd.randrange(256)]) * k, struct.pack(">d", rnd.random()) * (k // 8 + 1)]))
    samples.append(b"".join(parts)[:n])
n_syn = len(samples)
tapes = sys.argv[1:] or sorted(str(p) for p in (ROOT / "lab" / "tapes" / "26.2").glob("*.tape"))[:6]
n_sb = n_cb = 0
for tp in tapes:
    k = 0
    for _, tag, e in T.records(Path(tp).read_bytes()):
        if tag == "PacketOut":
            samples.append(bytes(e["frame"])); n_sb += 1
        elif tag == "PacketIn" and len(e["frame"]) >= 256:
            k += 1
            if k % 7 == 0:
                samples.append(bytes(e["frame"])); n_cb += 1
with open(out / "samples.bin", "wb") as f:
    f.write(struct.pack(">I", len(samples)))
    for s in samples:
        f.write(struct.pack(">I", len(s))); f.write(s)
print(f"{len(samples)} samples: {n_syn} synthetic, {n_sb} serverbound frames, {n_cb} clientbound frames from {len(tapes)} tapes; {sum(map(len, samples))} bytes")
heavy = [shutil.which("heavy") or str(Path.home() / ".local/bin/heavy")]
heavy = heavy if os.path.exists(heavy[0]) else []
subprocess.run(heavy + [JAVA, str(HERE / "DeflateRef.java"), str(out / "samples.bin"), str(out / "java.bin")], check=True)
env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target-driver"), PATH=str(Path.home() / ".cargo/bin") + ":" + os.environ["PATH"])
r = subprocess.run(heavy + ["cargo", "run", "-q", "--release", "-p", "golem", "--example", "deflate_compare", "--", str(out / "samples.bin"), str(out / "java.bin")], cwd=ROOT, env=env)
sys.exit(r.returncode)
