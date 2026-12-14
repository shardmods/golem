"""Fix agents: one headless Claude Code run per cluster, in its own git worktree and branch.

The worktree lives under golem-worktrees/ (outside the repo's tree), gets `ref/` symlinked in
(git-ignored, absent from a fresh worktree), and is never the main checkout. Tapes are NOT copied
or linked in: the brief gives their absolute paths, and the gate checks afterwards that no tape
file changed.
"""
import json
import os
import signal
import subprocess
import time
from pathlib import Path

from .paths import FIX_TARGET, ROOT, WORKTREES, env
from .gate import git

HANDOFF_HINTS = [
    # (signature/message pattern, handoff note)
    (("container", "gui", "screen", "click", "carried", "inventory", "menu", "creative", "recipe", "bundle"), "handoff/inventory.md"),
    (("chat", "command", "suggest", "signed", "resource_pack", "resourcepack", "cookie", "configuration", "login"), "handoff/chat.md"),
    (("vehicle", "boat", "ride", "mount", "passenger", "entity", "interact", "attack", "minecart", "horse", "camel"), "handoff/entities.md"),
    (("use_item", "useitem", "player_action", "playeraction", "swing", "block", "pick", "hit", "dig", "place", "light"), "handoff/interact.md"),
    (("keep_alive", "chunk", "ping", "pong", "transfer", "driver", "frame"), "handoff/driver.md"),
]


def handoff_for(sig, msg=""):
    text = (sig + " " + msg).lower()
    notes = [note for words, note in HANDOFF_HINTS if any(w in text for w in words)]
    return notes or ["handoff/interact.md", "handoff/entities.md"]


def make_worktree(name, base, log):
    WORKTREES.mkdir(parents=True, exist_ok=True)
    path = WORKTREES / name
    branch = f"loop/{name}"
    if path.exists():
        git("worktree", "remove", "--force", str(path), check=False)
    git("branch", "-D", branch, check=False)
    git("worktree", "add", "-b", branch, str(path), base)
    (path / "ref").symlink_to(ROOT / "ref")
    log(f"fix: worktree {path} on branch {branch} from {base}")
    return path, branch


def remove_worktree(path, branch=None, delete_branch=False):
    git("worktree", "remove", "--force", str(path), check=False)
    if delete_branch and branch:
        git("branch", "-D", branch, check=False)


def brief(cluster, tapes, minimal, base_sha, land, tree, notes, cfg, failing_verify_cmd, versions):
    """The prompt a fix agent gets. No secrets, no credentials: only repo paths and the evidence."""
    lines = [
        f"You are a fix agent for golem (a from-scratch headless Minecraft client in Rust for 26.1.2/26.2/26.3 whose",
        f"serverbound traffic must be byte-identical to the vanilla client). You work ONLY in this git worktree:",
        f"  {tree}   (branch {cluster['branch']}, based on {land} at {base_sha[:12]})",
        "",
        "## The failure",
        f"New tapes recorded from the REAL vanilla client fail golem-verify with the same first divergence.",
        f"Signature: {cluster['sig']}   versions: {', '.join(cluster['versions'])}   scripts: {', '.join(cluster['scripts'])}",
        f"Re-recording confirmed it is not real-client variance: {cluster.get('evidence', 'same first diff on both recordings')}.",
        "",
        "First divergence (golem-verify --quiet):",
        "```",
        cluster["first_diff"][:3000],
        "```",
        "Failing tapes (absolute paths; the tapes are git-ignored and NOT inside your worktree; never modify them):",
        *[f"  {t}" for t in tapes],
    ]
    if minimal:
        lines += ["Shortest failing prefix of the script (same divergence, shorter tape):", *[f"  {t}" for t in minimal]]
    lines += [
        "The script next to each tape (same name, .jsonl) is what drove the real client (format: lab/SCRIPTS.md).",
        "",
        "## Commands",
        "```sh",
        "export PATH=~/.cargo/bin:$PATH",
        f"CARGO_TARGET_DIR={FIX_TARGET} heavy cargo build --release -p golem-verify",
        failing_verify_cmd,
        f"{FIX_TARGET}/release/golem-verify --quiet --all <tape>     # keep going past the first divergence",
        "python3 lab/tapetool.py dump <tape> --from N --to M --no-frames   # what the real client did around tick N",
        "```",
        "Read first: crates/client/ARCHITECTURE.md, recorder/TAPE.md, lab/SCRIPTS.md, and " + ", ".join(notes) + " (traps and commands).",
        "",
        "## Rules (hard)",
        "* Port literally from the decompiled vanilla source in ref/src/<version>/ (symlinked into this worktree). Never guess",
        "  vanilla behaviour, never approximate, never special-case a tape. If the source does not settle it, stop and say so.",
        "* Every resource-hungry command (cargo build/test/run, java, javac, gradle, the golem-verify binary over many tapes)",
        "  goes through the job queue: `heavy <command>` or `heavy bash -c '...'`. It may wait; do not work around it.",
        "* Do NOT weaken the verifier, add masks or tolerances, or edit crates/verify/, recorder/, lab/record, lab/sandbox/,",
        "  any tape, golden data (**/golden/**, crates/*/data/**), or tools/loop/. Such a change is rejected and sent to a human.",
        "* Do not edit " + ", ".join(cfg["land"].get("held") or ["(none)"]) + " (another agent works there right now; a fix needing it is flagged for a human).",
        "* Do not run lab/record or boat, do not start Minecraft clients or servers, do not push, do not touch the main checkout",
        f"  ({ROOT}) or any other worktree. Do not spawn subagents.",
        "* No secrets or credentials anywhere.",
        "",
        "## Done means",
        "1. The failing tapes above pass with golem-verify built from this worktree.",
        f"2. All the existing tapes still pass: `python3 tools/loop/golem-loop gate --tree . --base {base_sha[:12]} --tests touched --target {FIX_TARGET}`",
        f"   replays every tape in {ROOT}/lab/tapes/<version>/ ({', '.join(versions)}) and runs cargo test for the crates you touched.",
        "3. Commit your change on this branch (explicit paths, `git commit -m ... -- <paths>`, never `git add -A`), with a message",
        "   that says what vanilla does (cite the ref/src file and method) and ends with the line",
        "   `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.",
        "The loop re-runs the gate itself and lands the commit only if it passes. If you cannot fix it within the rules, make",
        "no commit and end with a short explanation of what you found (it goes to the open queue for a human).",
    ]
    return "\n".join(lines) + "\n"


