#!/usr/bin/env python3
"""GrimAC comparison on one throwaway boat sandbox (deleted afterwards, whatever happens).

    python3 crates/driver/tools/grim/boat_grim.py --out DIR [--scripts a,b,...] [--bots 40] [--minutes 40]
                                                   [--course-bots 2] [--course-minutes 15] [--skip-vanilla]

1. Fork golem-lab-base (JDK, vanilla 26.2 client and server, lab worlds); upload the recorder,
   lab/sandbox, the scripts, golem, these tools, and GrimAC + packetevents (copied read-only from
   ~/armorstands/harness/cache/prod-na/plugins). setup.sh fetches Paper 26.2 from the PaperMC API.
2. Vanilla baseline: each script recorded by the lab recorder with the real client against Paper +
   Grim (a copy of lab/sandbox/job.sh with lib.sh here: Paper instead of the vanilla server).
3. golem: golem_soak.py on a flat-world server (many bots: the flat tapes from step 2 replayed,
   plus random input fuzz) and on a course-world server (the course tapes replayed).
4. Everything is fetched into --out: tapes, server logs, soak results.
"""
import argparse, io, json, os, re, subprocess, sys, tarfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
PLUGINS = Path.home() / "armorstands/harness/cache/prod-na/plugins"
ap = argparse.ArgumentParser()
ap.add_argument("--out", required=True)
ap.add_argument("--scripts", default="walk-jump-sprint-sneak,obstacle-course,swim,elytra-flight,fuzz-01,fuzz-02,fuzz-03,fuzz-04,fuzz-05")
ap.add_argument("--bots", type=int, default=40)
ap.add_argument("--minutes", type=float, default=40)
ap.add_argument("--course-bots", type=int, default=2)
ap.add_argument("--course-minutes", type=float, default=15)
ap.add_argument("--type", default="large")
ap.add_argument("--skip-vanilla", action="store_true")
ap.add_argument("--tapes-from", default=None, help="a previous run's outA: upload its tapes instead of recording (implies --skip-vanilla)")
ap.add_argument("--start-wait", type=float, default=180, help="minutes to keep retrying when the account's sandbox starts are used up")
a = ap.parse_args()
out = Path(a.out).resolve()
out.mkdir(parents=True, exist_ok=True)
BIN = Path(os.environ.get("GOLEM_BIN", ROOT / "target-driver/release/golem"))
REC = ROOT / "recorder/build/golem-rec.jar"


def log(*m):
    print(time.strftime("%H:%M:%S"), *m, flush=True)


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
    """Run a long command detached (setsid: background jobs die with the exec session)."""
    inner = f"{{ {cmd} ; }} > /home/user/{name}.log 2>&1; echo $? > /home/user/{name}.done"
    sh(box, f"rm -f /home/user/{name}.done; setsid nohup bash -c {json.dumps(inner)} > /dev/null 2>&1 < /dev/null &", 30)
    seen = 0
    while True:
        time.sleep(30)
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


