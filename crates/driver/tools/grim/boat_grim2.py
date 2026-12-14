#!/usr/bin/env python3
"""Round three of the GrimAC comparison on one throwaway boat sandbox (deleted afterwards).

Phases (each optional): real client x RUNS per script; golem synced replays x RUNS (fresh server
per run, replay_compare.py); a two-bot course run with spaced course copies; a long course soak
on spaced copies and a pen-collision fuzz soak, in parallel. See boat_grim.py for the setup.

Old header follows.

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
ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--course-soak-bots", type=int, default=30)
ap.add_argument("--pen-bots", type=int, default=40)
ap.add_argument("--soak-minutes", type=float, default=40)
ap.add_argument("--phases", default="vanilla,golem,two,soak")
ap.add_argument("--farpen-runs", type=int, default=3)
ap.add_argument("--load-scripts", default="walk-jump-sprint-sneak,fuzz-01,fuzz-02")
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
phases = a.phases.split(",")


def fetch(box, name, paths):
    """Copy results home as soon as a phase ends (a later failure must not lose them)."""
    for attempt in range(3):
        try:
            # Server dirs hold links to the shared Paper libraries: leave those (and worlds) out.
            code, o = sh(box, f"cd /home/user && tar --exclude=cache --exclude=libraries --exclude=versions --exclude=plugins --exclude='world*' -czf {name}.tgz {paths} 2>/dev/null; ls -la {name}.tgz", 900)
            boat("scp", f"{box}:/home/user/{name}.tgz", str(out / f"{name}.tgz"), timeout=1800)
            with tarfile.open(out / f"{name}.tgz") as t:
                t.extractall(out, filter="data")
            log(f"fetched {name}")
            return True
        except Exception as e:
            log(f"fetching {name} failed ({e}); retrying")
            time.sleep(30)
    log(f"could not fetch {name}")
    return False

meta = {s: json.loads(next(l for l in open(ROOT / f"lab/scripts/corpus/{s}.jsonl") if l.strip() and not l.startswith(("#", "//")))).get("meta", {}) for s in scripts}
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
            log("no sandbox start available yet (daily limit); retrying in 2 min")
            time.sleep(120)
    box = next(i for i in re.findall(r'"(bx_[a-z0-9]+)"', o) if i != base["id"])
    log("sandbox", box)
    boat("extend", box, "--hours", "5")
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
        t.add(HERE / "farpen.jsonl", "lab/jobs/farpen.jsonl")
        if a.tapes_from:
            for tape in Path(a.tapes_from).glob("run*/*.tape"):
                t.add(tape, f"outA/{tape.parent.name}/{tape.name}")
        for f in (ROOT / "lab/worlds").glob("*.cmds"):
            t.add(f, f"g/lab/worlds/{f.name}")
        t.add(BIN, "g/target-driver/release/golem")
        for f in (ROOT / "crates/driver/tools").glob("*.py"):
            t.add(f, f"g/crates/driver/tools/{f.name}")
        t.add(HERE, "g/crates/driver/tools/grim", filter=lambda ti: None if "__pycache__" in ti.name else ti)
        for f in HERE.iterdir():
            if f.suffix in (".py", ".sh"):
                t.add(f, f"grim/{f.name}")
        for jar in ("grimac-bukkit-2.3.74.jar", "packetevents-spigot-2.14.0.jar"):
            t.add(PLUGINS / jar, f"grim/plugins/{jar}")
    tmp = out / "bundle.tgz"
    tmp.write_bytes(buf.getvalue())
    boat("scp", str(tmp), f"{box}:/home/user/bundle.tgz")
    tmp.unlink()
    code, o = sh(box, "cd /home/user && tar -xzf bundle.tgz && chmod +x lab/sandbox/*.sh grim/*.sh g/crates/driver/tools/grim/golemsync/build.sh && cp lab/sandbox/job.sh grim/job.sh "
                      "&& mkdir -p grimload && cp lab/sandbox/job.sh grimload/job.sh && cp grim/lib_load.sh grimload/lib.sh && nproc && free -g | head -2")
    log(o.strip())
    log("setup: Paper + Grim + GolemSync")
    bg(box, "setup", "GRIM=/home/user/grim bash /home/user/grim/setup.sh && JAVAC=/home/user/lab/jdk/bin/javac /home/user/g/crates/driver/tools/grim/golemsync/build.sh /home/user/grim/base /home/user/grim/golemsync.jar")
    code, o = sh(box, "ls -la /home/user/grim/golemsync.jar")
    if code != 0:
        raise SystemExit("GolemSync did not build")
    G = "cd /home/user/g/crates/driver/tools/grim && ulimit -n 65536 && GRIM=/home/user/grim"
    if "vanilla" in phases:
        log(f"real client: {len(scripts)} scripts x {a.runs}")
        cmds = " ; ".join(f"echo == run {k} {s}; GRIM=/home/user/grim bash /home/user/grim/job.sh 26.2 /home/user/lab/jobs/{s}.jsonl /home/user/outA/run{k} 25570 | tail -1"
                          for k in range(1, a.runs + 1) for s in scripts)
        bg(box, "vanilla", cmds)
        fetch(box, "vanilla", "outA vanilla.log")
    if "load" in phases:
        ls = [x for x in a.load_scripts.split(",") if x]
        log(f"real client on a busy server (40 golem bots fuzzing in pens): {ls} x {a.runs}")
        cmds = " ; ".join(f"echo == load run {k} {s}; LOAD_SPAWN_PEN=1 GRIM=/home/user/grim bash /home/user/grimload/job.sh 26.2 /home/user/lab/jobs/{s}.jsonl /home/user/outL/run{k} 25570 | tail -1"
                          for k in range(1, a.runs + 1) for s in ls)
        bg(box, "load", cmds)
        fetch(box, "load", "outL load-logs load.log")
    if "farpen" in phases:
        log(f"real client in a far pen with 3 bots, 37 bots in neighbouring pens, busy server, x {a.farpen_runs}")
        cmds = " ; ".join(f"echo == farpen run {k}; LOAD_REAL_PEN=1 GOLEM_TRACE_DIR=/home/user/fptrace/run{k} GOLEM_TRACE_BOTS='L*' GRIM=/home/user/grim "
                          f"bash /home/user/grimload/job.sh 26.2 /home/user/lab/jobs/farpen.jsonl /home/user/outF/run{k} 25570 | tail -1" for k in range(1, a.farpen_runs + 1))
        bg(box, "farpen", cmds)
        fetch(box, "farpen", "outF fptrace load-logs farpen.log")
    if "golem" in phases:
        log(f"golem synced replays: {len(scripts)} tapes x {a.runs}, fresh server each")
        cmds = " ; ".join(f"{G} python3 -u replay_compare.py --runs 1 --tapes " + ",".join(f"/home/user/outA/run{k}/{s}.tape" for s in scripts) + f" --out /home/user/compare/run{k}"
                          for k in range(1, a.runs + 1))
        bg(box, "compare", cmds)
        fetch(box, "compare", "compare compare.log")
    course = [s for s in scripts if meta[s].get("world") == "course"]
    tl = lambda ss: ",".join(f"/home/user/outA/run1/{s}.tape" for s in ss)
    if "two" in phases and course:
        log("two bots on two course copies, 15 min")
        bg(box, "soak_two", f"{G} python3 -u golem_soak.py --world course --bots 2 --course-copies 2 --sync --replay-fps fast --fuzz 0 --tapes {tl(course)} --minutes 15 --out /home/user/soak_two --port 25620")
        sh(box, "gzip -kf /home/user/soak_two/server/server.log", 300)
        fetch(box, "two", "soak_two/result.json soak_two/server/server.log.gz soak_two.log")
    if "soak" in phases:
        log(f"course soak ({a.course_soak_bots} bots on their own copies) and pen fuzz ({a.pen_bots} bots), {a.soak_minutes} min, in parallel")
        bg(box, "soak_long", f"( {G} python3 -u golem_soak.py --world course --bots {a.course_soak_bots} --course-copies {a.course_soak_bots} --sync --replay-fps fast --fuzz 0 --tapes {tl(course)} --minutes {a.soak_minutes} --out /home/user/soak_course --port 25630 --xmx 5G > /home/user/soak_course.log 2>&1 & "
                              f"{G} python3 -u golem_soak.py --world flat --bots {a.pen_bots} --pens {a.pen_bots // 4} --fuzz 1 --minutes {a.soak_minutes} --out /home/user/soak_pens --port 25600 --xmx 4G > /home/user/soak_pens.log 2>&1 & wait ); tail -3 /home/user/soak_course.log /home/user/soak_pens.log")
    if "soak" in phases:
        sh(box, "cd /home/user && for d in soak_course soak_pens; do [ -f $d/server/server.log ] && gzip -kf $d/server/server.log; done", 600)
        fetch(box, "soak", "soak_course/result.json soak_pens/result.json soak_course/server/server.log.gz soak_pens/server/server.log.gz soak_course.log soak_pens.log soak_long.log")
    log("results in", out)
finally:
    if box:
        subprocess.run(["boat", "delete", box, "--yes"], capture_output=True, timeout=120)
        left = [s["id"] for s in json.loads(boat("list", "--all", "--json"))["sandboxes"] if s["id"] == box]
        log(f"deleted {box}; still listed: {left}")
