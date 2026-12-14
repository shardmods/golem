#!/usr/bin/env python3
"""Model benchmark helper: replaces the bodies of functions in one already-ported, golden-tested
file with `todo!()`, so the port can be redone from the Java source and scored by the existing
golden tests.

    bench/strip.py easy|medium|hard      (run from the repository root)

  easy    crates/math/src/direction.rs   Direction / Axis / AxisCycle helpers   gate: cargo test -p golem-math
  medium  crates/item/src/hash.rs        HashOps (component hashing)            gate: cargo test -p golem-item
  hard    crates/sim/src/fluid.rs        fluid height, flow and pushing         gate: cargo test -p golem-sim
  xhard   crates/sim: collision.rs, player/entity.rs, player/living.rs (comments removed too)   gate: cargo test -p golem-sim
"""
import re, sys

TASKS = {
    "easy": ("crates/math/src/direction.rs", None),
    "medium": ("crates/item/src/hash.rs", {"hash", "from_nbt", "hash_str", "build", "unwrap_list_element"}),
    "hard": ("crates/sim/src/fluid.rs", None),
    # Round 2: three files at once, doc comments removed as well (no hints about which Java
    # method each function ports).
    "xhard": (["crates/sim/src/collision.rs", "crates/sim/src/player/entity.rs", "crates/sim/src/player/living.rs"], None),
}


def skip_noncode(s, i):
    """If s[i:] starts a comment, string or char literal, return the index just past it, else i."""
    if s.startswith("//", i):
        j = s.find("\n", i)
        return len(s) if j < 0 else j
    if s.startswith("/*", i):
        depth, j = 1, i + 2
        while j < len(s) and depth:
            if s.startswith("/*", j):
                depth += 1; j += 2
            elif s.startswith("*/", j):
                depth -= 1; j += 2
            else:
                j += 1
        return j
    if s[i] == '"':
        j = i + 1
        while j < len(s) and s[j] != '"':
            j += 2 if s[j] == "\\" else 1
        return j + 1
    m = re.match(r"r(#*)\"", s[i:])
    if m and (i == 0 or not (s[i - 1].isalnum() or s[i - 1] == "_")):
        end = s.find('"' + m.group(1), i + len(m.group(0)))
        return end + 1 + len(m.group(1))
    if s[i] == "'":
        m = re.match(r"'(\\.[^']*|[^'\\])'", s[i:])
        if m:
            return i + len(m.group(0))
    return i


def match_brace(s, i):
    """s[i] == '{' -> index of the matching '}'."""
    depth = 0
    while i < len(s):
        j = skip_noncode(s, i)
        if j != i:
            i = j
            continue
        if s[i] == "{":
            depth += 1
        elif s[i] == "}":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    raise SystemExit("unbalanced braces")


def strip(src, only):
    tests = src.find("#[cfg(test)]")
    out, i, n = [], 0, 0
    fn_re = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
    while i < len(src):
        j = skip_noncode(src, i)
        if j != i:
            out.append(src[i:j]); i = j
            continue
        m = fn_re.match(src, i)
        if m and (tests < 0 or i < tests) and (only is None or m.group(1) in only):
            # find the body's opening brace (skipping the signature; a ';' first means no body)
            k = m.end()
            while src[k] not in "{;":
                k2 = skip_noncode(src, k)
                k = k2 if k2 != k else k + 1
            if src[k] == "{":
                end = match_brace(src, k)
                out.append(src[i:k] + '{\n        todo!("benchmark: port this from the Java source")\n    }')
                i = end + 1
                n += 1
                continue
        out.append(src[i]); i += 1
    return "".join(out), n


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in TASKS:
        raise SystemExit(__doc__)
    paths, only = TASKS[sys.argv[1]]
    drop_docs = isinstance(paths, list)
    for path in paths if drop_docs else [paths]:
        src = open(path).read()
        if "benchmark: port this" in src:
            raise SystemExit(f"{path} is already stripped")
        new, n = strip(src, only)
        if drop_docs:
            new = "\n".join(l for l in new.split("\n") if not l.lstrip().startswith(("///", "//!", "//")))
        open(path, "w").write(new)
        print(f"stripped {n} function bodies in {path}")


if __name__ == "__main__":
    main()
