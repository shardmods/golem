#!/usr/bin/env python3
"""Online-mode login self-test: a real vanilla server with online-mode=true (local, 1 GB, stopped
afterwards) and golem's login state machine (crates/client/examples/online_selftest.rs), twice:
the driver reports a failed session join ("fail"), and pretends it succeeded ("ok", so the key
exchange and AES/CFB8 are exercised until the server rejects the unjoined session).

    python3 crates/client/tools/online_selftest.py [26.2 26.1.2 26.3]

No Mojang account is used: a real online-mode login has NOT been exercised by this test.
"""
import os, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "crates" / "driver" / "tools"))
from mcserver import Server  # noqa: E402

TARGET = os.environ.get("CARGO_TARGET_DIR", str(ROOT / "target-chat"))
EXE = Path(TARGET) / "release" / "examples" / "online_selftest"
PORT = 25671


def main():
    versions = sys.argv[1:] or ["26.2"]
    if not EXE.exists():
        sys.exit(f"build it first: CARGO_TARGET_DIR={TARGET} heavy cargo build --release -p golem-client --example online_selftest")
    failed = 0
    for v in versions:
        with Server(v, port=PORT, name=f"online-selftest-{v}", extra_props={"online-mode": "true"}) as s:
            for mode in ("fail", "ok"):
                r = subprocess.run([str(EXE), str(PORT), mode, v], capture_output=True, text=True, timeout=120)
                result = [l for l in r.stdout.splitlines() if l.startswith("RESULT")]
                print(f"{v} {mode}: {result[-1] if result else r.stdout[-400:] + r.stderr[-400:]}")
                failed += r.returncode != 0
            tail = [l for l in s.log().splitlines() if "golem" in l or "authenticat" in l.lower() or "verify" in l.lower()]
            print("  server log:", *tail[-4:], sep="\n    ")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
