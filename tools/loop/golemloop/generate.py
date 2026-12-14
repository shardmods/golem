"""Seeded script generation, steered by the coverage ledger.

A script is a pure function of (seed, GEN_VERSION, coverage snapshot): the snapshot only sets
weights, and every choice comes from random.Random(f"{GEN_VERSION}:{seed}"). The meta line records
all three (`gen`: version, seed, family, coverage digest), and the snapshot is saved with the cycle
(state/cycles/<id>/coverage.json), so `golem-loop gen --seed S --coverage FILE` reproduces a script.

Families (weights favour families and features with fewer passing tapes; the handoff notes list
redstone, villager trading, riding while using items, mounts and menus as thin):
  rich      the recorder's rich fuzz on the course with a generated scene, mobs and kit
  stations  menu blocks (smithing, grindstone, loom, stonecutter, brewing, hopper, ...) around the
            player on the flat world, rich fuzz aimed at them (use opens them, the fuzzer clicks)
  redstone  pistons, observers, lamps, dispensers with levers and buttons, rich fuzz aimed at them
  mounts    saddled / tamed mounts (and babies), rich fuzz aimed at them with saddle, lead, food
  plain     the plain fuzzer on flat / default / course, survival or creative, gui on or off
Every generated script writes a `note` "fuzz-start" right before its fuzz step (triage uses it to
cut a failing script to the shortest prefix that still reaches the divergence).
"""
import json
import math
import random

GEN_VERSION = "g1"

ITEMS = [
    "iron_sword", "iron_pickaxe", "iron_axe", "iron_shovel", "iron_hoe", "diamond_pickaxe", "golden_axe", "stone_sword",
    "bow", "crossbow", "shield", "trident", "copper_spear", "mace", "arrow 32", "spectral_arrow 16",
    "cooked_beef 16", "bread 16", "apple 8", "golden_apple 2", "honey_bottle 2", "milk_bucket", "suspicious_stew", "sweet_berries 16",
    "water_bucket", "lava_bucket", "bucket 4", "powder_snow_bucket", "flint_and_steel", "fire_charge 4",
    "bone_meal 16", "wheat_seeds 16", "wheat 16", "carrot 16", "torch 32", "soul_torch 16", "lantern 4",
    "oak_planks 64", "cobblestone 64", "stone_bricks 64", "oak_slab 32", "oak_stairs 16", "oak_fence 16", "cobblestone_wall 16",
    "glass_pane 16", "iron_bars 16", "oak_sign 8", "oak_door 4", "iron_door 2", "oak_trapdoor 4", "oak_button 4", "stone_pressure_plate 4",
    "ender_pearl 8", "snowball 16", "egg 16", "fishing_rod", "shears", "lead 4", "name_tag 2", "item_frame 4", "glow_item_frame 4",
    "painting 4", "armor_stand 2", "oak_boat", "minecart", "rail 16", "powered_rail 8", "redstone 32", "lever 4", "repeater 4",
    "comparator 2", "piston 4", "sticky_piston 4", "observer 4", "redstone_lamp 4", "redstone_torch 8", "dispenser 2", "hopper 2",
    "firework_rocket 8", "glass_bottle 4", "honeycomb 8", "red_dye 8", "carrot_on_a_stick", "warped_fungus_on_a_stick", "saddle",
    "ladder 16", "scaffolding 16", "sand 16", "gravel 16", "white_bed", "chest 4", "barrel 2", "composter", "flower_pot 4", "poppy 8",
    "candle 8", "iron_helmet", "iron_chestplate", "iron_leggings", "iron_boots", "turtle_helmet", "elytra", "spyglass", "brush",
    "bundle", "writable_book", "music_disc_cat", "glow_ink_sac 4", "ink_sac 4", "ender_eye 2", "goat_horn", "totem_of_undying",
    "experience_bottle 8", "wind_charge 8", "snow_block 8", "ice 8", "slime_block 4", "honey_block 4", "cobweb 4", "pointed_dripstone 4",
    "potion[potion_contents={potion:\"minecraft:healing\"}]", "splash_potion[potion_contents={potion:\"minecraft:healing\"}] 2",
    "lingering_potion[potion_contents={potion:\"minecraft:swiftness\"}]", "tipped_arrow[potion_contents={potion:\"minecraft:slowness\"}] 8",
    "enchanted_book[stored_enchantments={\"minecraft:sharpness\":2}]", "iron_ingot 16", "diamond 4", "lapis_lazuli 16", "coal 16",
    "leather 8", "string 8", "feather 8", "paper 8", "emerald 16", "blaze_powder 4", "nether_wart 8", "netherite_upgrade_smithing_template",
    "diamond_sword", "amethyst_shard 4", "white_wool 16", "white_banner", "filled_map", "map 2", "compass", "clock", "name_tag",
]

