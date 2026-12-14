"""The regression gate, and the accept/reject decision for a fix.

gate: build golem-verify from a tree, replay every tape of the gated corpus (lab/tapes/<version>/
for each version) plus any extra tapes, run the tests. Everything heavy goes through `heavy`.
decide: pure function from the gate's facts to accept / reject / flag (unit-tested).
"""
import fnmatch
import re
import subprocess
import time
import tomllib
from pathlib import Path

from .paths import HEAVY, ROOT, TAPES, env
from .triage import parse_verify


def corpus_tapes(versions):
    out = []
    for v in versions:
        out += sorted(str(p) for p in (TAPES / v).glob("*.tape"))
    return out


def tape_manifest():
    """Every tape under lab/tapes with (size, mtime_ns): the gate checks that no fix touched one."""
    return {str(p): (p.stat().st_size, p.stat().st_mtime_ns) for p in TAPES.rglob("*.tape")}


def manifest_changes(before, after):
    changed = [p for p in before if p not in after or after[p] != before[p]]
    return sorted(changed)


def matches(path, patterns):
    return [pat for pat in patterns if fnmatch.fnmatch(path, pat)]


def classify_paths(paths, protected, held):
    prot = sorted(p for p in paths if matches(p, protected))
    hold = sorted(p for p in paths if p not in prot and matches(p, held))
    return prot, hold


def packages_for(paths, tree):
    """Cargo packages owning the changed files (the nearest Cargo.toml with a [package])."""
    pkgs = set()
    tree = Path(tree)
    for p in paths:
        d = (tree / p).parent
        while d != tree and d != d.parent:
            ct = d / "Cargo.toml"
            if ct.exists():
                try:
                    data = tomllib.loads(ct.read_text())
                except Exception:
                    break
                if "package" in data:
                    pkgs.add(data["package"]["name"])
                    break
            d = d.parent
    return sorted(pkgs)


def decide(facts):
    """facts: {
         "changed": [paths], "protected": [paths], "held": [paths], "tapes_modified": [paths],
         "build_ok": bool, "new_failing": {tape: passed?}, "corpus_failed": [tapes], "corpus_count": int,
         "tests_ok": bool }
    -> (verdict, reason), verdict in "accept", "reject", "flag".
    flag = needs a human (touches verifier/recorder/tapes/golden data/held paths); never landed."""
    if not facts.get("changed"):
        return "reject", "no change"
    if facts.get("tapes_modified"):
        return "flag", "tape files were modified: " + ", ".join(facts["tapes_modified"][:5])
    if facts.get("protected"):
        return "flag", "touches protected paths (verifier/recorder/tapes/golden data): " + ", ".join(facts["protected"][:8])
    if facts.get("held"):
        return "flag", "touches paths another agent holds: " + ", ".join(facts["held"][:8])
    if not facts.get("build_ok"):
        return "reject", "golem-verify does not build"
    nf = facts.get("new_failing") or {}
    still = sorted(t for t, ok in nf.items() if not ok)
    if not nf:
        return "reject", "no failing tape to check the fix against"
    if still:
        return "reject", f"{len(still)} of {len(nf)} target tapes still fail: " + ", ".join(Path(t).name for t in still[:5])
    if facts.get("corpus_failed"):
        return "reject", f"regression: {len(facts['corpus_failed'])} of {facts.get('corpus_count', '?')} corpus tapes fail: " + \
            ", ".join(facts["corpus_failed"][:5])
    if not facts.get("corpus_count"):
        return "reject", "the corpus is empty"
    if not facts.get("tests_ok"):
        return "reject", "cargo test failed"
    return "accept", f"{len(nf)} target tapes now pass, {facts['corpus_count']} corpus tapes pass, tests pass"


# ---------------------------------------------------------------------- running it
def heavy(cmd, cwd, log_path, timeout, extra_env=None):
    e = env()
    e.update(extra_env or {})
    with open(log_path, "a") as f:
        f.write(f"\n$ {' '.join(cmd)}  (in {cwd})\n")
        f.flush()
        r = subprocess.run([HEAVY, *cmd], cwd=cwd, stdout=f, stderr=subprocess.STDOUT, env=e, timeout=timeout)
    return r.returncode


def build_verifier(tree, target, log_path, timeout=7200):
    rc = heavy(["cargo", "build", "--release", "-p", "golem-verify"], tree, log_path, timeout, {"CARGO_TARGET_DIR": str(target)})
    return rc == 0, Path(target) / "release" / "golem-verify"


def run_verify(binary, tapes, log_path, timeout=7200):
    """All tapes in one heavy job. Returns parse_verify()'s dict."""
    if not tapes:
        return {}
    out = Path(log_path).with_suffix(".verify.txt")
    with open(out, "w") as f:
        subprocess.run([HEAVY, str(binary), "--quiet", *tapes], stdout=f, stderr=subprocess.STDOUT, env=env(), timeout=timeout, cwd=ROOT)
    return parse_verify(out.read_text())


def run_tests(tree, target, packages, log_path, timeout=7200):
    """packages: None = the whole workspace, [] = nothing to test."""
    if packages == []:
        return True
    args = ["--workspace"] if packages is None else [a for p in packages for a in ("-p", p)]
    rc = heavy(["cargo", "test", *args, "--no-fail-fast"], tree, log_path, timeout, {"CARGO_TARGET_DIR": str(target)})
    return rc == 0


def gate(tree, target, versions, log_path, extra_tapes=(), packages=None, log=print, skip_tests=False):
    """The full gate in `tree`. Returns facts for decide() plus a summary."""
    t0 = time.time()
    Path(log_path).parent.mkdir(parents=True, exist_ok=True)
    facts = {"build_ok": False, "corpus_failed": [], "corpus_count": 0, "new_failing": {}, "tests_ok": False}
    log(f"gate: building golem-verify in {tree}")
    ok, binary = build_verifier(tree, target, log_path)
    facts["build_ok"] = ok
    if not ok:
        log(f"gate: build FAILED (log {log_path})")
        return facts
    corpus = corpus_tapes(versions)
    log(f"gate: replaying {len(corpus)} corpus tapes + {len(extra_tapes)} target tapes")
    res = run_verify(binary, corpus + list(extra_tapes), log_path)
    facts["corpus_count"] = len(corpus)
    facts["corpus_failed"] = [t for t in corpus if not res.get(t, {}).get("passed")]
    facts["new_failing"] = {t: bool(res.get(t, {}).get("passed")) for t in extra_tapes}
    if skip_tests:
        facts["tests_ok"] = True
    else:
        log("gate: cargo test " + ("--workspace" if packages is None else " ".join(packages) or "(nothing touched)"))
        facts["tests_ok"] = run_tests(tree, target, packages, log_path)
    facts["seconds"] = round(time.time() - t0)
    log(f"gate: corpus {len(corpus) - len(facts['corpus_failed'])}/{len(corpus)} pass, "
        f"targets {sum(facts['new_failing'].values())}/{len(extra_tapes)} pass, tests {'ok' if facts['tests_ok'] else 'FAILED'} "
        f"({facts['seconds']}s)")
    return facts


def git(*args, cwd=ROOT, check=True):
    r = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if check and r.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)}: {r.stderr.strip()[-400:]}")
    return r.stdout


def changed_paths(tree, base):
    """Files the fix branch changes relative to base, committed or not (untracked included)."""
    names = set(git("diff", "--name-only", base, cwd=tree).split())
    names |= set(git("ls-files", "--others", "--exclude-standard", cwd=tree).split())
    return sorted(n for n in names if n and not re.match(r"^(ref|target[^/]*)(/|$)", n))
