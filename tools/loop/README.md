# golem-loop: the unattended improvement loop

One command runs one cycle: **generate** new seeded scripts, **record** them with the real client
on all three versions, **verify** golem against the new tapes, **triage** the failures, **dispatch**
a fix agent per failure cluster, **gate and land** accepted fixes, and **report**. Stdlib Python
only; caps from `budget.toml`, enforced from a persistent ledger.

```sh
tools/loop/golem-loop run --dry-run       # generate + plan: no sandboxes, no agents
tools/loop/golem-loop run --no-fix        # record + verify + triage only
tools/loop/golem-loop run                 # the whole cycle
tools/loop/golem-loop gate                # the regression gate: run this before pushing
tools/loop/golem-loop fix                 # fix agents for the open clusters only (no recording)
tools/loop/golem-loop budget              # what is left of today's caps (and the boat account)
tools/loop/golem-loop open                # the open queue (clusters not fixed yet)
tools/loop/golem-loop sweep               # delete leftover sandboxes the loop created, nothing else
tools/loop/golem-loop gen --seed 100042   # print one generated script
python3 -m unittest discover -s tools/loop/tests -v    # unit tests (no network, no builds)
```

Useful `run` options: `--scripts N`, `--max-boat-starts N` and `--max-agents N` (per-cycle caps on
top of the budget), `--agent-dollars X`, `--family rich|stations|redstone|mounts|plain`,
`--base REF` (the golem the tapes are verified against, default `main`), `--land BRANCH` (where
fixes and scripts land, default = base), `--reuse CYCLE` (verify an earlier cycle's tapes again
instead of recording), `--wall-minutes M`.

## The regression gate

`tools/loop/golem-loop gate` builds `golem-verify` (`CARGO_TARGET_DIR=target-loop`), replays every
tape in `lab/tapes/{26.1.2,26.2,26.3}/` (the gated corpus: one `heavy` job, about 40 s for 271
tapes), and runs `cargo test --workspace` (about 2 min); it exits non-zero on any failure.
**Run it before pushing.** `--tests touched --base main` tests only the crates a branch touched,
`--tree DIR` gates another checkout, extra tape paths after the options must pass too. The fix
gate in step 6 is the same code.

## What a cycle does

1. **Generate** (`golemloop/generate.py`): `scripts` new scripts (default 6), each a pure function of
   (seed, generator version `g1`, coverage snapshot). Seeds come from `state/seeds.json` (start
   100000, never reused); a script whose content already exists anywhere under `lab/scripts/` is
   skipped. Families: `rich` (course + generated scene, mobs, kit), `stations` (menu blocks around
   the player), `redstone` (pistons, observers, lamps, dispensers with switches), `mounts` (saddled,
   tamed and baby mounts, villagers, boats, minecarts), `plain` (plain fuzz, survival/creative/
   adventure, effects). The **coverage ledger** (`golemloop/coverage.py`, cached in
   `state/coverage-cache.json`) counts, over the passing corpus, worlds, families, step kinds,
   blocks, entities, items, game modes, effects (from the scripts) and serverbound/clientbound
   packet types, screens and GUI actions (from the tapes). Families and features with fewer
   passing tapes get proportionally more weight. The snapshot used is saved in the cycle dir.
2. **Record** (`golemloop/record.py`): one `lab/record` batch over all (script, version) jobs, on at
   most `max_sandboxes_per_batch` boat sandboxes forked from `golem-lab-base` (lab/record's own
   flow). Sandboxes are named `golem-loop-<cycle>-<k>` and their ids written to
   `state/sandboxes.txt` as soon as they exist; `sweep` deletes exactly those (prefix or listed id)
   at cycle start, after every batch and at the end, also on errors. Tapes go to the staging dir
   `lab/tapes/_loop/<cycle>/<version>/` (git-ignored, outside the gated corpus). If boat itself is
   unreachable and a local lab install exists (`local_lab`, built with
   `LAB=~/.cache/golem-lab python3 lab/setup/install.py jdk` / `version 26.1.2 26.2 26.3` and
   `lab/sandbox/mkworld.sh`), jobs run locally one at a time through `heavy`. A budget cap never
   triggers the fallback: it stops the cycle.
3. **Verify**: `golem-verify` is built from `--base` in a detached worktree
   (`../golem-worktrees/loop-base`, so other agents' uncommitted edits in the shared checkout never
   leak in) and run over the new tapes in one `heavy` job.
4. **Triage** (`golemloop/triage.py`): each failure gets a signature from its earliest divergence
   (`packet:<Type>:<differing fields>`, `extra:<Type>`, `missing:<Type>`, `state:<parts>`,
   `gui:...`, `error:...`; numbers stripped). Every failing script is re-recorded once (one more
   small batch) together with a **cut** copy: the fuzz step shortened to the divergence tick + 40
   (the generator's `note` "fuzz-start" marks where fuzzing began; the fuzzer's choices depend only
   on seed, tick and screen, so the cut replays the same play). Same signature on the re-recording
   = **real**; a pass or another signature = **flaky** (real-client variance; reported, not
   dispatched). The cut tape, if it fails the same way, is handed to the fix agent as the shortest
   failing prefix. Real failures are clustered by signature across scripts and versions (the
   cluster lists its versions), so one cause = one work item. Clusters persist in
   `state/clusters.json`.