# Blocks placed as a scene (all present in 26.1.2, 26.2 and 26.3), with a state where it matters.
BLOCKS = [
    "oak_door", "iron_door", "oak_trapdoor", "iron_trapdoor", "oak_fence_gate", "lever", "stone_button[face=floor]",
    "oak_pressure_plate", "note_block", "water_cauldron[level=3]", "lava_cauldron", "powder_snow_cauldron[level=3]",
    "campfire[lit=false]", "soul_campfire", "flower_pot", "composter", "repeater", "comparator", "redstone_wire", "daylight_detector",
    "chiseled_bookshelf[facing=east]", "decorated_pot", "jukebox", "lectern[facing=east]", "bell[attachment=floor]", "cake",
    "oak_sign[rotation=4]", "candle_cake", "beehive[honey_level=5]", "bee_nest", "pumpkin", "carved_pumpkin", "oak_log", "copper_block",
    "exposed_copper", "waxed_copper_block", "tnt", "respawn_anchor", "dragon_egg", "end_portal_frame[facing=east]", "shulker_box",
    "ender_chest[facing=east]", "chest[facing=east]", "trapped_chest[facing=east]", "barrel", "hopper", "dropper", "dispenser",
    "crafting_table", "furnace", "smoker", "blast_furnace", "anvil", "chipped_anvil", "grindstone", "smithing_table", "loom",
    "stonecutter", "cartography_table", "fletching_table", "enchanting_table", "brewing_stand", "beacon", "crafter", "white_bed[part=foot,facing=east]",
    "sweet_berry_bush[age=3]", "cave_vines[berries=true]", "glow_lichen[down=true]", "sculk_sensor", "calibrated_sculk_sensor",
    "piston[facing=up]", "sticky_piston[facing=up]", "observer[facing=up]", "redstone_lamp", "target", "lightning_rod", "scaffolding",
    "ladder[facing=east]", "vine[east=true]", "cobweb", "honey_block", "slime_block", "soul_sand", "magma_block", "blue_ice", "powder_snow",
    "big_dripleaf", "small_dripleaf", "pointed_dripstone", "snow[layers=3]", "farmland", "rooted_dirt", "suspicious_sand", "suspicious_gravel",
    "turtle_egg", "sniffer_egg", "creaking_heart", "vault", "trial_spawner", "heavy_core", "copper_bulb",
    "copper_grate", "oak_shelf", "lantern", "end_rod", "barrier", "light", "spawner", "conduit",
]

MENU_BLOCKS = ["crafting_table", "furnace", "smoker", "blast_furnace", "anvil", "grindstone", "smithing_table", "loom", "stonecutter",
               "cartography_table", "enchanting_table", "brewing_stand", "beacon", "hopper", "dropper", "dispenser", "barrel",
               "chest[facing=east]", "shulker_box", "ender_chest[facing=east]", "crafter", "lectern[facing=east]", "chiseled_bookshelf[facing=east]"]
