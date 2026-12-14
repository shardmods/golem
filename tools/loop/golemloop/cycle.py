"""One cycle of the loop. See tools/loop/README.md for what each phase does."""
import fcntl
import hashlib
import json
import shutil
import subprocess
import time
from pathlib import Path

from . import coverage, fix, gate as gatem, generate, record, triage
from .ledger import DAY, HOUR, Budget, Ledger
from .paths import ROOT, SCRIPTS_OUT, STAGING, STATE, TAPES, TARGET, WORKTREES


class Stop(Exception):
    """A cap or the wall clock ends the cycle early (cleanly)."""


class Cycle:
    def __init__(self, cfg, args):
        self.cfg, self.args = cfg, args
        self.id = time.strftime("%Y%m%d-%H%M%S")
        self.dir = STATE / "cycles" / self.id
        self.dir.mkdir(parents=True, exist_ok=True)
        self.ledger = Ledger(STATE / "ledger.jsonl")
        self.budget = Budget(self.ledger, cfg)
        self.t0 = time.time()
        self.deadline = self.t0 + (args.wall_minutes or cfg["cycle"]["wall_minutes"]) * 60
        self.versions = args.versions.split(",") if args.versions else cfg["cycle"]["versions"]
        self.base = args.base
        self.land = args.land
        self.r = {"cycle": self.id, "base": args.base, "land": args.land, "dry_run": bool(args.dry_run), "no_fix": bool(args.no_fix),
                  "versions": self.versions, "generated": [], "recorded": 0, "record_failed": [], "script_failed": [], "passed": [],
                  "failed": [], "flaky": [], "unconfirmed": [], "clusters": [], "fixes": [], "boat_starts": 0, "agent_dollars": 0.0,
                  "agents": 0, "promoted": [], "stopped": None, "loop_errors": []}
        self.logf = open(self.dir / "cycle.log", "a")

    def log(self, msg):
        line = f"{time.strftime('%H:%M:%S')} {msg}"
        print(line, flush=True)
        self.logf.write(line + "\n")
        self.logf.flush()

    def check_time(self, what):
        if time.time() > self.deadline:
            raise Stop(f"cycle wall time reached before {what}")

    # ------------------------------------------------------------------ 1. generate
    def plan(self):
        cov = coverage.build(self.versions, log=self.log)
        (self.dir / "coverage.json").write_text(json.dumps(cov.to_json(), indent=1))
        seeds_f = STATE / "seeds.json"
        nxt = json.loads(seeds_f.read_text()).get("next", 100000) if seeds_f.exists() else 100000
        if self.args.seed is not None:
            nxt = self.args.seed
        known = set()
        for p in (ROOT / "lab" / "scripts").rglob("*.jsonl"):
            known.add(hashlib.sha1(p.read_bytes()).hexdigest())
        n = self.args.scripts or self.cfg["cycle"]["scripts"]
        out = self.dir / "scripts"
        out.mkdir(exist_ok=True)
        scripts, seed = [], nxt
        while len(scripts) < n:
            name, fam, lines = generate.generate(seed, cov, self.args.family)
            seed += 1
            text = "\n".join(lines) + "\n"
            if hashlib.sha1(text.encode()).hexdigest() in known or (SCRIPTS_OUT / f"{name}.jsonl").exists():
                continue
            p = out / f"{name}.jsonl"
            p.write_text(text)
            scripts.append(p)
            self.r["generated"].append({"name": name, "family": fam, "seed": seed - 1})
        if not self.args.dry_run and self.args.seed is None:
            seeds_f.write_text(json.dumps({"next": seed}))
        self.cov = cov
        fams = {}
        for g in self.r["generated"]:
            fams[g["family"]] = fams.get(g["family"], 0) + 1
        uncovered = sorted(f for f in ("sb:" + x for x in ("pick_item_from_entity", "place_recipe", "select_trade", "rename_item",
                           "set_beacon", "player_input", "paddle_boat", "move_vehicle", "edit_book", "sign_update", "set_jigsaw_block",
                           "set_structure_block", "set_command_block", "container_button_click", "seen_advancements")) if cov.count(f) == 0)
        self.r["coverage"] = {"digest": cov.digest(), "families_before": dict(cov.families), "uncovered_sb_examples": uncovered}
        self.log(f"plan: {len(scripts)} scripts ({', '.join(f'{k} {v}' for k, v in sorted(fams.items()))}), seeds {nxt}..{seed - 1}, "
                 f"coverage {cov.digest()}")
        return scripts

    # ------------------------------------------------------------------ 2. record
    def boats_for(self, jobs):
        b = self.cfg["boat"]
        n = min(b["max_sandboxes_per_batch"], jobs)
        if self.args.max_boat_starts is not None:
            n = min(n, self.args.max_boat_starts - self.r["boat_starts"])
        return n

    def record(self, scripts, out, purpose):
        jobs = len(scripts) * len(self.versions)
        n = self.boats_for(jobs)
        if n <= 0:
            raise Stop(f"per-cycle boat start cap ({self.args.max_boat_starts}) reached before {purpose}")
        try:
            account = record.account_limits()
        except Exception as e:
            account = e
        if isinstance(account, Exception):
            self.log(f"record: boat unreachable ({account})")
            if self.cfg["recording"]["local_fallback"] and record.local_available(self.cfg["recording"]["local_lab"]):
                self.log("record: falling back to local recording through heavy")
                self.r["local_fallback"] = True
                return record.record_local(scripts, self.versions, out, self.cfg["recording"]["local_lab"], self.deadline, self.log)
            raise Stop(f"boat unreachable and no local lab install for the fallback ({account})")
        ok, why = self.budget.may_start_boats(n, account)
        if not ok:
            raise Stop(why)
        self.budget.reserve_boats(n, cycle=self.id, purpose=purpose)
        self.r["boat_starts"] += n
        res = record.record_boat(scripts, self.versions, out, n, self.id, self.deadline, self.log, self.cfg["boat"]["machine_type"])
        return res

    # ------------------------------------------------------------------ 3. verify
    def verifier(self):
        """golem-verify built from `base` in a dedicated detached worktree (never the shared checkout)."""
        if getattr(self, "_verifier", None):
            return self._verifier
        tree = WORKTREES / "loop-base"
        sha = gatem.git("rev-parse", self.base).strip()
        if not (tree / ".git").exists():
            WORKTREES.mkdir(parents=True, exist_ok=True)
            gatem.git("worktree", "add", "--detach", str(tree), sha)
        else:
            gatem.git("checkout", "--detach", "--force", sha, cwd=tree)
        if not (tree / "ref").exists():
            (tree / "ref").symlink_to(ROOT / "ref")
        self.log(f"verify: building golem-verify at {self.base} ({sha[:9]})")
        ok, binary = gatem.build_verifier(tree, TARGET, self.dir / "build.log")
        if not ok:
            raise Stop(f"golem-verify does not build at {self.base} (see {self.dir / 'build.log'})")
        self._verifier = binary
        return binary

    def verify(self, tapes, name):
        return gatem.run_verify(self.verifier(), [str(t) for t in tapes], self.dir / f"{name}.log")

    # ------------------------------------------------------------------ the cycle
    def run(self):
        lock = open(STATE / "loop.lock", "w")
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise SystemExit("another golem-loop cycle is running (state/loop.lock)")
        try:
            self._run()
        except Stop as e:
            self.r["stopped"] = str(e)
            self.log(f"STOP: {e}")
        except Exception as e:  # the loop's own failure: report it, still sweep and write the report
            import traceback
            self.r["loop_errors"].append(f"{type(e).__name__}: {e}")
            self.log("LOOP ERROR:\n" + traceback.format_exc())
        finally:
            if not self.args.dry_run:
                record.sweep(self.log)
            self.report()
            lock.close()
        return 0 if not self.r["loop_errors"] else 1

    def run_fix_only(self):
        """Work on the open clusters already in state/clusters.json (no generation, no recording)."""
        cs = self.load_clusters()
        want = getattr(self.args, "cluster", None)
        todo = [s for s, c in cs.items() if c["status"] == "open" and c["attempts"] < self.cfg["agents"]["max_attempts_per_cluster"]
                and (not want or c["id"] == want)]
        for s in todo:
            self.r["clusters"].append({"id": cs[s]["id"], "sig": s, "versions": cs[s]["versions"], "scripts": cs[s]["scripts"],
                                       "status": cs[s]["status"], "attempts": cs[s]["attempts"]})
        self.log(f"fix-only: {len(todo)} open clusters")
        self.print_budget()
        if todo and not self.args.dry_run:
            self.fix_all(sorted(todo, key=lambda s: -len(cs[s]["tapes"])))

    def _run(self):
        if getattr(self.args, "fix_only", False):
            return self.run_fix_only()
        if not self.args.dry_run:
            record.sweep(self.log)
        if self.args.reuse:
            src = STATE / "cycles" / self.args.reuse
            scripts = sorted((src / "scripts").glob("*.jsonl"))
            self.log(f"reuse: {len(scripts)} scripts and their tapes from cycle {self.args.reuse}")
            staging = STAGING / self.args.reuse
        else:
            scripts = self.plan()
            staging = STAGING / self.id
        self.print_budget()
        if self.args.dry_run:
            jobs = len(scripts) * len(self.versions)
            self.log(f"dry run: would record {jobs} jobs on {self.boats_for(jobs)} sandboxes, then verify, triage"
                     + ("" if self.args.no_fix else ", and dispatch fix agents within the caps above"))
            for s in scripts:
                self.log(f"  {s}")
            return
        self.check_time("recording")
        if not self.args.reuse:
            res = self.record(scripts, staging, "record")
        else:
            res = {(v, s.stem): {"status": "ok" if (staging / v / f"{s.stem}.tape").exists() else "missing"} for v in self.versions for s in scripts}
        self.r["recorded"] = sum(1 for r in res.values() if r.get("status") == "ok")
        tapes = {}
        for v in self.versions:
            for s in scripts:
                r = res.get((v, s.stem))
                t = staging / v / f"{s.stem}.tape"
                if r is None:
                    self.r["record_failed"].append(f"{v}/{s.stem}: not run")
                elif r.get("status") == "script-failed":
                    self.r["script_failed"].append(f"{v}/{s.stem}: {r.get('error') or r.get('end') or 'script failed'}")
                elif r.get("status") != "ok" or not t.exists():
                    self.r["record_failed"].append(f"{v}/{s.stem}: {r.get('status')} {r.get('error', '')}".strip())
                else:
                    tapes[(v, s.stem)] = t
        self.log(f"record: {len(tapes)} tapes, {len(self.r['script_failed'])} script failures, {len(self.r['record_failed'])} recording failures")
        if not tapes:
            return
        self.check_time("verify")
        vr = self.verify(tapes.values(), "verify")
        failures = []
        for (v, name), t in sorted(tapes.items()):
            out = vr.get(str(t))
            if out is None:
                self.r["loop_errors"].append(f"verify printed nothing for {t}")
                continue
            if out["passed"]:
                self.r["passed"].append(f"{v}/{name}")
                continue
            kind, tick, msg = triage.first_diff(out)
            failures.append({"script": name, "version": v, "sig": triage.signature(kind, msg), "kind": kind, "tick": tick, "msg": msg, "tape": str(t)})
        for f in failures:
            self.r["failed"].append(f"{f['version']}/{f['script']}: {f['sig']}")
        self.log(f"verify: {len(self.r['passed'])} pass, {len(failures)} fail")
        real = self.triage(failures, scripts, staging) if failures else []
        self.promote(scripts, tapes, {(f["version"], f["script"]) for f in failures})
        clusters = self.update_clusters(real)
        if self.args.no_fix or not clusters:
            return
        self.fix_all(clusters)

    # ------------------------------------------------------------------ 4. triage
    def triage(self, failures, scripts, staging):
        """Re-record every failing script once (plus a cut-down prefix where cheap) on the same sandboxes."""
        by_name = {s.stem: s for s in scripts}
        redo_dir = self.dir / "rerecord-scripts"
        redo_dir.mkdir(exist_ok=True)
        redo, cuts = [], {}
        for name in sorted({f["script"] for f in failures}):
            src = by_name[name]
            redo.append(src)
            # the cut needs the tick the fuzz step started at, from any failing tape of this script
            fs = [f for f in failures if f["script"] == name and f["tick"] is not None]
            if fs:
                f0 = min(fs, key=lambda f: f["tick"])
                try:
                    start = triage.fuzz_start_tick(f0["tape"])
                except Exception:
                    start = None
                if start is not None:
                    cut = triage.truncate_script(src.read_text().splitlines(), f0["tick"] - start)
                    if cut:
                        p = redo_dir / f"{name}-cut.jsonl"
                        p.write_text("\n".join(cut) + "\n")
                        redo.append(p)
                        cuts[name] = p
        self.check_time("re-recording")
        out = staging / "rerecord"
        try:
            res = self.record(redo, out, "rerecord")
        except Stop as e:
            self.log(f"triage: cannot re-record ({e}); failures stay unconfirmed")
            for f in failures:
                self.r["unconfirmed"].append(f"{f['version']}/{f['script']}: {f['sig']}")
            return []
        tapes = {(v, s.stem): out / v / f"{s.stem}.tape" for v in self.versions for s in redo
                 if (res.get((v, s.stem)) or {}).get("status") == "ok" and (out / v / f"{s.stem}.tape").exists()}
        vr = self.verify(tapes.values(), "verify-rerecord") if tapes else {}

        def sig_of(v, stem):
            t = tapes.get((v, stem))
            if t is None or str(t) not in vr:
                return None
            o = vr[str(t)]
            if o["passed"]:
                return "PASS"
            k, _, m = triage.first_diff(o)
            return triage.signature(k, m)

        real = []
        for f in failures:
            verdict = triage.classify_rerecord(f["sig"], sig_of(f["version"], f["script"]))
            label = f"{f['version']}/{f['script']}: {f['sig']}"
            if verdict == "real":
                f["retape"] = str(tapes[(f["version"], f["script"])])
                if f["script"] in cuts and sig_of(f["version"], f"{f['script']}-cut") == f["sig"]:
                    f["minimal"] = str(tapes[(f["version"], f"{f['script']}-cut")])
                real.append(f)
            else:
                self.r["flaky" if verdict == "flaky" else "unconfirmed"].append(f"{label} (re-record: {sig_of(f['version'], f['script'])})")
                with open(STATE / "flaky.jsonl", "a") as fl:
                    fl.write(json.dumps({"cycle": self.id, "verdict": verdict, "version": f["version"], "script": f["script"], "sig": f["sig"],
                                         "tape": f["tape"], "rerecord": sig_of(f["version"], f["script"])}) + "\n")
        self.log(f"triage: {len(real)} real, {len(self.r['flaky'])} flaky, {len(self.r['unconfirmed'])} unconfirmed")
        return real

    # ------------------------------------------------------------------ corpus
    def promote(self, scripts, tapes, failing):
        """Passing new tapes join the gated corpus; their scripts join lab/scripts/loop/."""
        added = []
        for (v, name), t in sorted(tapes.items()):
            if (v, name) in failing:
                continue
            dst = TAPES / v / f"{name}.tape"
            shutil.copyfile(t, dst)
            shutil.copyfile(t.with_suffix(".jsonl"), dst.with_suffix(".jsonl"))
            added.append(name)
        names = sorted(set(added))
        self.r["promoted"] = [f"{v}/{n}" for (v, n) in sorted(tapes) if (v, n) not in failing]
        if names:
            src = {s.stem: s for s in scripts}
            self.commit_files({f"lab/scripts/loop/{n}.jsonl": src[n].read_bytes() for n in names},
                              f"Lab: {len(names)} loop-generated scripts whose tapes pass (cycle {self.id})\n\n"
                              + "\n".join(f"- {n}" for n in names))

    def commit_files(self, files, message):
        """Commits new files to the land branch without touching anything else (and never with -A)."""
        message += "\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
        checked_out = gatem.git("rev-parse", "--abbrev-ref", "HEAD").strip() == self.land
        if checked_out:
            for rel, data in files.items():
                p = ROOT / rel
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_bytes(data)
            gatem.git("add", "--", *files)
            gatem.git("commit", "-q", "-m", message, "--", *files)
        else:
            # plumbing on a private index: the land branch is not checked out anywhere we may touch
            import os
            idx = self.dir / "index.tmp"
            e = dict(os.environ, GIT_INDEX_FILE=str(idx))
            run = lambda *a, inp=None: subprocess.run(["git", *a], cwd=ROOT, env=e, input=inp, capture_output=True, check=True).stdout
            old = run("rev-parse", self.land).decode().strip()
            run("read-tree", old)
            for rel, data in files.items():
                blob = run("hash-object", "-w", "--stdin", inp=data).decode().strip()
                run("update-index", "--add", "--cacheinfo", f"100644,{blob},{rel}")
            tree = run("write-tree").decode().strip()
            new = run("commit-tree", tree, "-p", old, "-m", message).decode().strip()
            run("update-ref", f"refs/heads/{self.land}", new, old)
            idx.unlink(missing_ok=True)
        self.log(f"committed {len(files)} file(s) to {self.land}")

    # ------------------------------------------------------------------ clusters
    def load_clusters(self):
        f = STATE / "clusters.json"
        return json.loads(f.read_text()) if f.exists() else {}

    def save_clusters(self, cs):
        (STATE / "clusters.json").write_text(json.dumps(cs, indent=1, sort_keys=True))

    def update_clusters(self, real):
        cs = self.load_clusters()
        todo = []
        for sig, c in triage.cluster(real).items():
            e = cs.get(sig) or {"id": c["id"], "sig": sig, "status": "open", "attempts": 0, "first_seen": self.id, "history": []}
            if e["status"] in ("fixed",):
                e["status"] = "open"  # came back
                e["history"].append(f"{self.id}: reappeared after being fixed")
            e.update(last_seen=self.id, versions=c["versions"], scripts=c["scripts"], label=c["label"],
                     tapes=[m["tape"] for m in c["members"]], retapes=[m.get("retape") for m in c["members"] if m.get("retape")],
                     minimal=[m["minimal"] for m in c["members"] if m.get("minimal")], first_diff=c["members"][0]["msg"][:4000])
            cs[sig] = e
            self.r["clusters"].append({"id": e["id"], "sig": sig, "versions": c["versions"], "scripts": c["scripts"], "status": e["status"],
                                       "attempts": e["attempts"]})
            if e["status"] == "open" and e["attempts"] < self.cfg["agents"]["max_attempts_per_cluster"]:
                todo.append(sig)
        self.save_clusters(cs)
        self.log(f"clusters: {len(self.r['clusters'])} ({len(todo)} to work on)")
        return sorted(todo, key=lambda s: -len(cs[s]["tapes"]))

    # ------------------------------------------------------------------ 5/6. fix, gate, land
    def fix_all(self, sigs):
        max_agents = self.args.max_agents if self.args.max_agents is not None else 99
        for sig in sigs:
            if self.r["agents"] >= max_agents:
                self.log(f"fix: per-cycle agent cap ({max_agents}) reached")
                break
            self.check_time("a fix agent")
            cap, why = self.budget.agent_cap()
            if self.args.agent_dollars is not None:
                cap = min(cap, self.args.agent_dollars)
            if cap <= 0:
                self.log(f"fix: {why}")
                self.r["stopped"] = why
                break
            try:
                self.fix_one(sig, cap)
            except Stop:
                raise
            except Exception as e:
                import traceback
                self.r["loop_errors"].append(f"fix {sig}: {type(e).__name__}: {e}")
                self.log("LOOP ERROR in fix:\n" + traceback.format_exc())

    def fix_one(self, sig, cap):
        cs = self.load_clusters()
        c = cs[sig]
        name = f"loop-{self.id}-{c['id']}"
        base_sha = gatem.git("rev-parse", self.land).strip()
        tree, branch = fix.make_worktree(name, base_sha, self.log)
        c["branch"] = branch
        keep_branch = False
        try:
            keep_branch = self._fix_in(sig, cs, c, tree, branch, base_sha, cap)
        finally:
            fix.remove_worktree(tree, branch, delete_branch=not keep_branch)

    def _fix_in(self, sig, cs, c, tree, branch, base_sha, cap):
        """Returns True if the branch must be kept (flagged for a human)."""
        targets = sorted(set(c["tapes"]) | set(c.get("retapes") or []))
        prompt = fix.brief(c, targets, c.get("minimal"), base_sha, self.land, tree, fix.handoff_for(sig, c["first_diff"]), self.cfg,
                           f"heavy {fix.FIX_TARGET}/release/golem-verify --quiet {' '.join(targets)}", self.versions)
        (self.dir / f"brief-{c['id']}.md").write_text(prompt)
        before = gatem.tape_manifest()
        agent_id = f"{self.id}-{c['id']}"
        c["attempts"] += 1
        self.save_clusters(cs)
        self.ledger.append("agent_start", id=agent_id, cap=cap, cluster=c["id"], cycle=self.id)
        self.r["agents"] += 1
        self.log(f"fix: agent {agent_id} on {c['label']} (cap ${cap:.2f})")
        res = fix.run_agent(prompt, tree, cap, self.cfg, self.dir / f"agent-{c['id']}.log", self.log)
        self.ledger.append("agent_end", id=agent_id, cost=res["cost"], turns=res.get("turns"), status=res["status"], estimated=res.get("cost_estimated", False))
        self.r["agent_dollars"] = round(self.r["agent_dollars"] + float(res["cost"]), 4)
        self.log(f"fix: agent finished ({res['status']}, ${res['cost']:.2f}, {res.get('turns')} turns, {res['seconds']}s)")
        entry = {"cluster": c["id"], "sig": sig, "agent": agent_id, "cost": res["cost"], "turns": res.get("turns"), "seconds": res["seconds"],
                 "agent_summary": (res.get("result") or "")[-1500:]}
        # leftover uncommitted edits are part of the attempt: commit them so the gate sees exactly what would land
        dirty = [l[3:] for l in gatem.git("status", "--porcelain", cwd=tree).splitlines() if l[3:] and l[3:] != "ref"]
        if dirty:
            gatem.git("add", "--", *dirty, cwd=tree)
            gatem.git("commit", "-q", "-m", f"Fix agent's uncommitted changes for {sig}\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>", "--", *dirty, cwd=tree)
        changed = gatem.changed_paths(tree, base_sha)
        prot, held = gatem.classify_paths(changed, self.cfg["land"]["protected"], self.cfg["land"]["held"])
        facts = {"changed": changed, "protected": prot, "held": held, "tapes_modified": gatem.manifest_changes(before, gatem.tape_manifest())}
        (self.dir / f"fix-{c['id']}.diff").write_text(gatem.git("diff", base_sha, cwd=tree))
        verdict, reason = gatem.decide({**facts, "build_ok": True, "new_failing": {"x": True}, "corpus_count": 1, "tests_ok": True})
        if verdict == "accept":  # nothing disqualifying in the diff itself: run the real gate
            self.check_time("the fix gate")
            pk = gatem.packages_for(changed, tree)
            facts.update(gatem.gate(tree, fix.FIX_TARGET, self.versions, self.dir / f"gate-{c['id']}.log", extra_tapes=targets,
                                    packages=pk, log=self.log))
            verdict, reason = gatem.decide(facts)
        entry.update(verdict=verdict, reason=reason, changed=changed)
        self.log(f"fix: {verdict.upper()}: {reason}")
        landed = False
        if verdict == "accept":
            landed, why = self.land_branch(tree, branch, base_sha, targets, c)
            if not landed:
                entry.update(verdict="flag", reason=f"gate passed but landing failed: {why}")
            else:
                entry["landed"] = why
        cs = self.load_clusters()
        c = cs[sig]
        c["history"].append(f"{self.id}: attempt {c['attempts']}: {entry['verdict']}: {entry['reason']} (${res['cost']:.2f})")
        if landed:
            c["status"] = "fixed"
        elif entry["verdict"] == "flag":
            c["status"] = "flagged"
            c["branch_kept"] = branch
        elif c["attempts"] >= self.cfg["agents"]["max_attempts_per_cluster"]:
            c["status"] = "exhausted"
        self.save_clusters(cs)
        self.r["fixes"].append(entry)
        return entry["verdict"] == "flag"

    def land_branch(self, tree, branch, base_sha, targets, c):
        """Fast-forwards the land branch to the fix (rebasing and re-gating first if it moved)."""
        tip = gatem.git("rev-parse", self.land).strip()
        if tip != base_sha:
            self.log(f"land: {self.land} moved since the fix started; rebasing and re-running the gate")
            r = subprocess.run(["git", "rebase", tip], cwd=tree, capture_output=True, text=True)
            if r.returncode != 0:
                subprocess.run(["git", "rebase", "--abort"], cwd=tree, capture_output=True)
                return False, "rebase conflict"
            facts = gatem.gate(tree, fix.FIX_TARGET, self.versions, self.dir / f"gate-{c['id']}-rebased.log", extra_tapes=targets,
                               packages=gatem.packages_for(gatem.changed_paths(tree, tip), tree), log=self.log)
            facts.update(changed=gatem.changed_paths(tree, tip), protected=[], held=[], tapes_modified=[])
            v, why = gatem.decide(facts)
            if v != "accept":
                return False, f"after rebase: {why}"
        new = gatem.git("rev-parse", "HEAD", cwd=tree).strip()
        checked_out = gatem.git("rev-parse", "--abbrev-ref", "HEAD").strip() == self.land
        if checked_out:
            r = subprocess.run(["git", "merge", "--ff-only", "-q", new], cwd=ROOT, capture_output=True, text=True)
            if r.returncode != 0:
                return False, "fast-forward in the main checkout refused: " + r.stderr.strip()[-300:]
        else:
            subprocess.run(["git", "update-ref", f"refs/heads/{self.land}", new, gatem.git("rev-parse", self.land).strip()], cwd=ROOT, check=True)
        self.log(f"land: {self.land} -> {new[:9]}")
        # the cluster's tapes pass now: they join the corpus, and their scripts the script corpus
        files = {}
        for t in c["tapes"]:
            t = Path(t)
            v = t.parent.name
            shutil.copyfile(t, TAPES / v / t.name)
            shutil.copyfile(t.with_suffix(".jsonl"), TAPES / v / t.with_suffix(".jsonl").name)
            files[f"lab/scripts/loop/{t.stem}.jsonl"] = t.with_suffix(".jsonl").read_bytes()
            self.r["promoted"].append(f"{v}/{t.stem}")
        files = {k: v for k, v in files.items() if not (ROOT / k).exists()}
        if files:
            self.commit_files(files, f"Lab: loop scripts whose tapes pass after fix {new[:9]} (cycle {self.id})")
        return True, new

    # ------------------------------------------------------------------ 7. report
    def print_budget(self):
        b, a = self.cfg["boat"], self.cfg["agents"]
        cap, why = self.budget.agent_cap()
        self.log(f"budget: boat {self.ledger.boat_starts(DAY)}/{b['starts_per_24h']} starts in 24h, {self.ledger.boat_starts(HOUR)}/{b['starts_per_hour']} in 1h; "
                 f"agents {len(self.ledger.agents(DAY))}/{a['per_24h']}, ${self.ledger.dollars(DAY):.2f}/${a['dollars_per_24h']} in 24h; "
                 f"next agent cap ${cap:.2f}" + (f" ({why})" if why else ""))

    def report(self):
        r = self.r
        r["minutes"] = round((time.time() - self.t0) / 60, 1)
        ev = {k: r[k] for k in ("cycle", "base", "land", "dry_run", "no_fix", "boat_starts", "agents", "agent_dollars", "minutes", "stopped")}
        ev.update(generated=len(r["generated"]), recorded=r["recorded"], passed=len(r["passed"]), failed=len(r["failed"]),
                  flaky=len(r["flaky"]), unconfirmed=len(r["unconfirmed"]), script_failed=len(r["script_failed"]),
                  record_failed=len(r["record_failed"]), clusters=len(r["clusters"]),
                  landed=sum(1 for f in r["fixes"] if f.get("landed")), rejected=sum(1 for f in r["fixes"] if f["verdict"] == "reject"),
                  flagged=sum(1 for f in r["fixes"] if f["verdict"] == "flag"), loop_errors=len(r["loop_errors"]))
        self.ledger.append("cycle", **ev)
        (self.dir / "report.json").write_text(json.dumps(r, indent=1, default=str))
        md = [f"# golem-loop cycle {self.id}", "",
              f"{'DRY RUN. ' if r['dry_run'] else ''}base `{r['base']}`, land `{r['land']}`, versions {', '.join(self.versions)}, {r['minutes']} min",
              "",
              f"* scripts generated: {len(r['generated'])} (" + ", ".join(f"{g['name']}" for g in r["generated"]) + ")",
              f"* tapes recorded: {r['recorded']}; recording failures: {len(r['record_failed'])}; script failures: {len(r['script_failed'])}",
              f"* verified: {len(r['passed'])} pass, {len(r['failed'])} fail ({len(r['flaky'])} flaky, {len(r['unconfirmed'])} unconfirmed)",
              f"* clusters: {len(r['clusters'])}",
              f"* fixes: {ev['landed']} landed, {ev['rejected']} rejected, {ev['flagged']} flagged for a human",
              f"* boat starts: {r['boat_starts']}; fix agents: {r['agents']}, ${r['agent_dollars']:.2f}",
              f"* promoted to the corpus: {len(r['promoted'])} tapes"]
        if r["stopped"]:
            md.append(f"* stopped early: {r['stopped']}")
        for title, key in (("Failures", "failed"), ("Flaky (real-client variance)", "flaky"), ("Unconfirmed", "unconfirmed"),
                           ("Script failures (generator)", "script_failed"), ("Recording failures", "record_failed"), ("Loop errors", "loop_errors")):
            if r[key]:
                md += ["", f"## {title}", *[f"- {x}" for x in r[key]]]
        if r["clusters"]:
            md += ["", "## Clusters", *[f"- `{c['id']}` {c['sig']} [{'/'.join(c['versions'])}] {', '.join(c['scripts'])}: {c['status']}" for c in r["clusters"]]]
        if r["fixes"]:
            md += ["", "## Fix attempts", *[f"- `{f['cluster']}` {f['verdict']}: {f['reason']} (${f['cost']:.2f}, {f.get('turns')} turns)" for f in r["fixes"]]]
        text = "\n".join(md) + "\n"
        (self.dir / "report.md").write_text(text)
        write_open()
        print("\n" + text, flush=True)


