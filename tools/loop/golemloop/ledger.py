"""The persistent ledger (one JSON object per line) and the budget decisions made from it.

Events (all carry "t", epoch seconds):
  {"kind": "boat", "n": 3, "cycle": ..., "purpose": "record"}     sandbox starts, written BEFORE starting
  {"kind": "agent_start", "id": ..., "cap": 10.0, "cluster": ...} a fix agent, counted at its cap until it ends
  {"kind": "agent_end", "id": ..., "cost": 3.21, "turns": 40}      its measured cost (from the CLI's JSON result)
  {"kind": "cycle", ...}                                           the per-cycle report line
Windows are rolling: 24 h and (for boat) 1 h. A crash between "start" and "end" leaves the
reservation in place, so the budget errs toward spending less.
"""
import fcntl
import json
import time
from pathlib import Path

DAY = 24 * 3600
HOUR = 3600


class Ledger:
    def __init__(self, path, clock=time.time):
        self.path = Path(path)
        self.clock = clock

    def append(self, kind, **fields):
        ev = {"t": round(self.clock(), 3), "kind": kind, **fields}
        self.path.parent.mkdir(parents=True, exist_ok=True)
        with open(self.path, "a") as f:
            fcntl.flock(f, fcntl.LOCK_EX)
            f.write(json.dumps(ev, sort_keys=True) + "\n")
            f.flush()
            fcntl.flock(f, fcntl.LOCK_UN)
        return ev

    def events(self, since=None):
        if not self.path.exists():
            return []
        out = []
        for line in self.path.read_text().splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                ev = json.loads(line)
            except json.JSONDecodeError:
                continue  # a torn last line from a crash: ignore
            if since is None or ev.get("t", 0) >= since:
                out.append(ev)
        return out

    # ------------------------------------------------------------------ usage
    def boat_starts(self, window):
        since = self.clock() - window
        return sum(int(e.get("n", 0)) for e in self.events(since) if e["kind"] == "boat")

    def agents(self, window=DAY):
        since = self.clock() - window
        return [e for e in self.events(since) if e["kind"] == "agent_start"]

    def dollars(self, window=DAY):
        """Measured cost of agents started in the window; an agent with no end counts at its cap."""
        since = self.clock() - window
        evs = self.events(since)
        ended = {e["id"]: float(e.get("cost") or 0.0) for e in self.events() if e["kind"] == "agent_end"}
        return round(sum(ended.get(e["id"], float(e.get("cap", 0.0))) for e in evs if e["kind"] == "agent_start"), 4)


class Budget:
    """Answers "may I spend this?" from the ledger and budget.toml. Returns (ok, reason)."""

    def __init__(self, ledger, cfg):
        self.ledger = ledger
        self.cfg = cfg

    def boat_room(self):
        b = self.cfg["boat"]
        day = b["starts_per_24h"] - self.ledger.boat_starts(DAY)
        hour = b["starts_per_hour"] - self.ledger.boat_starts(HOUR)
        return max(0, min(day, hour))

    def may_start_boats(self, n, account=None):
        """account: the parsed `boat limits --json` (None = not checked, e.g. in tests)."""
        b = self.cfg["boat"]
        day_used, hour_used = self.ledger.boat_starts(DAY), self.ledger.boat_starts(HOUR)
        if day_used + n > b["starts_per_24h"]:
            return False, f"boat cap: {day_used} + {n} starts > {b['starts_per_24h']} per rolling 24h"
        if hour_used + n > b["starts_per_hour"]:
            return False, f"boat cap: {hour_used} + {n} starts > {b['starts_per_hour']} per rolling hour"
        if account is not None:
            ok, why = account_allows(account, n, b["account_reserve"])
            if not ok:
                return False, why
        return True, ""

    def reserve_boats(self, n, **fields):
        return self.ledger.append("boat", n=n, **fields)

    def agent_cap(self):
        """Dollar cap for the next agent, or (0, reason) if none may start."""
        a = self.cfg["agents"]
        started = len(self.ledger.agents(DAY))
        if started >= a["per_24h"]:
            return 0.0, f"agent cap: {started} fix agents in the last 24h (max {a['per_24h']})"
        left = round(a["dollars_per_24h"] - self.ledger.dollars(DAY), 2)
        if left < 1.0:
            return 0.0, f"dollar cap: ${self.ledger.dollars(DAY):.2f} spent of ${a['dollars_per_24h']} in the last 24h"
        return min(float(a["dollars_per_agent"]), left), ""


def account_allows(limits, n, reserve):
    """The account-wide check (shared with other work). Never lets a start cost money."""
    starts = limits.get("starts") or {}
    day = (starts.get("day") or {}).get("remaining")
    hour = (starts.get("hour") or {}).get("remaining")
    if limits.get("canStart") is False:
        return False, f"boat account cannot start sandboxes: {limits.get('startBlockedReason') or limits.get('blockedReason')}"
    if float(limits.get("nextStartDollars") or 0) > 0:
        return False, "boat: the next start would be billed (paid extra starts); refusing"
    if day is None or hour is None:
        return False, "boat limits: could not read remaining starts"
    if day - n < reserve:
        return False, f"boat account: {day} daily starts left, need {n} + reserve {reserve} for other work"
    if hour - n < 0:
        return False, f"boat account: {hour} starts left this hour, need {n}"
    return True, ""
