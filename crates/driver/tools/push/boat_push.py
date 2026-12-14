#!/usr/bin/env python3
"""Record the REAL client while golem bots push it, on one throwaway boat sandbox (deleted after).

    python3 crates/driver/tools/push/boat_push.py --out DIR [--versions 26.2,26.1.2,26.3] [--scenarios flat,water,ice,ledge]

Each job is the lab recorder (vanilla server, unmodified client, lab/sandbox/job.sh) with
lib.sh here starting pusher.py once the server is up. Tapes and logs land in DIR/<version>/.
Then: golem-verify DIR/<version>/push-*.tape (the real client's packets must be reproduced).
"""
import argparse, io, json, os, re, subprocess, sys, tarfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
ap = argparse.ArgumentParser()
ap.add_argument("--out", required=True)
ap.add_argument("--versions", default="26.2,26.1.2,26.3")
ap.add_argument("--scenarios", default="flat,water,ice,ledge")
ap.add_argument("--type", default="default")
ap.add_argument("--start-wait", type=float, default=180)
a = ap.parse_args()
out = Path(a.out).resolve()
out.mkdir(parents=True, exist_ok=True)
BIN = Path(os.environ.get("GOLEM_BIN", ROOT / "target-driver/release/golem"))
REC = ROOT / "recorder/build/golem-rec.jar"
log = lambda *m: print(time.strftime("%H:%M:%S"), *m, flush=True)


def boat(*args, timeout=900):
    r = subprocess.run(["boat", *args], capture_output=True, text=True, timeout=timeout)
    if r.returncode != 0:
        raise RuntimeError(f"boat {' '.join(args[:2])}: {(r.stderr or r.stdout)[-400:]}")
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


def bg(box, name, cmd):
    inner = f"{{ {cmd} ; }} > /home/user/{name}.log 2>&1; echo $? > /home/user/{name}.done"
    sh(box, f"rm -f /home/user/{name}.done; setsid nohup bash -c {json.dumps(inner)} > /dev/null 2>&1 < /dev/null &", 30)
    seen = 0
    while True:
        time.sleep(20)
        try:
            code, o = sh(box, f"cat /home/user/{name}.log; echo; cat /home/user/{name}.done 2>/dev/null && echo __DONE__", 60)
        except Exception as e:
            log("poll failed:", e)
            continue
        lines = [l for l in o.splitlines() if l != "__DONE__"]
        for l in lines[seen:]:
            if l.strip():
                print("   ", l[:300], flush=True)
        seen = len(lines)
        if "__DONE__" in o:
            return


versions = a.versions.split(",")
scen = a.scenarios.split(",")
base = next(s for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["name"] == "golem-lab-base")
box = None
try:
    give_up = time.time() + a.start_wait * 60
    while True:
        try:
            o = boat("fork", base["id"], "--type", a.type, "--json", "--wait")
            break
        except RuntimeError as e:
            if "rate_limited" not in str(e) or time.time() > give_up:
                raise
            log("no sandbox start available yet; retrying in 2 min")
            time.sleep(120)
    box = next(i for i in re.findall(r'"(bx_[a-z0-9]+)"', o) if i != base["id"])
    log("sandbox", box)
    boat("extend", box, "--hours", "3")
    for _ in range(100):
        try:
            if sh(box, "echo ready", 20)[1].strip().endswith("ready"):
                break
        except Exception:
            pass
        time.sleep(3)
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as t:
        for f in (ROOT / "lab/sandbox").iterdir():
            t.add(f, f"lab/sandbox/{f.name}")
        t.add(REC, "lab/recorder/golem-rec.jar")
        for s in scen:
            t.add(HERE / f"push-{s}.jsonl", f"lab/jobs/push-{s}.jsonl")
        t.add(BIN, "g/target-driver/release/golem")
        for f in (ROOT / "crates/driver/tools").glob("*.py"):
            t.add(f, f"g/crates/driver/tools/{f.name}")
        for f in HERE.iterdir():
            if f.suffix in (".py", ".sh"):
                t.add(f, f"g/crates/driver/tools/push/{f.name}")
    tmp = out / "bundle.tgz"
    tmp.write_bytes(buf.getvalue())
    boat("scp", str(tmp), f"{box}:/home/user/bundle.tgz")
    tmp.unlink()
    code, o = sh(box, "cd /home/user && tar -xzf bundle.tgz && chmod +x lab/sandbox/*.sh && mkdir -p push && cp lab/sandbox/job.sh push/job.sh && cp g/crates/driver/tools/push/lib.sh push/lib.sh && ls lab/worlds")
    log(o.strip())
    jobs = " ; ".join(f"echo == {v} {s}; PUSH_SCENARIO={s} bash /home/user/push/job.sh {v} /home/user/lab/jobs/push-{s}.jsonl /home/user/outP/{v} 25570 | tail -1"
                      for v in versions for s in scen)
    bg(box, "push", jobs)
    sh(box, "cd /home/user && tar -czf results.tgz outP push-logs push.log 2>/dev/null; ls -la results.tgz", 600)
    boat("scp", f"{box}:/home/user/results.tgz", str(out / "results.tgz"), timeout=1800)
    with tarfile.open(out / "results.tgz") as t:
        t.extractall(out, filter="data")
    log("results in", out)
finally:
    if box:
        subprocess.run(["boat", "delete", box, "--yes"], capture_output=True, timeout=120)
        left = [s["id"] for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["id"] == box]
        log(f"deleted {box}; still listed: {left}")
