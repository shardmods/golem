"""budget.toml -> a plain dict with defaults filled in."""
import copy
import tomllib
from pathlib import Path

from .paths import LOOP

DEFAULTS = {
    "boat": {"starts_per_24h": 120, "starts_per_hour": 40, "account_reserve": 30, "max_sandboxes_per_batch": 3, "machine_type": "default"},
    "agents": {"per_24h": 4, "dollars_per_24h": 25.0, "dollars_per_agent": 10.0, "max_turns": 200, "wall_minutes_per_agent": 120,
               "model": "claude-opus-5-5", "max_attempts_per_cluster": 2},
    "cycle": {"wall_minutes": 360, "scripts": 6, "versions": ["26.1.2", "26.2", "26.3"]},
    "recording": {"local_fallback": True, "local_lab": "~/.cache/golem-lab"},
    "land": {"protected": ["crates/verify/**", "recorder/**", "lab/tapes/**", "*.tape", "**/*.tape", "**/golden/**",
                           "crates/*/data/**", "golem/src/data/**", "lab/record", "lab/sandbox/**", "lab/worlds/**",
                           "lab/setup/**", "tools/loop/**"],
             "held": []},
}


def load(path=None):
    cfg = copy.deepcopy(DEFAULTS)
    p = Path(path) if path else LOOP / "budget.toml"
    if p.exists():
        with open(p, "rb") as f:
            user = tomllib.load(f)
        for sect, vals in user.items():
            if isinstance(vals, dict):
                cfg.setdefault(sect, {}).update(vals)
            else:
                cfg[sect] = vals
    return cfg
