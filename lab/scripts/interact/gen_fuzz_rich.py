#!/usr/bin/env python3
"""Writes lab/scripts/fuzz-rich/fuzz-rich-NN.jsonl: the recorder's fuzzer in "rich" mode
(lab/SCRIPTS.md) on the obstacle course, with a varied kit and things to use it on.

Every seed gets the same scene: the course (lab/worlds/course.cmds: chest, crafting table, furnace,
anvil and barrel at x=4, zombie / cow / villager further down the east lane) plus a cluster of
interactive blocks west of the lane (x -4..-2) and a few still mobs near spawn. The kit (what is in
the hotbar and the main inventory) is drawn per seed from KIT, so seeds hold different things.
"""
import json
import random
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "fuzz-rich"
OUT.mkdir(exist_ok=True)

KIT = [
    "minecraft:iron_sword", "minecraft:iron_pickaxe", "minecraft:iron_axe", "minecraft:iron_shovel", "minecraft:iron_hoe",
    "minecraft:bow", "minecraft:crossbow", "minecraft:shield", "minecraft:trident", "minecraft:copper_spear",
    "minecraft:cooked_beef 16", "minecraft:golden_apple 2", "minecraft:honey_bottle 2", "minecraft:milk_bucket",
    "minecraft:water_bucket", "minecraft:lava_bucket", "minecraft:bucket 4", "minecraft:flint_and_steel", "minecraft:fire_charge 4",
    "minecraft:bone_meal 16", "minecraft:wheat_seeds 16", "minecraft:wheat 16", "minecraft:torch 32", "minecraft:oak_planks 64",
    "minecraft:cobblestone 64", "minecraft:oak_slab 32", "minecraft:oak_stairs 16", "minecraft:oak_sign 8", "minecraft:oak_door 4",
    "minecraft:ender_pearl 8", "minecraft:snowball 16", "minecraft:egg 16", "minecraft:fishing_rod", "minecraft:shears",
    "minecraft:lead 4", "minecraft:name_tag 2", "minecraft:item_frame 4", "minecraft:armor_stand 2", "minecraft:oak_boat",
    "minecraft:minecart", "minecraft:rail 16", "minecraft:redstone 32", "minecraft:lever 4", "minecraft:firework_rocket 8",
    "minecraft:potion[potion_contents={potion:\"minecraft:healing\"}]", "minecraft:splash_potion[potion_contents={potion:\"minecraft:healing\"}] 2",
    "minecraft:glass_bottle 4", "minecraft:honeycomb 8", "minecraft:red_dye 8", "minecraft:carrot_on_a_stick", "minecraft:saddle",
    "minecraft:ladder 16", "minecraft:scaffolding 16", "minecraft:sand 16", "minecraft:white_bed", "minecraft:chest 4",
    "minecraft:hopper 2", "minecraft:composter", "minecraft:flower_pot 4", "minecraft:poppy 8", "minecraft:candle 8",
    "minecraft:iron_helmet", "minecraft:iron_chestplate", "minecraft:elytra", "minecraft:spyglass", "minecraft:brush",
    "minecraft:bundle", "minecraft:writable_book", "minecraft:music_disc_cat", "minecraft:glow_ink_sac 4", "minecraft:ender_eye 2",
]