def write_open():
    """state/OPEN.md: every cluster that is not fixed, with its evidence."""
    f = STATE / "clusters.json"
    cs = json.loads(f.read_text()) if f.exists() else {}
    md = ["# golem-loop open queue", "", "Clusters the loop found and has not landed a fix for. `exhausted` and `flagged` are never retried",
          "automatically (a flagged fix's branch is kept for review). Generated by tools/loop; do not edit.", ""]
    for sig, c in sorted(cs.items(), key=lambda kv: kv[1].get("first_seen", "")):
        if c["status"] == "fixed":
            continue
        md += [f"## `{c['id']}` {sig}", f"status **{c['status']}**, attempts {c['attempts']}, versions {', '.join(c.get('versions', []))}, "
               f"first seen {c.get('first_seen')}, last seen {c.get('last_seen')}", "",
               "scripts: " + ", ".join(c.get("scripts", [])), "", "tapes:", *[f"- `{t}`" for t in c.get("tapes", [])]]
        if c.get("minimal"):
            md += ["shortest failing prefix:", *[f"- `{t}`" for t in c["minimal"]]]
        if c.get("branch_kept"):
            md.append(f"fix branch kept for review: `{c['branch_kept']}`")
        md += ["", "```", c.get("first_diff", "")[:2000], "```"]
        if c.get("history"):
            md += ["", *[f"- {h}" for h in c["history"]]]
        md.append("")
    fl = STATE / "flaky.jsonl"
    if fl.exists():
        rows = [json.loads(l) for l in fl.read_text().splitlines() if l.strip()]
        if rows:
            md += ["## Not dispatched: failures whose re-recording did not fail the same way", "",
                   "The first recording is still a real-client tape golem does not match; the loop treats these as",
                   "real-client variance (per its triage rule) and does not send them to a fix agent. Worth a human look", "when one recurs.", ""]
            md += [f"- {r['cycle']} {r['version']}/{r['script']}: `{r['sig']}` (re-record: {r['rerecord']}) `{r['tape']}`" for r in rows]
    (STATE / "OPEN.md").write_text("\n".join(md))
