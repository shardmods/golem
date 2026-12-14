#!/usr/bin/env python3
"""Lists, for every block / item class of a version, the interaction methods each Java class in its
class chain declares (what crates/client/src/interact/{blocks,items} must port).

    python3 -I crates/client/golden/java_methods.py 26.2 [classes.txt] > crates/client/golden/java_methods_26.2.txt

classes.txt is the output of `cargo run -p golem-client --example data_probe -- classes`; without it
every class under world/level/block and world/item is listed.
Output lines: `B|I <class> <parent> <method>:<lines> ...` for every class in a chain (abstract ones too).
"""
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "..")
BLOCK_METHODS = {
    "getStateForPlacement": r"BlockState getStateForPlacement\(final BlockPlaceContext",
    "canBeReplaced": r"boolean canBeReplaced\(final BlockState state, final BlockPlaceContext",
    "canSurvive": r"boolean canSurvive\(final BlockState",
    "updateShape": r"BlockState updateShape\(",
    "setPlacedBy": r"void setPlacedBy\(",
    "useWithoutItem": r"InteractionResult useWithoutItem\(",
    "useItemOn": r"InteractionResult useItemOn\(",
    "getSignal": r"int getSignal\(final BlockState",
    "getDirectSignal": r"int getDirectSignal\(final BlockState",
    "ownSignal": r"int ownSignal\(final BlockState",
}
ITEM_METHODS = {
    "use": r"InteractionResult use\(final Level",
    "useOn": r"InteractionResult useOn\(final UseOnContext",
    "getUseDuration": r"int getUseDuration\(final ItemStack",
    "updatePlacementContext": r"BlockPlaceContext updatePlacementContext\(",
    "getPlacementState": r"BlockState getPlacementState\(",
    "canPlace": r"boolean canPlace\(",
    "placeBlock": r"boolean placeBlock\(",
    "mustSurvive": r"boolean mustSurvive\(",
    "releaseUsing": r"boolean releaseUsing\(",
    "finishUsingItem": r"ItemStack finishUsingItem\(",
}


def index(base):
    out = {}
    for d, _, files in os.walk(base):
        for f in files:
            if f.endswith(".java"):
                out.setdefault(f[:-5], os.path.join(d, f))
    return out


def method_lines(src, pattern):
    m = re.search(r"^   [^\n]*" + pattern, src, re.M)
    if not m:
        return None
    # count lines to the closing "   }" at the method's indentation
    start = src.rfind("\n", 0, m.start()) + 1
    end = src.find("\n   }\n", m.end())
    return src[start:end].count("\n") + 2 if end >= 0 else 1


def parent_of(src, name):
    m = re.search(r"class " + name + r"\b(?:<[^>{]*>)?\s+extends\s+([A-Za-z0-9_.]+)", src)
    return m.group(1).split(".")[-1] if m else "-"


def main():
    ver = sys.argv[1] if len(sys.argv) > 1 else "26.2"
    src_root = os.path.join(ROOT, "ref", "src", ver, "net", "minecraft", "world")
    blocks = index(os.path.join(src_root, "level", "block"))
    items = index(os.path.join(src_root, "item"))
    want = {"B": None, "I": None}
    if len(sys.argv) > 2:
        want = {"B": set(), "I": set()}
        for line in open(sys.argv[2]):
            p = line.split()
            if len(p) >= 2 and p[0] in ("B", "I"):
                want[p[0]].add(p[1])
    for kind, idx, methods, stop in (("B", blocks, BLOCK_METHODS, {"Block", "BlockBehaviour"}), ("I", items, ITEM_METHODS, {"Item"})):
        names = sorted(want[kind]) if want[kind] is not None else sorted(idx)
        done = set()
        for name in names:
            cls = name
            while cls and cls not in done and cls not in stop and cls in idx:
                done.add(cls)
                src = open(idx[cls], encoding="utf-8").read()
                parent = parent_of(src, cls)
                found = []
                for meth, pat in methods.items():
                    n = method_lines(src, pat)
                    if n:
                        found.append(f"{meth}:{n}")
                concrete = "concrete" if (want[kind] is None or cls in want[kind]) else "abstract"
                print(f"{kind} {cls} {parent} {concrete} {' '.join(found)}".rstrip())
                cls = parent


main()