def run_agent(prompt, tree, cap_usd, cfg, log_path, log):
    """claude -p in the worktree. Returns {"cost", "turns", "result", "status"}. Cost is the CLI's
    total_cost_usd; if the run had to be killed (wall time) and reported nothing, the cap is assumed."""
    a = cfg["agents"]
    cmd = ["claude", "-p", "--model", a["model"], "--max-turns", str(a["max_turns"]), "--max-budget-usd", f"{cap_usd:.2f}",
           "--output-format", "json", "--permission-mode", "bypassPermissions", "--no-session-persistence",
           "--strict-mcp-config", "--disallowedTools", "Agent", "Task", "Workflow", "WebSearch", "WebFetch",
           "Bash(git push:*)", "Bash(boat:*)", "Bash(lab/record:*)"]
    e = env()
    e["CARGO_TARGET_DIR"] = str(FIX_TARGET)
    wall = a["wall_minutes_per_agent"] * 60
    out_path = Path(log_path).with_suffix(".json")
    t0 = time.time()
    with open(out_path, "w") as out, open(log_path, "a") as err:
        p = subprocess.Popen(cmd, cwd=tree, stdin=subprocess.PIPE, stdout=out, stderr=err, env=e, text=True, start_new_session=True)
        p.stdin.write(prompt)
        p.stdin.close()
        status = "done"
        while p.poll() is None:
            if time.time() - t0 > wall:
                log(f"fix: agent over its wall time ({a['wall_minutes_per_agent']} min), stopping it")
                os.killpg(p.pid, signal.SIGTERM)
                try:
                    p.wait(timeout=60)
                except subprocess.TimeoutExpired:
                    os.killpg(p.pid, signal.SIGKILL)
                status = "killed"
                break
            time.sleep(5)
    res = {"status": status, "seconds": round(time.time() - t0), "cost": None, "turns": None, "result": ""}
    try:
        j = json.loads(out_path.read_text())
        res.update(cost=j.get("total_cost_usd"), turns=j.get("num_turns"), result=(j.get("result") or "")[-4000:],
                   subtype=j.get("subtype"), is_error=j.get("is_error"))
    except (OSError, json.JSONDecodeError):
        pass
    if res["cost"] is None:
        res["cost"] = float(cap_usd)  # unknown: count the whole cap
        res["cost_estimated"] = True
    return res
