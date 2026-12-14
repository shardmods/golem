#!/usr/bin/env python3
"""Run maxbots.py (or `--script other.py`) on a throwaway boat sandbox (forked from golem-lab-base: JDK + vanilla servers)
and delete the sandbox afterwards, whatever happens.

    python3 crates/driver/tools/boat_maxbots.py [--type large] [maxbots.py args...]

Uploads target-driver/release/golem (or $GOLEM_BIN) and this tools directory.
"""
import io, json, os, subprocess, sys, tarfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
BIN = Path(os.environ.get("GOLEM_BIN", ROOT / "target-driver" / "release" / "golem"))
REMOTE = "/home/user/g"

args = sys.argv[1:]
typ = "large"
if "--type" in args:
    i = args.index("--type")
    typ = args[i + 1]
    del args[i:i + 2]
# --script bench.py: run another tool from this directory instead (its own arguments follow).
script = "maxbots.py"
if "--script" in args:
    i = args.index("--script")
    script = args[i + 1]
    del args[i:i + 2]


def boat(*a, timeout=900):
    r = subprocess.run(["boat", *a], capture_output=True, text=True, timeout=timeout)
    if r.returncode != 0:
        raise RuntimeError(f"boat {' '.join(a[:2])}: {(r.stderr or r.stdout)[-400:]}")
    return r.stdout


def sh(box, cmd, timeout=300):
    r = subprocess.run(["boat", "exec", box, "--timeout", str(timeout), "--json", "--", "bash", "-c", cmd], capture_output=True, text=True, timeout=timeout + 60)
    # A long exec streams progress as several JSON lines; the result is the last one with an exit code.
    o = None
    for line in r.stdout.splitlines():
        line = line.strip()
        if line.startswith("{"):
            try:
                j = json.loads(line)
            except json.JSONDecodeError:
                continue
            if "exitCode" in j:
                o = j
    if o is None:
        raise RuntimeError(f"boat exec on {box}: no result in {r.stdout[-300:]!r} {r.stderr[-300:]!r}")
    return o.get("exitCode"), o.get("stdout", "") + o.get("stderr", "")


base = next(s for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["name"] == "golem-lab-base")
box = None
try:
    out = boat("fork", base["id"], "--type", typ, "--json", "--wait")
    import re
    box = next(i for i in re.findall(r'"(bx_[a-z0-9]+)"', out) if i != base["id"])
    print("sandbox", box, flush=True)
    # Sandboxes stop after an hour unless extended; the finally below always deletes it.
    boat("extend", box, "--hours", "4")
    for _ in range(100):
        try:
            if sh(box, "echo ready", 20)[1].strip().endswith("ready"):
                break
        except Exception:
            pass
        time.sleep(3)
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as t:
        t.add(BIN, "target-driver/release/golem")
        for f in HERE.glob("*.py"):
            t.add(f, f"crates/driver/tools/{f.name}")
    tmp = Path(os.environ.get("TMPDIR", "/tmp")) / f"{box}.tgz"
    tmp.write_bytes(buf.getvalue())
    boat("scp", str(tmp), f"{box}:/home/user/g.tgz")
    tmp.unlink()
    code, o = sh(box, f"mkdir -p {REMOTE}/ref/jars && cd {REMOTE} && tar -xzf /home/user/g.tgz && "
                      f"for v in 26.1.2 26.2 26.3; do ln -sf /home/user/lab/versions/$v/server.jar ref/jars/$v-server.jar; done && "
                      f"nproc && free -g | head -2 && ls /home/user/lab/jdk/bin/java && python3 --version")
    print(o, flush=True)
    if code != 0:
        raise SystemExit("setup failed")
    q = " ".join(json.dumps(x) for x in args)
    # setsid: a plain background job dies with the `boat exec` session.
    inner = f"ulimit -n 65536; GOLEM_JAVA=/home/user/lab/jdk/bin/java python3 -u crates/driver/tools/{script} {q} > maxbots.out 2>&1; touch maxbots.done"
    sh(box, f"cd {REMOTE} && setsid nohup bash -c {json.dumps(inner)} > /dev/null 2>&1 < /dev/null &", 30)
    seen = 0
    while True:
        time.sleep(20)
        code, o = sh(box, f"cat {REMOTE}/maxbots.out; test -e {REMOTE}/maxbots.done && echo __DONE__", 60)
        lines = o.splitlines()
        for l in lines[seen:]:
            if l != "__DONE__":
                print(l, flush=True)
        seen = len([l for l in lines if l != "__DONE__"])
        if "__DONE__" in lines:
            break
finally:
    if box:
        subprocess.run(["boat", "delete", box, "--yes"], capture_output=True, timeout=120)
        left = [s["id"] for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["id"] == box]
        print(f"deleted {box}; still listed: {left}", flush=True)
