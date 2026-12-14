#!/usr/bin/env python3
"""golem's side of the flag-for-flag comparison (runs ON a sandbox prepared by setup.sh, with the
GolemSync plugin built into $GRIM/golemsync.jar).

    python3 replay_compare.py --tapes a.tape,b.tape --runs 3 --out DIR

For every tape and run: a fresh copy of the tape's world template, a fresh Paper + Grim +
GolemSync server, and one golem bot named like the recorded player (so console steps apply
unchanged) at 1 ms frames. The bot joins at the world spawn like the real client, the replay
starts synced (script tick 0 = the first tick after the plugin's marker) and the plugin runs the
console steps on their recorded ticks. Afterwards the server stops; Grim's flags and the server
teleports after the script start (minus the script's own) are written to DIR/result.json.
"""
import argparse, json, os, re, shutil, subprocess, sys, time
from collections import Counter
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from golemctl import Golem

ap = argparse.ArgumentParser()
ap.add_argument("--tapes", required=True)
ap.add_argument("--runs", type=int, default=3)
ap.add_argument("--out", default="compare")
ap.add_argument("--port", type=int, default=25640)
a = ap.parse_args()
LAB = Path(os.environ.get("LAB", "/home/user/lab"))
GRIM = Path(os.environ.get("GRIM", "/home/user/grim"))
JAVA = str(LAB / "jdk" / "bin" / "java")
out = Path(a.out)
out.mkdir(parents=True, exist_ok=True)
FLAG = re.compile(r"Grim\s*\S*\s+(\S+) failed (\S+?)(\*?) \(x([\d.]+)\)\s*(.*)$")
results = []


def world_of(tape):
    name = Path(tape).stem.split(".")[0]
    corpus = Path(os.environ.get("JOBS", "/home/user/lab/jobs"))
    for l in open(corpus / f"{name}.jsonl"):
        l = l.strip()
        if l and not l.startswith(("#", "//")):
            return json.loads(l).get("meta", {}).get("world", "flat")
    return "flat"


for tape in [t for t in a.tapes.split(",") if t]:
    for run in range(1, a.runs + 1):
        name = f"{Path(tape).stem}.golem{run}"
        sdir = out / name
        if sdir.exists():
            shutil.rmtree(sdir)
        shutil.copytree(LAB / "worlds" / "26.2" / world_of(tape), sdir)
        props = (sdir / "server.properties").read_text()
        props = re.sub(r"^server-port=.*$", f"server-port={a.port}", props, flags=re.M)
        (sdir / "server.properties").write_text(props)
        subprocess.run(["bash", "-c", f'. {GRIM}/lib.sh; grim_prepare "{sdir}"; cp {GRIM}/golemsync.jar "{sdir}/plugins/"'], check=True)
        log = open(sdir / "server.log", "w")
        srv = subprocess.Popen([JAVA, "-Xms1G", "-Xmx3G", "-jar", str(GRIM / "paper.jar"), "nogui"], cwd=sdir, stdin=subprocess.PIPE, stdout=log, stderr=subprocess.STDOUT, text=True)
        text = lambda: re.sub(r"\x1b\[[0-9;]*m", "", (sdir / "server.log").read_text(errors="replace"))
        t0 = time.time()
        while "Done (" not in text():
            if srv.poll() is not None or time.time() - t0 > 600:
                sys.exit("server did not start:\n" + text()[-2000:])
            time.sleep(0.5)
        os.environ["GOLEM_TRACE_DIR"] = str((sdir / "trace").resolve())  # every frame, both directions
        g = Golem.launch("--shards", "1", "--no-blocklist")
        r = {"tape": Path(tape).stem, "run": run}
        try:
            g.call("subscribe", events=["actions"])
            info = g.call("replay_steps", tape=tape)
            player = info["player"]
            g.call("spawn", name=player, addr=f"127.0.0.1:{a.port}", version="26.2", fps="fast")
            g.one("wait", player, cond={"type": "spawned"}, timeout_ms=60000)
            tele0 = g.one("state", player)["teleports"]
            sched = sdir / "schedule.tsv"
            sched.write_text("".join(f"{k}\t{c}\n" for k, c in info["server_steps"]))
            act = g.one("replay", player, tape=tape, sync="golem-sync")["action"]
            srv.stdin.write(f"golemsync arm {player} {sched.resolve()}\n")
            srv.stdin.flush()
            done = g.one("wait", player, cond={"type": "idle"}, timeout_ms=(info["ticks"] // 20 + 120) * 1000)
            st = g.one("state", player)
            tps = sum(1 for _, c in info["server_steps"] if c.split()[0] in ("tp", "teleport", "spreadplayers"))
            r.update(done=done, teleports_after_start=st["teleports"] - tele0, script_teleports=tps, setbacks=max(0, st["teleports"] - tele0 - tps), phase=st["phase"])
        except Exception as e:  # e.g. the bot was disconnected: record it, keep going with the other runs
            r["error"] = str(e)[:300]
            try:
                r["state"] = {k: v for k, v in g.one("state", player).items() if k in ("phase", "disconnect_reason", "teleports")}
            except Exception:
                pass
        finally:
            g.close()
            try:
                srv.stdin.write("stop\n")
                srv.stdin.flush()
                srv.wait(timeout=120)
            except Exception:
                srv.kill()
        lines = text().splitlines()
        r["flags"] = dict(Counter(m.group(2) for l in lines if (m := FLAG.search(l))))
        r["flag_lines"] = [l[-160:] for l in lines if FLAG.search(l)][:40]
        r["armed"] = [l[-120:] for l in lines if "golemsync armed" in l]
        results.append(r)
        print(json.dumps({k: r[k] for k in ("tape", "run", "flags", "setbacks", "teleports_after_start", "script_teleports", "error", "state") if k in r}), flush=True)
        shutil.rmtree(sdir / "world", ignore_errors=True)
        for big in ("libraries", "versions", "cache", "plugins", "world_nether", "world_the_end"):
            p = sdir / big
            p.unlink() if p.is_symlink() else shutil.rmtree(p, ignore_errors=True)  # grim_prepare links some
(out / "result.json").write_text(json.dumps(results, indent=1))
