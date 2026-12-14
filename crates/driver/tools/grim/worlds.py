"""World layouts for the GrimAC runs: copies of the lab's obstacle course side by side (so bots
replaying course tapes do not meet), and fenced pens that keep fuzzing bots bumping into each other.
"""
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
COURSE_SPACING = 128  # blocks along x between course copies (the preset spans x -48..47)

NUM = r"-?\d+(?:\.\d+)?"
TRIPLE = re.compile(rf"(?<![\w.~^-])({NUM})(\s+)({NUM})(\s+)({NUM})(?![\w.])")


def _shift_x(num: str, dx: int) -> str:
    return str(int(num) + dx) if "." not in num else f"{float(num) + dx:.10g}" if not num.endswith(".5") else f"{float(num) + dx:.1f}"


def shift_command(line: str, dx: int) -> str:
    """Move a console command's absolute positions by dx along x. `forceload add x1 z1 x2 z2`
    takes column pairs; every other command here takes x y z triples (fill, setblock, summon, tp,
    setworldspawn). Relative (~) and local (^) coordinates are left alone."""
    if dx == 0:
        return line
    w = line.split()
    if w[:2] == ["forceload", "add"] and len(w) >= 6:
        return " ".join(w[:2] + [str(int(w[2]) + dx), w[3], str(int(w[4]) + dx), w[5]] + w[6:])
    return TRIPLE.sub(lambda m: _shift_x(m.group(1), dx) + m.group(2) + m.group(3) + m.group(4) + m.group(5), line)


def preset_lines(preset: str):
    for line in (ROOT / "lab" / "worlds" / f"{preset}.cmds").read_text().splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            yield line


def course_copies(n: int):
    """Console commands that build n copies of the course, copy k shifted by k*COURSE_SPACING
    along x (copy 0 is the original at the world spawn). `forceload` lines are followed by a
    pause in the caller (blocks can only be placed once the area is loaded)."""
    for k in range(n):
        for line in preset_lines("course"):
            if line.startswith("setworldspawn") and k:
                continue
            yield shift_command(line, k * COURSE_SPACING)


def pens(n: int, per_row: int = 10, size: int = 5, spacing: int = 16, y: int = -60):
    """n glass pens of size x size blocks on a flat world (floor y-1 = grass), 3 blocks high, so
    the bots inside keep running into each other. Returns (commands, pen centres)."""
    cmds, centres = [], []
    for i in range(n):
        x0, z0 = (i % per_row) * spacing + 200, (i // per_row) * spacing + 200
        x1, z1 = x0 + size + 1, z0 + size + 1
        cmds.append(f"fill {x0} {y} {z0} {x1} {y + 2} {z1} minecraft:glass")
        cmds.append(f"fill {x0 + 1} {y} {z0 + 1} {x1 - 1} {y + 2} {z1 - 1} minecraft:air")
        centres.append((x0 + (size + 2) / 2, y, z0 + (size + 2) / 2))
    xs = [c[0] for c in centres]
    zs = [c[2] for c in centres]
    cmds.insert(0, f"forceload add {int(min(xs)) - 8} {int(min(zs)) - 8} {int(max(xs)) + 8} {int(max(zs)) + 8}")
    return cmds, centres


if __name__ == "__main__":
    for l in [shift_command(x, 128) for x in ["fill -1 -60 3 1 -60 4 minecraft:stone_slab", "forceload add -48 -16 47 95", "tp golem 0.5 -60 1.5 0 0",
                                               "summon minecraft:zombie 3 -60 20 {NoAI:1b}", "tp golem ~ ~1 ~", "give golem minecraft:stone 64",
                                               "item replace entity golem armor.feet with minecraft:leather_boots"]]:
        print(l)
