"""golem-loop: the unattended improvement loop for golem. See tools/loop/README.md.

  golem-loop run [--dry-run] [--no-fix] [--scripts N] [--max-boat-starts N] [--max-agents N] [--agent-dollars X]
                 [--base REF] [--land BRANCH] [--family F] [--seed S] [--wall-minutes M] [--reuse CYCLE]
  golem-loop gate [--tree DIR] [--base REF] [--tests workspace|touched|none] [--target DIR] [--versions V,V]
  golem-loop fix [--cluster ID] [--max-agents N] [--agent-dollars X] [--land BRANCH]   fix open clusters, no recording
  golem-loop budget                 what the ledger says is left
  golem-loop gen --seed S [--coverage FILE] [--family F]    print one generated script
  golem-loop sweep                  delete leftover sandboxes the loop created (and nothing else)
  golem-loop open                   print the open queue (state/OPEN.md)
"""
import argparse
import json
import sys
from pathlib import Path

from . import config


def cmd_run(args, cfg):
    from .cycle import Cycle
    return Cycle(cfg, args).run()


def cmd_gate(args, cfg):
    from . import gate
    from .paths import ROOT, TARGET, FIX_TARGET
    tree = Path(args.tree).resolve() if args.tree else ROOT
    target = Path(args.target) if args.target else (TARGET if tree == ROOT else FIX_TARGET)
    versions = args.versions.split(",") if args.versions else cfg["cycle"]["versions"]
    if args.tests == "workspace":
        packages = None
    elif args.tests == "none":
        packages = []
    else:
        packages = gate.packages_for(gate.changed_paths(tree, args.base), tree)
    import time
    from .paths import STATE
    log_path = Path(args.log) if args.log else STATE / "gate" / f"gate-{time.strftime('%Y%m%d-%H%M%S')}.log"
    log_path.parent.mkdir(parents=True, exist_ok=True)
    log_path.unlink(missing_ok=True)
    facts = gate.gate(tree, target, versions, log_path, extra_tapes=args.tapes, packages=packages)
    ok = facts["build_ok"] and not facts["corpus_failed"] and facts["corpus_count"] > 0 and facts["tests_ok"] \
        and all(facts["new_failing"].values())
    for t in facts["corpus_failed"]:
        print(f"  FAIL {t}")
    for t, passed in facts["new_failing"].items():
        print(f"  {'PASS' if passed else 'FAIL'} {t}")
    print(f"gate: {'PASS' if ok else 'FAIL'}  (log: {log_path}, verify output: {log_path.with_suffix('.verify.txt')})")
    return 0 if ok else 1


def cmd_budget(args, cfg):
    from .ledger import DAY, HOUR, Budget, Ledger
    from .paths import STATE
    led = Ledger(STATE / "ledger.jsonl")
    b = Budget(led, cfg)
    cap, why = b.agent_cap()
    out = {"boat_starts_24h": led.boat_starts(DAY), "boat_cap_24h": cfg["boat"]["starts_per_24h"],
           "boat_starts_1h": led.boat_starts(HOUR), "boat_cap_1h": cfg["boat"]["starts_per_hour"],
           "agents_24h": len(led.agents(DAY)), "agent_cap_24h": cfg["agents"]["per_24h"],
           "dollars_24h": led.dollars(DAY), "dollar_cap_24h": cfg["agents"]["dollars_per_24h"], "next_agent_cap": cap, "why": why}
    try:
        from .record import account_limits
        a = account_limits()
        out["account_starts_left_day"] = a["starts"]["day"]["remaining"]
        out["account_starts_left_hour"] = a["starts"]["hour"]["remaining"]
    except Exception as e:
        out["account"] = f"unavailable: {e}"
    print(json.dumps(out, indent=1))
    return 0


def cmd_gen(args, cfg):
    from . import coverage, generate
    cov = coverage.Coverage.from_json(json.loads(Path(args.coverage).read_text())) if args.coverage else coverage.Coverage()
    name, fam, lines = generate.generate(args.seed, cov, args.family)
    print("\n".join(lines))
    return 0


def cmd_sweep(args, cfg):
    from .record import sweep
    gone = sweep(print)
    print(f"deleted {len(gone)} leftover sandboxes")
    return 0


def cmd_open(args, cfg):
    from .cycle import write_open
    from .paths import STATE
    write_open()
    print((STATE / "OPEN.md").read_text())
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(prog="golem-loop", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--config", help="budget file (default tools/loop/budget.toml)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="one cycle")
    r.add_argument("--dry-run", action="store_true", help="generate and plan only: no sandboxes, no agents")
    r.add_argument("--no-fix", action="store_true", help="record, verify and triage only")
    r.add_argument("--scripts", type=int)
    r.add_argument("--max-boat-starts", type=int, help="cap on boat starts for this cycle (on top of budget.toml)")
    r.add_argument("--max-agents", type=int, help="cap on fix agents for this cycle")
    r.add_argument("--agent-dollars", type=float, help="per-agent dollar cap for this cycle (at most budget.toml's)")
    r.add_argument("--base", default="main", help="the golem the new tapes are verified against (default main)")
    r.add_argument("--land", default=None, help="branch accepted fixes and scripts land on (default: same as --base)")
    r.add_argument("--family", choices=["rich", "stations", "redstone", "mounts", "plain"])
    r.add_argument("--seed", type=int, help="first seed (default: the ledger's next unused seed)")
    r.add_argument("--wall-minutes", type=int)
    r.add_argument("--versions")
    r.add_argument("--reuse", help="skip generate+record: verify the scripts and tapes of an earlier cycle")
    fx = sub.add_parser("fix", help="dispatch fix agents for the open clusters (no recording)")
    fx.add_argument("--cluster", help="only this cluster id")
    fx.add_argument("--max-agents", type=int)
    fx.add_argument("--agent-dollars", type=float)
    fx.add_argument("--land", default="main")
    fx.add_argument("--versions")
    fx.add_argument("--wall-minutes", type=int)
    fx.add_argument("--dry-run", action="store_true")
    g = sub.add_parser("gate", help="the regression gate (run before pushing)")
    g.add_argument("--tree", help="checkout to build and test (default: the main checkout)")
    g.add_argument("--base", default="main", help="for --tests touched: what the change is relative to")
    g.add_argument("--tests", choices=["workspace", "touched", "none"], default="workspace")
    g.add_argument("--target", help="CARGO_TARGET_DIR (default target-loop, or target-loop-fix for another tree)")
    g.add_argument("--versions")
    g.add_argument("--log")
    g.add_argument("tapes", nargs="*", help="extra tapes that must pass too")
    sub.add_parser("budget")
    ge = sub.add_parser("gen")
    ge.add_argument("--seed", type=int, required=True)
    ge.add_argument("--coverage")
    ge.add_argument("--family")
    sub.add_parser("sweep")
    sub.add_parser("open")
    args = ap.parse_args(argv)
    cfg = config.load(args.config)
    if args.cmd == "run" and args.land is None:
        args.land = args.base
    if args.cmd == "fix":
        args.fix_only, args.base, args.no_fix, args.reuse, args.scripts, args.seed, args.family, args.max_boat_starts = True, args.land, False, None, None, None, None, 0
    return {"run": cmd_run, "fix": cmd_run, "gate": cmd_gate, "budget": cmd_budget, "gen": cmd_gen, "sweep": cmd_sweep, "open": cmd_open}[args.cmd](args, cfg)


if __name__ == "__main__":
    sys.exit(main())
