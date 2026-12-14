"""Where things live. ROOT is the main checkout even when this code runs from a worktree."""
import os
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOOP = HERE.parent


def _main_root():
    try:
        common = subprocess.run(["git", "-C", str(LOOP), "rev-parse", "--path-format=absolute", "--git-common-dir"],
                                capture_output=True, text=True, check=True).stdout.strip()
        return Path(common).parent
    except Exception:
        return LOOP.parent.parent


ROOT = Path(os.environ.get("GOLEM_LOOP_ROOT") or _main_root())
STATE = Path(os.environ.get("GOLEM_LOOP_STATE") or ROOT / "tools" / "loop" / "state")
WORKTREES = Path(os.environ.get("GOLEM_LOOP_WORKTREES") or ROOT.parent / "golem-worktrees")
TARGET = Path(os.environ.get("GOLEM_LOOP_TARGET") or ROOT / "target-loop")
# fix worktrees share one target dir for dependency reuse (one fix runs at a time)
FIX_TARGET = Path(os.environ.get("GOLEM_LOOP_FIX_TARGET") or ROOT / "target-loop-fix")
TAPES = ROOT / "lab" / "tapes"
STAGING = TAPES / "_loop"
SCRIPTS_OUT = ROOT / "lab" / "scripts" / "loop"
HEAVY = os.environ.get("GOLEM_LOOP_HEAVY") or str(Path.home() / ".local" / "bin" / "heavy")
CARGO_BIN = str(Path.home() / ".cargo" / "bin")


def env():
    """Environment for subprocesses: cargo on PATH."""
    e = dict(os.environ)
    if CARGO_BIN not in e.get("PATH", ""):
        e["PATH"] = CARGO_BIN + ":" + e.get("PATH", "")
    return e