scripts = [s for s in a.scripts.split(",") if s]
meta = {s: json.loads(next(l for l in open(ROOT / f"lab/scripts/corpus/{s}.jsonl") if l.strip() and not l.startswith(("#", "//")))).get("meta", {}) for s in scripts}
base = next(s for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["name"] == "golem-lab-base")
box = None
try:
    # The account's daily start allowance is shared by every agent: wait for a free start.
    give_up = time.time() + a.start_wait * 60
    while True:
        try:
            o = boat("fork", base["id"], "--type", a.type, "--json", "--wait")
            break
        except RuntimeError as e:
            if "rate_limited" not in str(e) or time.time() > give_up:
                raise
            log("no sandbox start available yet (daily limit); retrying in 2 min")
            time.sleep(120)
    box = next(i for i in re.findall(r'"(bx_[a-z0-9]+)"', o) if i != base["id"])
    log("sandbox", box)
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
        for f in (ROOT / "lab/sandbox").iterdir():
            t.add(f, f"lab/sandbox/{f.name}")
        t.add(REC, "lab/recorder/golem-rec.jar")
        for s in scripts:
            t.add(ROOT / f"lab/scripts/corpus/{s}.jsonl", f"lab/jobs/{s}.jsonl")
        t.add(BIN, "g/target-driver/release/golem")
        if a.tapes_from:
            for f in Path(a.tapes_from).glob("*.tape"):
                t.add(f, f"outA/{f.name}")
        for f in (ROOT / "crates/driver/tools").glob("*.py"):
            t.add(f, f"g/crates/driver/tools/{f.name}")
        for f in HERE.iterdir():
            if f.suffix in (".py", ".sh"):
                t.add(f, f"g/crates/driver/tools/grim/{f.name}")
                t.add(f, f"grim/{f.name}")
        for jar in ("grimac-bukkit-2.3.74.jar", "packetevents-spigot-2.14.0.jar"):
            t.add(PLUGINS / jar, f"grim/plugins/{jar}")
    tmp = out / "bundle.tgz"
    tmp.write_bytes(buf.getvalue())
    boat("scp", str(tmp), f"{box}:/home/user/bundle.tgz")
    tmp.unlink()
    code, o = sh(box, "cd /home/user && tar -xzf bundle.tgz && chmod +x lab/sandbox/*.sh grim/*.sh && cp lab/sandbox/job.sh grim/job.sh && nproc && free -g | head -2")
    log(o.strip())
    log("setup: Paper + Grim")
    bg(box, "setup", "GRIM=/home/user/grim bash /home/user/grim/setup.sh")

    if not a.skip_vanilla and not a.tapes_from:
        log("vanilla client baseline:", ", ".join(scripts))
        cmds = " ; ".join(f"echo == {s}; GRIM=/home/user/grim bash /home/user/grim/job.sh 26.2 /home/user/lab/jobs/{s}.jsonl /home/user/outA 25570 | tail -1" for s in scripts)
        bg(box, "vanilla", cmds)

    flat = [s for s in scripts if meta[s].get("world", "flat") == "flat"]
    course = [s for s in scripts if meta[s].get("world") == "course"]
    tl = lambda ss: ",".join(f"/home/user/outA/{s}.tape" for s in ss)
    soak = "cd /home/user/g/crates/driver/tools/grim && ulimit -n 65536 && GRIM=/home/user/grim python3 -u golem_soak.py"
    log("golem smoke run: 4 bots, 2 min")
    bg(box, "soak_smoke", f"{soak} --world flat --bots 4 --minutes 2 --tapes {tl(flat)} --fuzz 0.5 --out /home/user/soak_smoke --port 25590")
    code, o = sh(box, "cat /home/user/soak_smoke/result.json", 30)
    if code != 0:
        raise SystemExit("the smoke run produced no result; not starting the long runs")
    log("smoke ok:", o.replace(chr(10), " ")[:300])
    log(f"golem soak, flat world: {a.bots} bots, {a.minutes} min, tapes {flat}")
    bg(box, "soak_flat", f"{soak} --world flat --bots {a.bots} --minutes {a.minutes} --tapes {tl(flat)} --fuzz 0.5 --out /home/user/soak_flat --port 25600")
    if course and a.course_bots:
        log(f"golem soak, course world: {a.course_bots} bots, {a.course_minutes} min, tapes {course}")
        bg(box, "soak_course", f"{soak} --world course --bots {a.course_bots} --minutes {a.course_minutes} --tapes {tl(course)} --fuzz 0 --out /home/user/soak_course --port 25610")

    log("fetching results")
    sh(box, "cd /home/user && for d in soak_flat soak_course; do [ -d $d ] && gzip -kf $d/server/server.log; done; "
            "tar -czf results.tgz outA soak_smoke/result.json soak_flat/result.json soak_course/result.json soak_flat/server/server.log.gz soak_course/server/server.log.gz *.log grim/grim-config.yml 2>/dev/null; ls -la results.tgz", 600)
    boat("scp", f"{box}:/home/user/results.tgz", str(out / "results.tgz"), timeout=1800)
    with tarfile.open(out / "results.tgz") as t:
        t.extractall(out, filter="data")
    log("results in", out)
finally:
    if box:
        subprocess.run(["boat", "delete", box, "--yes"], capture_output=True, timeout=120)
        left = [s["id"] for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["id"] == box]
        log(f"deleted {box}; still listed: {left}")
