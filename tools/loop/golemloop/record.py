"""Recording: boat sandboxes through lab/record (preferred), local through `heavy` as fallback.

Every sandbox the loop starts is named `golem-loop-<cycle>-<k>` (lab/record --name) and its id is
appended to state/sandboxes.txt the moment it is known (lab/record --ids-file). `sweep()` runs at
the start of every cycle and after every batch: it deletes sandboxes that carry the prefix or whose
id is in that file, and nothing else (never golem-lab-base, t3-builder, or anything not ours).
"""
import json
import os
import shutil
import signal
import subprocess
import time
from pathlib import Path

from .paths import HEAVY, ROOT, STATE

PREFIX = "golem-loop-"


def boat_json(*args, timeout=120):
    r = subprocess.run(["boat", *args, "--json"], capture_output=True, text=True, timeout=timeout)
    if r.returncode != 0:
        raise RuntimeError(f"boat {' '.join(args)} failed: {(r.stderr or r.stdout).strip()[-300:]}")
    return json.loads(r.stdout)


def account_limits():
    return boat_json("limits")


def our_ids():
    f = STATE / "sandboxes.txt"
    return set(f.read_text().split()) if f.exists() else set()


def sweep(log):
    """Deletes leftover sandboxes the loop created. Returns the ids deleted."""
    try:
        boxes = boat_json("list", "--all").get("sandboxes", [])
    except Exception as e:
        log(f"sweep: could not list sandboxes: {e}")
        return []
    mine = our_ids()
    gone = []
    for b in boxes:
        name, bid = b.get("name") or "", b.get("id")
        if name.startswith(PREFIX) or bid in mine:
            if name in ("golem-lab-base", "t3-builder"):
                continue  # belt and braces: never these
            r = subprocess.run(["boat", "delete", bid, "--yes"], capture_output=True, text=True, timeout=180)
            log(f"sweep: deleted leftover sandbox {bid} ({name})" if r.returncode == 0 else f"sweep: delete {bid} failed: {r.stderr.strip()[-200:]}")
            gone.append(bid)
    return gone


def record_boat(scripts, versions, out, n, cycle, deadline, log, machine_type="default"):
    """Runs lab/record once over all (script, version) jobs. Returns {(version, name): job result}."""
    out.mkdir(parents=True, exist_ok=True)
    cmd = ["python3", str(ROOT / "lab" / "record"), "-v", ",".join(versions), "-o", str(out), "-n", str(n),
           "--type", machine_type, "--name", f"{PREFIX}{cycle}", "--ids-file", str(STATE / "sandboxes.txt"), *map(str, scripts)]
    log(f"record: {len(scripts)} scripts x {len(versions)} versions on {n} sandboxes")
    logf = open(out / "record.log", "a")
    # its own process group, so a timeout can stop it with SIGTERM and it still deletes its sandboxes
    p = subprocess.Popen(cmd, stdout=logf, stderr=subprocess.STDOUT, cwd=ROOT, start_new_session=True)
    try:
        while p.poll() is None:
            if time.time() > deadline:
                log("record: cycle wall time reached, stopping lab/record")
                os.killpg(p.pid, signal.SIGTERM)
                try:
                    p.wait(timeout=600)
                except subprocess.TimeoutExpired:
                    os.killpg(p.pid, signal.SIGKILL)
                break
            time.sleep(5)
    finally:
        if p.poll() is None:
            os.killpg(p.pid, signal.SIGTERM)
            p.wait(timeout=600)
        logf.close()
        sweep(log)
    return read_batch(out, versions)


def read_batch(out, versions):
    res = {}
    f = out / "last-batch.json"
    if f.exists():
        for r in json.loads(f.read_text()):
            res[(r.get("version") or versions[0], r["name"])] = r
    return res


# ---------------------------------------------------------------------- local fallback
def local_available(local_lab):
    lab = Path(os.path.expanduser(local_lab))
    return (lab / "jdk" / "bin" / "java").exists() and (lab / "versions").exists() and (lab / "worlds").exists()


def record_local(scripts, versions, out, local_lab, deadline, log):
    """One job at a time through `heavy`, with lab/sandbox/job.sh and a local lab install."""
    lab = Path(os.path.expanduser(local_lab))
    agent = ROOT / "recorder" / "build" / "golem-rec.jar"
    res = {}
    for v in versions:
        (out / v).mkdir(parents=True, exist_ok=True)
        for s in scripts:
            if time.time() > deadline:
                log("record-local: cycle wall time reached")
                return res
            job = out / "_local" / f"{v}-{s.stem}"
            job.mkdir(parents=True, exist_ok=True)
            env = dict(os.environ, LAB=str(lab), AGENT=str(agent))
            # world templates come from the local install (lab/sandbox/mkworld.sh), scripts from this checkout
            r = subprocess.run([HEAVY, str(ROOT / "lab" / "sandbox" / "job.sh"), v, str(s), str(job), "25570"],
                               env=env, capture_output=True, text=True, timeout=max(60, deadline - time.time()))
            info = {}
            jj = job / f"{s.stem}.job.json"
            if jj.exists():
                info = json.loads(jj.read_text())
            info.setdefault("status", "ok" if r.returncode == 0 else "error")
            info.update(name=s.stem, version=v)
            tape = job / f"{s.stem}.tape"
            if tape.exists():
                shutil.copyfile(tape, out / v / f"{s.stem}.tape")
                shutil.copyfile(s, out / v / f"{s.stem}.jsonl")
            res[(v, s.stem)] = info
            log(f"record-local: {v} {s.stem}: {info['status']}")
    return res