# Interactive blocks west of the lane (x -4..-2, z 2..12) and still mobs near spawn.
SCENE = [
    "setblock -2 -60 2 minecraft:oak_door", "setblock -3 -60 2 minecraft:oak_trapdoor", "setblock -4 -60 2 minecraft:lever",
    "setblock -2 -60 3 minecraft:stone_button[face=floor]", "setblock -3 -60 3 minecraft:note_block", "setblock -4 -60 3 minecraft:water_cauldron[level=3]",
    "setblock -2 -60 4 minecraft:campfire[lit=false]", "setblock -3 -60 4 minecraft:flower_pot", "setblock -4 -60 4 minecraft:composter",
    "setblock -2 -60 5 minecraft:repeater", "setblock -3 -60 5 minecraft:comparator", "setblock -4 -60 5 minecraft:redstone_wire",
    "setblock -2 -61 6 minecraft:farmland", "setblock -3 -61 6 minecraft:farmland", "setblock -2 -60 6 minecraft:wheat[age=3]",
    "setblock -4 -60 6 minecraft:sweet_berry_bush[age=3]", "setblock -2 -60 7 minecraft:chiseled_bookshelf[facing=east]",
    "setblock -3 -60 7 minecraft:decorated_pot", "setblock -4 -60 7 minecraft:jukebox", "setblock -2 -60 8 minecraft:lectern[facing=east]",
    "setblock -3 -60 8 minecraft:bell[attachment=floor]", "setblock -4 -60 8 minecraft:cake", "setblock -2 -60 9 minecraft:oak_sign[rotation=4]",
    "setblock -3 -60 9 minecraft:candle_cake", "setblock -4 -60 9 minecraft:beehive[honey_level=5]", "setblock -2 -60 10 minecraft:pumpkin",
    "setblock -3 -60 10 minecraft:oak_log", "setblock -4 -60 10 minecraft:copper_block", "setblock -2 -60 11 minecraft:tnt",
    "setblock -3 -60 11 minecraft:respawn_anchor", "setblock -4 -60 11 minecraft:dragon_egg", "setblock -2 -60 12 minecraft:end_portal_frame[facing=east]",
    "setblock -3 -60 12 minecraft:shulker_box", "setblock -4 -60 12 minecraft:ender_chest[facing=east]",
    "gamerule tnt_explodes false",
    "summon minecraft:sheep 2.5 -60 1.5 {NoAI:1b,PersistenceRequired:1b,Silent:1b}",
    "summon minecraft:pig -1.5 -60 -1.5 {NoAI:1b,PersistenceRequired:1b,Silent:1b}",
    "summon minecraft:chicken 1.5 -60 -2.5 {NoAI:1b,PersistenceRequired:1b,Silent:1b}",
    "summon minecraft:cow -1.5 -60 13.5 {NoAI:1b,PersistenceRequired:1b,Silent:1b}",
    "summon minecraft:horse 2.5 -60 9.5 {NoAI:1b,Tame:1b,PersistenceRequired:1b,Silent:1b}",
    "summon minecraft:armor_stand -0.5 -60 18.5",
]

TARGETS = [
    [4.5, -59.5, 3.5], [4.5, -59.5, 5.5], [4.5, -59.5, 7.5], [4.5, -59.5, 9.5], [4.5, -59.5, 11.5],
    [-2.5, -59.5, 2.5], [-3.5, -59.5, 3.5], [-2.5, -59.5, 4.5], [-3.5, -59.6, 5.5], [-2.5, -59.5, 7.5],
    [-3.5, -59.5, 7.5], [-4.5, -59.5, 7.5], [-2.5, -59.5, 8.5], [-2.5, -59.5, 9.5], [-3.5, -59.5, 12.5],
    [-4.5, -59.5, 12.5], [0.5, -60.0, 3.5], [0.5, -59.5, 14.5],
]


def write(seed):
    rng = random.Random(seed)
    kit = rng.sample(KIT, 30)
    steps = [{"wait": 40}, {"server": "clear golem", "after": 3}]
    steps += [{"server": c, "after": 1} for c in SCENE]
    for i, item in enumerate(kit[:9]):
        steps.append({"server": f"item replace entity golem hotbar.{i} with {item}", "after": 1})
    for i, item in enumerate(kit[9:]):
        steps.append({"server": f"item replace entity golem inventory.{i} with {item}", "after": 1})
    steps += [{"server": "item replace entity golem weapon.offhand with minecraft:shield" if rng.random() < 0.3 else "item replace entity golem weapon.offhand with minecraft:torch 16", "after": 1}]
    steps += [{"server": f"tp golem {rng.choice([0.5, -0.5, 1.5])} -60 {rng.choice([1.5, 4.5, 7.5])} {rng.choice([0, 90, -90, 180])} 0", "after": 10}]
    steps += [{"fuzz": {"seed": 1000 + seed, "ticks": 1200, "rich": {"targets": TARGETS, "kit": kit, "kitEvery": 300}}}, {"wait": 20}]
    lines = [json.dumps({"meta": {"world": "course", "timeout": 480}})] + [json.dumps(s) for s in steps]
    (OUT / f"fuzz-rich-{seed:02d}.jsonl").write_text("\n".join(lines) + "\n")


if __name__ == "__main__":
    for seed in range(1, 21):
        write(seed)
    print(f"wrote 20 scripts to {OUT}")