MENU_KIT = ["iron_ingot 16", "diamond 4", "lapis_lazuli 16", "coal 16", "oak_planks 64", "cobblestone 64", "white_wool 16", "white_banner",
            "red_dye 8", "paper 8", "map 2", "filled_map", "blaze_powder 4", "nether_wart 8", "glass_bottle 4", "potion", "experience_bottle 8",
            "iron_sword", "diamond_sword", "enchanted_book[stored_enchantments={\"minecraft:sharpness\":2}]", "netherite_upgrade_smithing_template",
            "leather 8", "string 8", "stone_bricks 64", "beef 8", "raw_iron 8", "sand 16", "writable_book", "emerald 16", "stick 16", "feather 8", "flint 8"]

REDSTONE = ["piston[facing=up]", "sticky_piston[facing=up]", "observer[facing=up]", "redstone_lamp", "dispenser[facing=up]", "dropper[facing=up]",
            "note_block", "oak_door", "iron_door", "oak_trapdoor", "iron_trapdoor", "oak_fence_gate", "target", "redstone_block",
            "copper_bulb", "daylight_detector", "tnt", "hopper", "powered_rail", "detector_rail", "rail", "crafter", "lightning_rod"]
SWITCHES = ["lever", "stone_button[face=floor]", "oak_button[face=floor]", "oak_pressure_plate", "redstone_torch", "repeater", "comparator"]
REDSTONE_KIT = ["redstone 32", "lever 4", "repeater 4", "comparator 2", "piston 4", "sticky_piston 4", "observer 4", "redstone_lamp 4",
                "redstone_torch 8", "slime_block 4", "honey_block 4", "rail 16", "powered_rail 8", "minecart", "oak_planks 64", "cobblestone 64",
                "sand 16", "gravel 16", "tnt 2", "flint_and_steel", "iron_pickaxe", "oak_button 4", "stone_pressure_plate 4", "target", "hopper 2"]

SADDLE = "equipment:{saddle:{id:\"minecraft:saddle\",count:1}}"
MOUNTS = [
    ("horse", "{Tame:1b,PersistenceRequired:1b,Silent:1b," + SADDLE + "}"),
    ("donkey", "{Tame:1b,PersistenceRequired:1b,Silent:1b,ChestedHorse:1b," + SADDLE + "}"),
    ("mule", "{Tame:1b,PersistenceRequired:1b,Silent:1b," + SADDLE + "}"),
    ("skeleton_horse", "{Tame:1b,PersistenceRequired:1b,Silent:1b," + SADDLE + "}"),
    ("llama", "{Tame:1b,PersistenceRequired:1b,Silent:1b,Strength:3}"),
    ("pig", "{PersistenceRequired:1b,Silent:1b," + SADDLE + "}"),
    ("camel", "{Tame:1b,PersistenceRequired:1b,Silent:1b," + SADDLE + "}"),
    ("horse", "{Age:-24000,PersistenceRequired:1b,Silent:1b}"),
    ("pig", "{Age:-24000,PersistenceRequired:1b,Silent:1b}"),
    ("minecart", ""),
    ("oak_boat", ""),
    ("oak_chest_boat", ""),
    ("bamboo_raft", ""),
    ("wolf", "{PersistenceRequired:1b,Silent:1b}"),
    ("cat", "{PersistenceRequired:1b,Silent:1b}"),
    ("villager", "{NoAI:1b,PersistenceRequired:1b,Silent:1b,VillagerData:{profession:\"minecraft:armorer\",level:3,type:\"minecraft:plains\"}}"),
    ("wandering_trader", "{NoAI:1b,PersistenceRequired:1b,Silent:1b}"),
]
MOUNT_KIT = ["saddle", "lead 4", "carrot_on_a_stick", "carrot 16", "wheat 16", "hay_block 8", "golden_carrot 8", "apple 8", "bone 8",
             "cod 8", "name_tag 2", "chest 2", "white_carpet 4", "iron_horse_armor", "emerald 16", "bow", "crossbow", "shield",
             "cooked_beef 16", "firework_rocket 8", "fishing_rod", "snowball 16", "ender_pearl 4", "trident"]

