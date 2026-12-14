#!/usr/bin/env python3
"""Regenerate crates/driver/tests/data/address_golden.tsv with tools/AddressRef.java on JDK 25,
Guava from the 26.2 server libraries and patchy 2.2.10 (downloaded from Mojang's library server,
the jar the 26.2 client loads)."""
import os, subprocess, urllib.request
from pathlib import Path
HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
JAVA = os.environ.get("GOLEM_JAVA", str(Path.home() / "re-tools/jdk-25.0.5+8/bin/java"))
work = ROOT / "target-driver" / "address"
work.mkdir(parents=True, exist_ok=True)
patchy = work / "patchy-2.2.10.jar"
if not patchy.exists():
    urllib.request.urlretrieve("https://libraries.minecraft.net/com/mojang/patchy/2.2.10/patchy-2.2.10.jar", patchy)
guava = next((ROOT / "ref/gen/26.2/libraries/com/google/guava/guava").glob("*/guava-*.jar"))
addrs = ["mc.example.com", "mc.example.com:25570", "MC.Example.COM:1", "127.0.0.1", "127.0.0.1:25565", "localhost:0", "host:", "host:+5", "host:-1",
         "host:65535", "host:65536", "host:99999999999", "host: 5", "host:5 ", ":25565", "", " ", "[::1]", "[::1]:25570", "[::1]:", "[::1]x", "[abc]", "[a:b]:7",
         "::1", "fe80::1:25565", "a..b", ".a", "a.", "a.b.", "a.b..", "münchen.de", "bücher.example:25570", "xn--mnchen-3ya.de", "xn--abc", "Ⅻ.example",
         "a" * 63 + ".com", "a" * 64 + ".com", "x。y", "ß.de", "_minecraft._tcp.x", "host:0x10", "host:٣", "[::1]:٣", "under_score.net", "with space"]
blocks = [("mc.bad.com", "mc.bad.com"), ("mc.bad.com", "MC.BAD.COM."), ("*.bad.com", "a.b.bad.com"), ("*.bad.com", "bad.com"), ("bad.com", "a.bad.com"),
          ("*.bad.com", "_minecraft._tcp.x.bad.com"), ("10.0.*", "10.0.3.4"), ("10.0.3.4", "10.0.3.4"), ("10.*", "10.0.3.4"), ("*.0.3.4", "10.0.3.4"),
          ("10.0.3.*", "10.0.3.400"), ("good.com", "bad.com"), ("*.co", "x.co.uk"), ("*.uk", "x.co.uk")]
lines = [f"addr\t{a}" for a in addrs] + [f"block\t{p}\t{h}" for p, h in blocks]
out = subprocess.run(["heavy", JAVA, "-cp", f"{guava}:{patchy}", str(HERE / "AddressRef.java")], input="\n".join(lines) + "\n", capture_output=True, text=True, check=True).stdout
(ROOT / "crates/driver/tests/data/address_golden.tsv").write_text(out)
print(out)