5. **Fix** (`golemloop/fix.py`): per open cluster (largest first), while the caps allow, a headless
   `claude -p --model claude-opus-5-5 --max-turns N --max-budget-usd X --output-format json
   --permission-mode bypassPermissions --strict-mcp-config` run in its own worktree
   `../golem-worktrees/loop-<cycle>-<cluster>` on branch `loop/loop-<cycle>-<cluster>`, with `ref/`
   symlinked in. Subagents, web tools, `git push`, `boat` and `lab/record` are disallowed. The brief
   (saved as `state/cycles/<cycle>/brief-<cluster>.md`) has the failing tapes (absolute paths),
   the first diff, the matching handoff notes and the rules: port literally from `ref/src/<ver>`,
   everything heavy through `heavy`, never weaken the verifier, add masks or edit tapes, commit with
   explicit paths. Cost is the CLI's `total_cost_usd`; a run killed at its wall time counts at its
   cap.
6. **Gate and land**: the fix is **flagged for a human** (never landed; branch kept) if its diff
   touches anything in `land.protected` (verifier, recorder, tapes, golden data, lab recording
   code, the loop itself) or `land.held` (paths another agent works in), or if any tape file
   changed. Otherwise the gate runs in the worktree: the cluster's tapes (both recordings) must
   pass, every corpus tape on all three versions must pass, `cargo test` for the touched crates
   must pass. Accepted: rebased onto the land branch if it moved (and gated again), then
   fast-forwarded into it as ordinary commits. Rejected: attempt counted; after
   `max_attempts_per_cluster` the cluster is `exhausted` and stays in the open queue. Passing new
   tapes join `lab/tapes/<version>/`, their scripts are committed under `lab/scripts/loop/`.
7. **Report**: one `cycle` line in `state/ledger.jsonl`, `state/cycles/<cycle>/report.md` and
   `report.json`, and `state/OPEN.md` (every unfixed cluster with its evidence).

## Budget (`budget.toml`)

All windows are rolling and read from `state/ledger.jsonl`, so several runs on one day share them.
Boat starts are written to the ledger *before* the sandboxes start; an agent counts at its cap
until its measured cost is written. Defaults: 120 boat starts per 24 h, 40 per hour, and at least
30 of the account's own remaining daily starts left for other work (checked with `boat limits`
before every batch; a start that `boat limits` says would be billed is refused, so paid extra
starts are never used); 4 fix agents and $25 per 24 h, $10, 200 turns and 120 min per agent, 2
attempts per cluster; 360 min per cycle. A cycle that hits a cap stops cleanly, sweeps, and
reports which cap.

## Running it daily

Not installed anywhere; turning it on is your decision. The command (detached, so a closed
terminal cannot skip the sandbox cleanup; one cycle a day fits the default caps):

```sh
cd ~/Coding/golem && setsid nohup tools/loop/golem-loop run >> tools/loop/state/daily.log 2>&1 < /dev/null &
```

e.g. as a crontab line `30 3 * * * cd ~/Coding/golem && tools/loop/golem-loop run >> tools/loop/state/daily.log 2>&1`.
Read `tools/loop/state/OPEN.md` and the last `report.md` afterwards; `git log --author` /
`git log --grep "cycle "` shows what landed. Accepted fixes land on local `main` only; nothing is
pushed.

## Known weaknesses

* **Triage by re-recording under-reports.** A failure whose re-recording passes (or fails
  differently) is filed as real-client variance and not dispatched, but the first tape is still a
  genuine vanilla recording golem does not match. On the first real cycle two such failures had
  the same signature on 26.1.2 and 26.2 (`MovePlayerPos` with golem reporting a collision), which
  looks like a real bug whose trigger depends on timing. They are listed at the end of `OPEN.md`;
  a human (or a later rule, e.g. "same signature on two versions = real") should pick them up.
* Signatures use the first divergence only; two causes that both first show as, say,
  `packet:MovePlayerPos:x,z` share a cluster, and one cause that shows differently per version
  splits into several.
* The cut repro only shortens the fuzz step; it never removes setup steps.
* A fix agent that needs a held or protected path (e.g. `crates/sim` while another agent owns it)
  can only be flagged, not landed.
* The local recording fallback is implemented but has not been run: there is no local lab install
  on this machine yet.
* Generator families are hand-written; coverage only reweights within them. Features no family can
  produce (e.g. sign editing, beacon payment, trading clicks beyond what the fuzzer stumbles on)
  stay uncovered until a family is added (bump `GEN_VERSION` when changing the generator).

## Files

| path | what |
|------|------|
| `golem-loop` | entry point |
| `budget.toml` | caps and land policy |
| `golemloop/cycle.py` | one cycle, the report and the open queue |
| `golemloop/generate.py`, `coverage.py` | script generator and coverage ledger |
| `golemloop/record.py` | lab/record on boat, the sweep, the local fallback |
| `golemloop/triage.py` | verify-output parsing, signatures, clusters, script cutting |
| `golemloop/fix.py` | worktrees, the brief, the `claude -p` run |
| `golemloop/gate.py` | the gate and the accept/reject/flag decision |
| `golemloop/ledger.py` | ledger and budget |
| `tests/test_loop.py` | unit tests |
| `state/` (git-ignored) | ledger, clusters, seeds, sandboxes.txt, cycles/, OPEN.md, gate logs |