MOBS = ["sheep", "pig", "chicken", "cow", "mooshroom", "goat", "rabbit", "fox", "frog", "axolotl", "turtle", "armadillo", "sniffer",
        "allay", "bee", "parrot", "zombie", "skeleton", "creeper", "spider", "slime", "iron_golem", "snow_golem", "villager", "armor_stand",
        "item_frame", "glow_item_frame", "painting", "end_crystal", "oak_boat", "minecart", "chest_minecart", "hopper_minecart"]

FAMILIES = {"rich": 1.0, "stations": 1.2, "redstone": 1.2, "mounts": 1.2, "plain": 0.6}


def _id(s):
    return s.split("[")[0].split("{")[0].split()[0]


def weighted_sample(rng, pool, k, weight):
    """k distinct elements, P(choose) proportional to weight (Efraimidis-Spirakis)."""
    keyed = []
    for x in pool:
        w = max(weight(x), 1e-9)
        keyed.append((rng.random() ** (1.0 / w), x))
    keyed.sort(key=lambda t: -t[0])
    return [x for _, x in keyed[:k]]


def _choice_weighted(rng, items):
    total = sum(w for _, w in items)
    x = rng.random() * total
    for v, w in items:
        x -= w
        if x <= 0:
            return v
    return items[-1][0]


def pick_family(rng, cov):
    return _choice_weighted(rng, [(f, w / (1.0 + cov.families.get(f, 0))) for f, w in FAMILIES.items()])


def _items(rng, cov, pool, k):
    return weighted_sample(rng, pool, k, lambda it: cov.weight("item:" + _id(it)))


def _kit_steps(kit, offhand):
    steps = [{"server": f"item replace entity golem hotbar.{i} with minecraft:{it}", "after": 1} for i, it in enumerate(kit[:9])]
    steps += [{"server": f"item replace entity golem inventory.{i} with minecraft:{it}", "after": 1} for i, it in enumerate(kit[9:36])]
    if offhand:
        steps.append({"server": f"item replace entity golem weapon.offhand with minecraft:{offhand}", "after": 1})
    return steps


def _fuzz(seed, ticks, targets, kit, rng, gui=True, actions=True):
    f = {"seed": seed, "ticks": ticks, "gui": gui, "actions": actions}
    if targets is not None:
        f["rich"] = {"targets": targets, "kit": ["minecraft:" + k for k in kit], "kitEvery": rng.choice([200, 300, 400])}
    return [{"note": "fuzz-start"}, {"fuzz": f}, {"wait": 20}]


