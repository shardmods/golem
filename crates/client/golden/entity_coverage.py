#!/usr/bin/env python3
"""Writes crates/client/ENTITY_COVERAGE.md: every entity type of 26.1.2 / 26.2 / 26.3 (from
crates/client/data/entity_facts_<ver>.txt), its class, what its client-side tick does to its
position / rotation / box / pickability, and the port status. Status per class lives in CLASSES
below; "exact" additionally requires a golden file crates/client/data/ticks/<ver>/<gate>.txt.

    python3 crates/client/golden/entity_coverage.py
"""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
VERS = ["26.1.2", "26.2", "26.3"]

# category: a = server-driven (interpolation / server packets only; head and body rotation, walk
#               animation are client-side and ported for every mob)
#           b = client-moved (the client ticks its motion between server updates)
#           c = client animation or synched data that changes the box, attachments or pickability
# status:   exact   = ported and gated by an entity tick golden (gate = <Name>Ticks data file)
#           ported  = ported, checked by recorded tapes or other goldens (note says which)
#           pending = in a worker batch (entities/remote/<batch>.rs)
#           no      = not ported (note says why it does not matter yet, or what is missing)
# (category, status, gate, batch/note)
CLASSES = {
    # --- b: client-moved
    "FallingBlockEntity": ("b", "exact", "FallingBlockTicks", "remote/mod.rs"),
    "ItemEntity": ("b", "exact", "ItemEntityTicks", "remote/mod.rs"),
    "PrimedTnt": ("b", "exact", "PrimedTntTicks", "remote/mod.rs"),
    "Arrow": ("b", "exact", "ArrowTicks", "arrows: flight, sticking, lerpMotion, bubble columns; entity hits and world-border deflection not ported"),
    "SpectralArrow": ("b", "exact", "ArrowTicks", "as Arrow"),
    "ThrownTrident": ("b", "exact", "ArrowTicks", "as Arrow, plus the loyalty return to its owner"),
    "Snowball": ("b", "exact", "ThrowableTicks", "throwables: flight, block / owner-aware entity hit test, bubble columns; deflecting / redirectable targets not ported"),
    "ThrownEgg": ("b", "exact", "ThrowableTicks", "as Snowball"),
    "ThrownEnderpearl": ("b", "exact", "ThrowableTicks", "as Snowball, Entity's clamped bubble-column rule"),
    "ThrownExperienceBottle": ("b", "exact", "ThrowableTicks", "as Snowball"),
    "ThrownSplashPotion": ("b", "exact", "ThrowableTicks", "as Snowball"),
    "ThrownLingeringPotion": ("b", "exact", "ThrowableTicks", "as Snowball"),
    "LlamaSpit": ("b", "exact", "ThrowableTicks", "own tick order, discard in water / no air"),
    "LargeFireball": ("b", "exact", "HurtingProjectileTicks", "hurting: inertia, acceleration, hit scan, owner exception, bubble columns"),
    "SmallFireball": ("b", "exact", "HurtingProjectileTicks", "as LargeFireball"),
    "DragonFireball": ("b", "exact", "HurtingProjectileTicks", "as LargeFireball"),
    "WitherSkull": ("b", "exact", "HurtingProjectileTicks", "as LargeFireball (dangerous inertia)"),
    "WindCharge": ("b", "exact", "HurtingProjectileTicks", "as LargeFireball, wind-charge box"),
    "BreezeWindCharge": ("b", "exact", "HurtingProjectileTicks", "as WindCharge"),
    "ShulkerBullet": ("b", "exact", "HurtingProjectileTicks", "constant delta, no hit scan on the client"),
    "FireworkRocketEntity": ("b", "exact", "MiscTicks", "flight, angle shots, block hits with entityInside; attached rockets: ported (elytra tapes)"),
    "EyeOfEnder": ("b", "exact", "MiscTicks", "baseTick + delta"),
    "FishingHook": ("b", "exact", "MiscTicks", "flying / hooked / bobbing states, life, hit sweep; the bobbing nibble draws from the entity's unseeded random (approximated)"),
    "ExperienceOrb": ("b", "exact", "MiscTicks", "fall, water, ice, follow state; the lava branch draws from the unseeded random (not ported)"),
    "Minecart": ("b", "exact", "MinecartTicks", "OldMinecartBehavior client branch, lerpMotion / onInterpolationStart, spawn target; NewMinecartBehavior (experimental) not ported"),
    "MinecartChest": ("b", "exact", "MinecartTicks", "as Minecart"),
    "MinecartFurnace": ("b", "exact", "MinecartTicks", "as Minecart"),
    "MinecartHopper": ("b", "exact", "MinecartTicks", "as Minecart"),
    "MinecartTNT": ("b", "exact", "MinecartTicks", "as Minecart"),
    "MinecartSpawner": ("b", "exact", "MinecartTicks", "as Minecart"),
    "MinecartCommandBlock": ("b", "exact", "MinecartTicks", "as Minecart"),
    "Boat": ("b", "ported", None, "vehicles.rs: interpolation when not controlled, full sim when ridden (boat-ride / boat-tp tapes, GenRideCheck)"),
    "ChestBoat": ("b", "ported", None, "as Boat"),
    "Raft": ("b", "ported", None, "as Boat"),
    "ChestRaft": ("b", "ported", None, "as Boat"),
    # --- c: box / attachments / pickability from data or client animation
    "Slime": ("c", "exact", "ShapeTicks", "size from ID_SIZE"),
    "MagmaCube": ("c", "exact", "ShapeTicks", "size from ID_SIZE"),
    "SulfurCube": ("c", "exact", "ShapeTicks", "size from ID_SIZE"),
    "Pufferfish": ("c", "exact", "ShapeTicks", "puff state"),
    "Phantom": ("c", "exact", "ShapeTicks", "size"),
    "ArmorStand": ("c", "exact", "ShapeTicks", "small / marker flags"),
    "Interaction": ("c", "exact", "ShapeTicks", "width / height data"),
    "AreaEffectCloud": ("c", "exact", "ShapeTicks", "radius data"),
    "Shulker": ("c", "exact", "ShapeTicks", "peek animation, setPos snapping; the lid pushing other entities is not ported (it pushes the local player through interact's block-entity shapes only)"),
    "ItemFrame": ("c", "exact", "ShapeTicks", "attached.rs: direction, map size"),
    "GlowItemFrame": ("c", "exact", "ShapeTicks", "as ItemFrame"),
    "Painting": ("c", "exact", "ShapeTicks", "attached.rs: variant size, facing"),
    "LeashFenceKnotEntity": ("c", "exact", "ShapeTicks", "attached.rs"),
    "Cushion": ("c", "exact", "ShapeTicks", "attached.rs (26.3)"),
    "Camel": ("c", "ported", None, "seat heights per pose, dash, sitting box while ridden (camel-ride, camel-sit, two-riders tapes)"),
    "Horse": ("c", "ported", None, "standAnim rider offset (horse-ride, fuzz-rich-06, GenHorseStand)"),
    "EnderDragon": ("c", "no", None, "multipart: the parts' pick boxes move with the client aiStep; no tape reaches a dragon"),
    "HappyGhast": ("c", "ported", None, "ridden flight (travelFlying, look-driven input, 0.08 yaw lerp), client collider for a player on top (happy-ghast tapes on all versions)"),
    # --- a: explicitly checked non-living classes
    "EndCrystal": ("a", "ported", None, "static; tick only counts time (fire on the server)"),
    "EvokerFangs": ("a", "ported", None, "no movement (client animation timer)"),
    "LightningBolt": ("a", "ported", None, "no movement, not pickable"),
    "Marker": ("a", "ported", None, "no tick"),
    "OminousItemSpawner": ("a", "ported", None, "particles only"),
    "BlockDisplay": ("a", "ported", None, "position interpolation; not pickable"),
    "ItemDisplay": ("a", "ported", None, "position interpolation; not pickable"),
    "TextDisplay": ("a", "ported", None, "position interpolation; not pickable"),
    "Player": ("a", "ported", None, "remote players: interpolation (tapes)"),
}
A_DEFAULT = ("a", "ported", None, "interpolation, head / body rotation, walk animation; baby and pose sizes from the facts")