def _grid(rng, blocks, x0, z0, nx, y=-60, step=1):
    """Lay blocks on a grid; returns (setblock commands, aim targets)."""
    cmds, targets = [], []
    for i, b in enumerate(blocks):
        x, z = x0 - (i % nx) * step, z0 + (i // nx) * step
        if _id(b) in ("farmland",):
            cmds.append(f"setblock {x} {y - 1} {z} minecraft:farmland")
            cmds.append(f"setblock {x} {y} {z} minecraft:wheat[age=3]")
        elif _id(b) in ("cave_vines", "pointed_dripstone"):
            cmds.append(f"setblock {x} {y + 2} {z} minecraft:stone")
            cmds.append(f"setblock {x} {y + 1} {z} minecraft:{b}" + ("" if "[" in b or _id(b) != "pointed_dripstone" else "[vertical_direction=down]"))
        else:
            cmds.append(f"setblock {x} {y} {z} minecraft:{b}")
        targets.append([x + 0.5, y + 0.5, z + 0.5])
    return cmds, targets


def gen_rich(rng, seed, cov):
    blocks = weighted_sample(rng, BLOCKS, rng.randint(14, 22), lambda b: cov.weight("block:" + _id(b)))
    cmds, targets = _grid(rng, blocks, -2, 2, 3)
    mobs = weighted_sample(rng, MOBS, rng.randint(3, 6), lambda m: cov.weight("entity:" + m))
    spots = [(2.5, 1.5), (-1.5, -1.5), (1.5, -2.5), (-1.5, 13.5), (2.5, 9.5), (-0.5, 18.5), (3.5, 5.5)]
    for m, (x, z) in zip(mobs, rng.sample(spots, len(mobs))):
        nbt = "" if m in ("item_frame", "glow_item_frame", "painting", "end_crystal", "oak_boat", "minecart", "chest_minecart", "hopper_minecart", "armor_stand") \
            else " {NoAI:1b,PersistenceRequired:1b,Silent:1b}"
        cmds.append(f"summon minecraft:{m} {x} -60 {z}{nbt}")
        targets.append([x, -59.5, z])
    kit = _items(rng, cov, ITEMS, 30)
    steps = [{"server": "gamerule tnt_explodes false", "after": 1}] + [{"server": c, "after": 1} for c in cmds]
    steps += _kit_steps(kit, rng.choice(["shield", "torch 16", "totem_of_undying", "firework_rocket 8", None]))
    steps.append({"server": f"tp golem {rng.choice([0.5, -0.5, 1.5])} -60 {rng.choice([1.5, 4.5, 7.5])} {rng.choice([0, 90, -90, 180])} 0", "after": 10})
    steps += _fuzz(1_000_000 + seed, rng.choice([900, 1200, 1500]), targets, kit, rng)
    return "course", steps


def gen_stations(rng, seed, cov):
    blocks = weighted_sample(rng, MENU_BLOCKS, rng.randint(4, 6), lambda b: cov.weight("block:" + _id(b)))
    # a ring around (0.5, 0.5) at distance 2: the player can reach and open every one
    ring = [(2, 0), (-2, 0), (0, 2), (0, -2), (2, 2), (-2, -2), (2, -2), (-2, 2)]
    cmds, targets = [], []
    for b, (x, z) in zip(blocks, rng.sample(ring, len(blocks))):
        cmds.append(f"setblock {x} -60 {z} minecraft:{b}")
        targets.append([x + 0.5, -59.5, z + 0.5])
        if _id(b) == "beacon":
            cmds.append(f"fill {x - 1} -61 {z - 1} {x + 1} -61 {z + 1} minecraft:iron_block")
        if _id(b) == "enchanting_table":
            cmds.append("setblock 3 -60 -3 minecraft:bookshelf")
    kit = _items(rng, cov, MENU_KIT, 24)
    steps = [{"server": f"xp add golem {rng.choice([10, 30, 50])} levels", "after": 1}] + [{"server": c, "after": 1} for c in cmds]
    steps += _kit_steps(kit, None)
    steps.append({"server": f"tp golem 0.5 -60 0.5 {rng.choice([0, 90, -90, 180])} 0", "after": 10})
    steps += _fuzz(2_000_000 + seed, rng.choice([900, 1200]), targets, kit, rng)
    return "flat", steps


def gen_redstone(rng, seed, cov):
    parts = weighted_sample(rng, REDSTONE, rng.randint(5, 8), lambda b: cov.weight("block:" + _id(b)))
    cmds, targets = [], []
    for i, b in enumerate(parts):
        x, z = 2 + (i % 2) * 3, -3 + (i // 2) * 2
        sw = rng.choice(SWITCHES)
        cmds.append(f"setblock {x} -60 {z} minecraft:{b}")
        if _id(sw) in ("repeater", "comparator"):
            cmds.append(f"setblock {x - 1} -60 {z} minecraft:{sw}[facing=west]")
            cmds.append(f"setblock {x - 2} -60 {z} minecraft:lever[face=floor]")
            targets.append([x - 1.5, -59.9, z + 0.5])
        else:
            cmds.append(f"setblock {x - 1} -60 {z} minecraft:{sw}")
            targets.append([x - 0.5, -59.8, z + 0.5])
        if _id(b) in ("piston", "sticky_piston", "observer"):
            cmds.append(f"setblock {x} -59 {z} minecraft:{rng.choice(['oak_planks', 'slime_block', 'honey_block', 'sand', 'stone'])}")
        targets.append([x + 0.5, -59.5, z + 0.5])
        if "rail" in _id(b):
            cmds.append(f"summon minecraft:minecart {x + 0.5} -60 {z + 0.5}")
    kit = _items(rng, cov, REDSTONE_KIT, 20)
    steps = [{"server": "gamerule tnt_explodes false", "after": 1}] + [{"server": c, "after": 1} for c in cmds]
    steps += _kit_steps(kit, None)
    steps.append({"server": f"tp golem 0.5 -60 0.5 {rng.choice([-90, -60, -120])} 20", "after": 10})
    steps += _fuzz(3_000_000 + seed, rng.choice([900, 1200]), targets, kit, rng)
    return "flat", steps


def gen_mounts(rng, seed, cov):
    picks = weighted_sample(rng, list(range(len(MOUNTS))), rng.randint(2, 4), lambda i: cov.weight("entity:" + MOUNTS[i][0]))
    spots = [(2.5, 0.5), (-1.5, 0.5), (0.5, 2.5), (0.5, -1.5), (2.5, 2.5)]
    cmds, targets = [], []
    for i, (x, z) in zip(picks, rng.sample(spots, len(picks))):
        name, nbt = MOUNTS[i]
        cmds.append(f"summon minecraft:{name} {x} -60 {z}" + (f" {nbt}" if nbt else ""))
        targets.append([x, -59.3, z])
    kit = _items(rng, cov, MOUNT_KIT, 18)
    steps = [{"server": c, "after": 2} for c in cmds]
    steps += _kit_steps(kit, rng.choice(["shield", None]))
    steps.append({"server": f"tp golem 0.5 -60 0.5 {rng.choice([0, 90, -90, 180])} 0", "after": 10})
    steps += _fuzz(4_000_000 + seed, rng.choice([900, 1200, 1500]), targets, kit, rng)
    return "flat", steps


def gen_plain(rng, seed, cov):
    world = _choice_weighted(rng, [(w, 1.0 / (1 + cov.count("world:" + w))) for w in ("flat", "default", "course")])
    mode = rng.choice(["survival", "survival", "creative", "adventure"])
    steps = []
    if mode != "survival":
        steps.append({"server": f"gamemode {mode} golem", "after": 10})
    if rng.random() < 0.5:
        eff = rng.choice(["speed", "slowness", "jump_boost", "levitation", "slow_falling", "haste", "mining_fatigue", "dolphins_grace"])
        steps.append({"server": f"effect give golem minecraft:{eff} 60 {rng.randint(0, 2)}", "after": 3})
    kit = _items(rng, cov, ITEMS, 9)
    steps += _kit_steps(kit, None)
    steps += _fuzz(5_000_000 + seed, rng.choice([1200, 1500, 1800]), None, kit, rng, gui=rng.random() < 0.7, actions=rng.random() < 0.85)
    return world, steps


GENERATORS = {"rich": gen_rich, "stations": gen_stations, "redstone": gen_redstone, "mounts": gen_mounts, "plain": gen_plain}


def generate(seed, cov, family=None):
    """-> (name, family, lines). Pure in (seed, GEN_VERSION, cov)."""
    rng = random.Random(f"{GEN_VERSION}:{seed}")
    fam = family or pick_family(rng, cov)
    world, body = GENERATORS[fam](rng, seed, cov)
    fuzz_ticks = sum(s["fuzz"]["ticks"] for s in body if "fuzz" in s)
    setup = sum(int(s.get("after", 0)) for s in body) + 60
    timeout = int(math.ceil((fuzz_ticks + setup) / 20 * 2.5)) + 120
    meta = {"meta": {"world": world, "timeout": timeout, "gen": {"version": GEN_VERSION, "seed": seed, "family": fam, "coverage": cov.digest()}}}
    steps = [{"wait": 40}, {"server": "clear golem", "after": 3}] + body
    name = f"loop-{fam}-{seed}"
    lines = [json.dumps(meta), f"# generated by tools/loop ({GEN_VERSION}, seed {seed}); do not edit, regenerate"] + [json.dumps(s) for s in steps]
    return name, fam, lines