def types(ver):
    out = {}
    for line in (ROOT / f"crates/client/data/entity_facts_{ver}.txt").read_text().splitlines():
        if line.startswith("type "):
            p = line.split()
            out[p[2]] = (int(p[1]), p[3], p[3:])
    return out


def main():
    per = {v: types(v) for v in VERS}
    names = sorted(set().union(*[set(t) for t in per.values()]))
    rows = []
    counts = {}
    for name in names:
        cls = next(per[v][name][1] for v in VERS if name in per[v])
        chain = next(per[v][name][2] for v in VERS if name in per[v])
        cat, status, gate, note = CLASSES.get(cls, A_DEFAULT)
        cells = []
        for v in VERS:
            if name not in per[v]:
                cells.append("—")
                continue
            s = status
            if status == "exact":
                ok = gate and (ROOT / f"crates/client/data/ticks/{v}/{gate}.txt").exists()
                s = "exact" if ok else "ported"
            cells.append(s)
            counts[(cat, s)] = counts.get((cat, s), 0) + 1
        rows.append(f"| `{name}` | {cls} | {cat} | {' | '.join(cells)} | {gate or ''} | {note} |")
    summary = []
    for cat, label in [("a", "server-driven"), ("b", "client-moved"), ("c", "box / attachments from data or animation")]:
        parts = [f"{s} {counts[(cat, s)]}" for s in ["exact", "ported", "pending", "no"] if counts.get((cat, s))]
        summary.append(f"- **{cat}** ({label}): " + ", ".join(parts) + " (type × version cells)")
    text = f"""# Entity coverage (client side)

Every entity type of 26.1.2, 26.2 and 26.3 and what golem does with its client-side behaviour.
Generated by `crates/client/golden/entity_coverage.py` (edit the table there, then rerun).

Categories:
- **a** server-driven: the client only interpolates server positions (and turns heads / bodies,
  animates walking). Ported for every mob; sizes per pose and baby variant come from the facts
  dumped from the game (`data/entity_facts_<ver>.txt`).
- **b** client-moved: the client runs the class's motion itself between server updates
  (`ClientLevel.tickEntities`), which moves its pick box and what it collides with.
- **c** box, attachment points or pickability that change with synched data or a client animation.

Status per version: **exact** = ported and gated bit for bit by an entity tick golden
(`golden/java/egolden/ticks/<Gate>.java` → `data/ticks/<ver>/<Gate>.txt`, checked by
`src/entities/golden.rs`); **ported** = ported, checked by tapes or other goldens; **pending** =
being ported (`src/entities/remote/<batch>.rs`); **no** = not ported (see note); — = no such type.

{chr(10).join(summary)}

| type | class | cat | 26.1.2 | 26.2 | 26.3 | gate | notes |
|---|---|---|---|---|---|---|---|
{chr(10).join(rows)}
"""
    (ROOT / "crates/client/ENTITY_COVERAGE.md").write_text(text)
    print("\n".join(summary))


if __name__ == "__main__":
    main()
