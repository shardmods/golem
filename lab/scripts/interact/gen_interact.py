#!/usr/bin/env python3
"""Writes the interaction scripts of lab/scripts/interact/ that this generator owns (format:
lab/SCRIPTS.md). The four hand-written ones (use-blocks, place-orientations, tools-on-blocks,
mining-effects) are not touched.

World: the `flat` preset (lab/worlds): grass at y=-61, the player's feet at y=-60, spawn 0,-60,0,
facing south (+Z). Eye height 1.62: the eye is at y=-58.38. Block reach 4.5, entity reach 3.
Every script starts by clearing the inventory and fills hotbar slots with `item replace` so that
`key.hotbar.N` selects a known item.
"""
import json
from pathlib import Path

OUT = Path(__file__).resolve().parent


def write(name, steps, meta=None):
    meta = {"world": "flat", "timeout": 420, **(meta or {})}
    lines = [json.dumps({"meta": meta})] + [json.dumps(s) for s in steps]
    (OUT / f"{name}.jsonl").write_text("\n".join(lines) + "\n")


def wait(n):
    return {"wait": n}


def key(k, down):
    return {"key": k, "down": down}


def tap(k, ticks=1):
    return {"tap": k, "ticks": ticks}


def server(c, after=4):
    return {"server": c, "after": after}


def cmd(c, after=4):
    return {"cmd": c, "after": after}


def note(t):
    return {"note": t}


def lookat(x, y, z, ticks=8):
    return {"lookat": [x, y, z], "ticks": ticks}


def look(yaw, pitch, ticks=6):
    return {"look": [yaw, pitch], "ticks": ticks}


def slot(n, item):
    """Hotbar slot n (1-9) holds item."""
    return server(f"item replace entity golem hotbar.{n - 1} with {item}", 2)


def offhand(item):
    return server(f"item replace entity golem weapon.offhand with {item}", 2)


def hold(k, ticks):
    """Hold a key for exactly `ticks` ticks (blocking)."""
    return [key(k, True), wait(ticks), key(k, False)]


def sel(n):
    return [tap(f"key.hotbar.{n}"), wait(3)]


def use_at(x, y, z, settle=6):
    return [lookat(x, y, z), tap("key.use"), wait(settle)]


def attack_at(x, y, z, settle=6):
    return [lookat(x, y, z), tap("key.attack"), wait(settle)]


def start(*cmds):
    """Clear the inventory and run setup commands."""
    return [wait(40), server("clear golem", 3)] + [server(c, 2) for c in cmds] + [wait(10)]


# ---------------------------------------------------------------------------------------------

def shield_crossbow():
    s = start("summon minecraft:zombie 0.5 -60 4.5 {NoAI:1b,Rotation:[180f,0f]}")
    s += [slot(1, "minecraft:shield"), slot(2, "minecraft:crossbow"), slot(3, "minecraft:arrow 16"),
          slot(4, "minecraft:firework_rocket 4"), slot(5, "minecraft:crossbow[enchantments={quick_charge:2}]"), wait(5)]
    s += [note("shield: block in main hand"), *sel(1), look(0, 5)]
    s += hold("key.use", 20) + [wait(10)]
    s += [note("shield: block while sneaking and walking"), key("key.sneak", True)] + hold("key.use", 15) + [key("key.sneak", False), wait(5)]
    s += [key("key.forward", True)] + hold("key.use", 12) + [key("key.forward", False), wait(10)]
    s += [note("shield to the off hand, block with the crossbow selected"), tap("key.swapOffhand"), wait(5)]
    s += [*sel(2), note("crossbow: load fully (25 ticks), then fire")] + hold("key.use", 30) + [wait(10), tap("key.use"), wait(15)]
    s += [note("crossbow: release early (not charged)")] + hold("key.use", 10) + [wait(10)]
    s += [note("crossbow: load, hold past full charge, switch slot while charged")] + hold("key.use", 45) + [wait(5)]
    s += sel(1) + sel(2) + [tap("key.use"), wait(15)]
    s += [note("crossbow: firework in the off hand as projectile"), server("item replace entity golem weapon.offhand with minecraft:firework_rocket 4", 4)]
    s += hold("key.use", 30) + [wait(5), look(0, -30), tap("key.use"), wait(15)]
    s += [note("quick charge crossbow"), offhand("minecraft:air"), *sel(5), look(0, 5)] + hold("key.use", 20) + [wait(5), tap("key.use"), wait(10)]
    s += [note("crossbow loading interrupted by drop key")] + [key("key.use", True), wait(8), tap("key.drop"), wait(5), key("key.use", False), wait(10)]
    s += [note("shield in off hand blocks when main hand item has no use"), offhand("minecraft:shield"), *sel(6), key("key.use", True), wait(20), key("key.use", False), wait(10)]
    return s


def trident_riptide():
    s = start()
    s += [slot(1, "minecraft:trident"), slot(2, "minecraft:trident[enchantments={riptide:3}]"),
          slot(3, "minecraft:trident[enchantments={loyalty:3}]"), wait(5)]
    s += [note("trident: hold 15 ticks and throw"), *sel(1), look(0, -10)] + hold("key.use", 15) + [wait(30)]
    s += [note("trident (loyalty): short hold, no throw; then a throw that returns"), *sel(3)] + hold("key.use", 5) + [wait(5)]
    s += hold("key.use", 14) + [wait(80)]
    s += [note("riptide on dry land: cannot start using"), *sel(2)] + hold("key.use", 15) + [wait(10)]
    s += [note("riptide in water"), server("fill -2 -61 -2 2 -60 2 minecraft:water", 20), look(0, -40)]
    s += hold("key.use", 15) + [wait(60)]
    s += [server("fill -2 -61 -2 2 -60 2 minecraft:air", 2), server("fill -2 -61 -2 2 -61 2 minecraft:grass_block", 2),
          server("tp golem 0.5 -60 0.5 0 0", 20)]
    s += [note("riptide in rain"), server("weather rain", 40), look(90, -45)] + hold("key.use", 15) + [wait(60)]
    s += [note("riptide in rain, released too early"), server("tp golem 0.5 -60 0.5 0 0", 20)] + hold("key.use", 6) + [wait(10)]
    s += [server("weather clear", 10)]
    return s


def spear():
    s = start("summon minecraft:zombie 0.5 -60 3.5 {NoAI:1b,Rotation:[180f,0f],Health:200f,attributes:[{id:\"minecraft:max_health\",base:200}]}",
              "summon minecraft:cow 3.5 -60 6.5 {NoAI:1b}")
    s += [slot(1, "minecraft:copper_spear"), slot(2, "minecraft:iron_spear"), slot(3, "minecraft:diamond_spear"), wait(5)]
    s += [note("spear: stab (attack) at a zombie"), *sel(1)] + attack_at(0.5, -59.0, 3.5, 25)
    s += [tap("key.attack"), wait(3), tap("key.attack"), wait(25)]
    s += [note("spear: stab at air and at a block"), look(0, -30), tap("key.attack"), wait(20)] + attack_at(2.5, -60.0, 1.5, 20)
    s += [note("spear: charge (use) standing")] + [lookat(0.5, -59.0, 3.5)] + hold("key.use", 40) + [wait(15)]
    s += [note("spear: charge while moving toward the zombie"), server("tp golem 0.5 -60 -6.5 0 0", 20)]
    s += [key("key.forward", True), key("key.sprint", True), key("key.use", True), wait(35), key("key.use", False),
          key("key.sprint", False), key("key.forward", False), wait(20)]
    s += [note("other spears"), server("tp golem 0.5 -60 0.5 0 0", 20), *sel(2)] + attack_at(0.5, -59.0, 3.5, 25)
    s += hold("key.use", 20) + [wait(10), *sel(3)] + attack_at(0.5, -59.0, 3.5, 25) + hold("key.use", 12) + [wait(10)]
    return s


def bow_draw_times():
    s = start()
    s += [slot(1, "minecraft:bow"), slot(2, "minecraft:bow[enchantments={infinity:1}]"), slot(9, "minecraft:arrow 64"), wait(5), *sel(1), look(0, -15)]
    for t in [1, 2, 3, 4, 5, 7, 10, 14, 19, 20, 21, 25, 40, 72]:
        s += [note(f"bow drawn {t} ticks")] + hold("key.use", t) + [wait(8)]
    s += [note("bow drawn while sneaking and walking"), key("key.sneak", True), key("key.forward", True)] + hold("key.use", 22)
    s += [key("key.forward", False), key("key.sneak", False), wait(10)]
    s += [note("no arrows: survival cannot draw"), server("clear golem minecraft:arrow", 5)] + hold("key.use", 20) + [wait(5)]
    s += [note("infinity bow without arrows"), *sel(2)] + hold("key.use", 20) + [wait(5)]
    s += [note("creative without arrows"), cmd("gamemode creative", 10), *sel(1)] + hold("key.use", 20) + [wait(5)]
    s += [cmd("gamemode survival", 10)]
    return s


def entities_animals():
    s = start("summon minecraft:cow 0.5 -60 2.5 {NoAI:1b,Rotation:[180f,0f]}",
              "summon minecraft:cow 2.5 -60 2.5 {NoAI:1b,Rotation:[180f,0f]}",
              "summon minecraft:cow -1.5 -60 2.5 {NoAI:1b,Age:-24000,Rotation:[180f,0f]}",
              "summon minecraft:sheep -1.5 -60 -1.5 {NoAI:1b,Color:14b}",
              "summon minecraft:pig 2.5 -60 -1.5 {NoAI:1b}",
              "summon minecraft:horse 0.5 -60 -2.5 {NoAI:1b,Tame:1b}",
              "setblock -2 -60 0 minecraft:oak_fence")
    s += [slot(1, "minecraft:wheat 16"), slot(2, "minecraft:bucket"), slot(3, "minecraft:lead 2"),
          slot(4, "minecraft:name_tag[custom_name=\"Bob\"]"), slot(5, "minecraft:shears"), slot(6, "minecraft:saddle 2"),
          slot(7, "minecraft:carrot_on_a_stick"), slot(8, "minecraft:name_tag"), slot(9, "minecraft:bowl"), wait(5)]
    s += [note("feed and breed cows"), *sel(1)] + use_at(0.5, -59.2, 2.5, 10) + use_at(2.5, -59.2, 2.5, 10) + use_at(0.5, -59.2, 2.5, 10)
    s += [note("feed a baby cow")] + use_at(-1.5, -59.6, 2.5, 10)
    s += [note("milk a cow"), *sel(2)] + use_at(2.5, -59.2, 2.5, 10)
    s += [note("bucket on a baby cow (no milk)"), server("item replace entity golem hotbar.1 with minecraft:bucket", 3)] + use_at(-1.5, -59.6, 2.5, 10)
    s += [note("lead on a cow, then tie it to the fence"), *sel(3)] + use_at(0.5, -59.2, 2.5, 10) + use_at(-1.5, -59.5, 0.5, 10)
    s += [note("lead on the fence with nothing leashed")] + use_at(-1.5, -59.5, 0.5, 10)
    s += [note("named name tag on the sheep; blank name tag on the pig"), *sel(4)] + use_at(-1.0, -59.3, -1.0, 10)
    s += sel(8) + use_at(2.0, -59.5, -1.0, 10)
    s += [note("shear the sheep, then shear it again (sheared)"), *sel(5)] + use_at(-1.0, -59.3, -1.0, 10) + use_at(-1.0, -59.3, -1.0, 10)
    s += [note("saddle the pig and the horse"), *sel(6)] + use_at(2.0, -59.5, -1.0, 10) + use_at(0.5, -59.0, -2.0, 10)
    s += [note("bowl on a cow (nothing), empty hand on a cow"), *sel(9)] + use_at(2.5, -59.2, 2.5, 10)
    s += [server("item replace entity golem hotbar.8 with minecraft:air", 3)] + use_at(2.5, -59.2, 2.5, 10)
    s += [note("ride the saddled pig and dismount"), *sel(7)] + use_at(2.0, -59.5, -1.0, 15) + [tap("key.use"), wait(10), tap("key.sneak", 3), wait(20)]
    s += [note("sneak + use on an animal"), key("key.sneak", True)] + use_at(0.5, -59.2, 2.5, 10) + [key("key.sneak", False), wait(5)]
    return s


def entities_objects():
    s = start("summon minecraft:villager 0.5 -60 3.5 {NoAI:1b,Rotation:[180f,0f],VillagerData:{profession:\"minecraft:farmer\",level:2,type:\"minecraft:plains\"}}",
              "summon minecraft:villager -2.5 -60 3.5 {NoAI:1b,Rotation:[180f,0f]}",
              "setblock 3 -60 3 minecraft:stone", "setblock 3 -59 3 minecraft:stone",
              "setblock -3 -61 -2 minecraft:water",
              "setblock 2 -60 -2 minecraft:rail")
    s += [slot(1, "minecraft:armor_stand 2"), slot(2, "minecraft:iron_helmet"), slot(3, "minecraft:item_frame 2"),
          slot(4, "minecraft:diamond 4"), slot(5, "minecraft:glow_item_frame"), slot(6, "minecraft:oak_boat 2"),
          slot(7, "minecraft:minecart 2"), slot(8, "minecraft:emerald 10"), wait(5)]
    s += [note("open the farmer's trades, close"), *sel(8)] + use_at(0.5, -58.6, 3.5, 5) + [{"until": "screen", "timeout": 60}, wait(10), {"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}, wait(10)]
    s += [note("unemployed villager: shakes head (no screen)")] + use_at(-2.5, -58.6, 3.5, 15)
    s += [note("armor stand: place, equip a helmet, take it back"), *sel(1)] + use_at(2.5, -60.0, 0.5, 15)
    s += [*sel(2)] + use_at(2.5, -58.3, 0.5, 10)
    s += use_at(2.5, -58.3, 0.5, 10)
    s += [note("armor stand: sneak-use, attack twice")] + [key("key.sneak", True)] + use_at(2.5, -59.5, 0.5, 8) + [key("key.sneak", False)]
    s += attack_at(2.5, -59.5, 0.5, 6) + attack_at(2.5, -59.5, 0.5, 15)
    s += [note("item frame on a wall: place, insert, rotate, remove"), *sel(3)] + use_at(3.0, -59.5, 3.5, 10)
    s += [*sel(4)] + use_at(2.95, -59.5, 3.5, 10) + use_at(2.95, -59.5, 3.5, 8) + use_at(2.95, -59.5, 3.5, 8)
    s += attack_at(2.95, -59.5, 3.5, 10) + attack_at(2.95, -59.5, 3.5, 15)
    s += [note("glow item frame on the upper block, empty-hand use"), *sel(5)] + use_at(3.0, -58.5, 3.5, 10)
    s += use_at(2.95, -58.5, 3.5, 10)
    s += [note("boat on the ground and on water"), *sel(6)] + use_at(-1.5, -60.0, 0.5, 15) + use_at(-2.5, -60.2, -1.5, 15)
    s += [note("minecart on a rail and on grass"), *sel(7)] + use_at(2.5, -59.95, -1.5, 15) + use_at(1.5, -60.0, -0.5, 15)
    return s


def signs_waxed():
    run = "{text:\"run\",click_event:{action:\"run_command\",command:\"/say clicked\"}}"
    s = start(f"setblock 0 -60 2 minecraft:oak_sign[rotation=8]{{front_text:{{messages:[{run},\"\",\"\",\"\"]}},is_waxed:1b}}",
              f"setblock 2 -60 2 minecraft:oak_sign[rotation=8]{{front_text:{{messages:[\"plain\",\"\",\"\",\"\"]}},is_waxed:1b}}",
              f"setblock -2 -60 2 minecraft:oak_sign[rotation=8]{{front_text:{{messages:[\"edit\",\"\",\"\",\"\"]}}}}",
              "setblock 1 -57 3 minecraft:stone",
              f"setblock 1 -58 3 minecraft:oak_hanging_sign[rotation=8]{{front_text:{{messages:[{run},\"\",\"\",\"\"]}},is_waxed:1b}}",
              "setblock -1 -57 3 minecraft:stone",
              "setblock -1 -58 3 minecraft:oak_hanging_sign[rotation=8]",
              "setblock 4 -60 2 minecraft:stone",
              f"setblock 4 -60 1 minecraft:oak_wall_sign[facing=north]{{back_text:{{messages:[{run},\"\",\"\",\"\"]}},front_text:{{messages:[\"front\",\"\",\"\",\"\"]}},is_waxed:1b}}")
    s += [slot(1, "minecraft:red_dye 4"), slot(2, "minecraft:honeycomb 4"), slot(3, "minecraft:glow_ink_sac 2"),
          slot(4, "minecraft:oak_hanging_sign 4"), slot(5, "minecraft:stick"), wait(5)]
    s += [note("waxed sign with a run_command: empty hand, dye, honeycomb"), *sel(6)] + use_at(0.5, -59.5, 2.5, 10)
    s += sel(1) + use_at(0.5, -59.5, 2.5, 10) + sel(2) + use_at(0.5, -59.5, 2.5, 10)
    s += [note("waxed sign without commands: empty hand, dye"), *sel(6)] + use_at(2.5, -59.5, 2.5, 10) + sel(1) + use_at(2.5, -59.5, 2.5, 10)
    s += [note("unwaxed sign: dye, glow ink, honeycomb (waxes it), then empty hand"), *sel(1)] + use_at(-1.5, -59.5, 2.5, 10)
    s += sel(3) + use_at(-1.5, -59.5, 2.5, 10) + sel(2) + use_at(-1.5, -59.5, 2.5, 10)
    s += sel(6) + use_at(-1.5, -59.5, 2.5, 10)
    s += [note("hanging signs: chain below the waxed one with commands and below the plain one"), *sel(4)]
    s += use_at(1.5, -58.99, 3.5, 12) + use_at(-0.5, -58.99, 3.5, 12)
    s += [note("hanging sign with commands: stick in hand"), *sel(5)] + use_at(1.5, -58.5, 3.5, 10)
    s += [note("wall sign: front side (no commands), then walk behind the sign is impossible (wall); back text faces the wall")]
    s += [server("tp golem 4.5 -60 -1.5 0 0", 20), *sel(6)] + use_at(4.5, -59.5, 1.1, 10) + sel(1) + use_at(4.5, -59.5, 1.1, 10)
    s += [note("standing sign seen from behind (back side)"), server("tp golem 0.5 -60 4.5 180 0", 20), *sel(6)] + use_at(0.5, -59.5, 2.5, 10)
    s += [note("unwaxed sign: empty hand opens the editor (server), close it"), server("tp golem -1.5 -60 0.5 0 0", 20)]
    s += [server("setblock -2 -60 2 minecraft:oak_sign[rotation=8]", 5)] + use_at(-1.5, -59.5, 2.5, 20)
    s += [{"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}, wait(10)]
    return s


def dark_crops():
    s = start("fill -4 -61 -4 4 -56 4 minecraft:stone hollow",
              "setblock 1 -61 2 minecraft:farmland", "setblock -1 -61 2 minecraft:farmland",
              "setblock 2 -61 -1 minecraft:farmland", "setblock 0 -61 3 minecraft:farmland",
              "setblock -2 -61 -2 minecraft:mycelium")
    s += [slot(1, "minecraft:wheat_seeds 16"), slot(2, "minecraft:brown_mushroom 8"), slot(3, "minecraft:torch 8"),
          slot(4, "minecraft:red_mushroom 8"), slot(5, "minecraft:carrot 8"), slot(6, "minecraft:pitcher_pod 2"), wait(40)]
    s += [note("darkness: seeds on farmland (fail), mushrooms on stone (ok), mushroom on mycelium"), *sel(1)] + use_at(1.5, -60.07, 2.5, 10)
    s += sel(2) + use_at(2.5, -60.0, 0.5, 10) + sel(4) + use_at(-1.5, -60.0, -0.5, 10) + sel(2) + use_at(-1.5, -60.0, -1.5, 10)
    s += [note("pitcher pod in the dark"), *sel(6)] + use_at(0.5, -60.07, 3.5, 10)
    s += [note("place a torch, plant next to it on the very next tick (client light)"), *sel(3)] + [lookat(-0.5, -60.0, 1.5)]
    s += [tap("key.use"), wait(1), tap("key.hotbar.1"), wait(1), lookat(-0.5, -60.07, 2.5, 1), tap("key.use"), wait(15)]
    s += [note("torch light: mushroom next to the torch fails (>= 13), farther ok"), *sel(2)] + use_at(0.5, -60.0, 1.5, 10) + use_at(-2.5, -60.0, 2.5, 10)
    s += [note("seeds after the server's light arrived"), *sel(5)] + use_at(2.5, -60.07, -0.5, 10)
    s += [note("break the torch (light goes away), plant again"), lookat(-0.5, -60.6, 1.5), tap("key.attack"), wait(2), *sel(1)]
    s += [lookat(1.5, -60.07, 2.5, 2), tap("key.use"), wait(15)]
    s += [note("open the roof: sky light"), server("fill -4 -56 -4 4 -56 4 minecraft:air", 40), *sel(1)] + use_at(1.5, -60.07, 2.5, 10)
    s += sel(2) + use_at(2.5, -60.0, -2.5, 10) + sel(6) + use_at(0.5, -60.07, 3.5, 10)
    return s


def clean():
    """Remove placed (flowing) water and lava above the ground; the sources at y=-61 stay."""
    return [server("fill -4 -60 -4 4 -59 4 minecraft:air replace minecraft:water", 2),
            server("fill -4 -60 -4 4 -59 4 minecraft:air replace minecraft:lava", 5)]


def buckets_cauldrons():
    s = start("setblock 0 -61 2 minecraft:water", "setblock 2 -61 2 minecraft:lava", "setblock -2 -60 2 minecraft:powder_snow",
              "setblock 0 -60 -2 minecraft:cauldron", "setblock 2 -60 -2 minecraft:water_cauldron[level=3]",
              "setblock -2 -60 -2 minecraft:lava_cauldron", "setblock 2 -60 0 minecraft:powder_snow_cauldron[level=3]",
              "setblock -2 -60 0 minecraft:oak_slab", "setblock -3 -60 1 minecraft:oak_fence",
              "setblock 3 -60 -1 minecraft:water_cauldron[level=1]")
    s += [slot(1, "minecraft:bucket 8"), slot(2, "minecraft:water_bucket"), slot(3, "minecraft:lava_bucket"),
          slot(4, "minecraft:powder_snow_bucket"), slot(5, "minecraft:cod_bucket"), slot(6, "minecraft:glass_bottle 4"),
          slot(7, "minecraft:potion[potion_contents={potion:\"minecraft:water\"}] 2"), slot(8, "minecraft:axolotl_bucket"),
          slot(9, "minecraft:milk_bucket"), wait(5)]
    s += [note("empty bucket: water source, lava source, powder snow"), *sel(1)]
    s += use_at(0.5, -60.2, 2.5, 8) + use_at(2.5, -60.2, 2.5, 8) + use_at(-1.5, -59.5, 2.0, 8)
    s += [note("empty bucket: water / lava / powder snow cauldrons, and the level-1 water cauldron")]
    s += use_at(2.5, -59.2, -1.5, 8) + use_at(-1.5, -59.2, -1.5, 8) + use_at(2.5, -59.2, 0.5, 8) + use_at(3.5, -59.2, -0.5, 8)
    s += [note("water bucket: into the empty cauldron, the slab (waterlog), the fence side, on grass"), *sel(2)] + use_at(0.5, -59.2, -1.5, 8)
    s += [slot(2, "minecraft:water_bucket"), *sel(2)] + use_at(-1.5, -59.5, 0.5, 8)
    s += [slot(2, "minecraft:water_bucket"), *sel(2)] + use_at(-2.5, -59.3, 1.5, 8)
    s += [slot(2, "minecraft:water_bucket"), *sel(2)] + use_at(1.5, -60.0, 3.5, 8) + clean()
    s += [note("lava bucket into the (now water) cauldron, on grass"), *sel(3)] + use_at(0.5, -59.2, -1.5, 8)
    s += [slot(3, "minecraft:lava_bucket"), *sel(3)] + use_at(2.5, -60.0, 3.5, 8) + clean()
    s += [note("powder snow bucket on grass and into the emptied cauldron"), *sel(4)] + use_at(-0.5, -60.0, 1.5, 8)
    s += [slot(4, "minecraft:powder_snow_bucket"), *sel(4)] + use_at(2.5, -59.2, -1.5, 8)
    s += [note("cod bucket and axolotl bucket on grass"), *sel(5)] + use_at(3.5, -60.0, 1.5, 10) + clean() + sel(8) + use_at(0.5, -60.0, -0.5, 10) + clean()
    s += [note("bottle and water potion on cauldrons"), server("setblock 0 -60 -2 minecraft:water_cauldron[level=3]", 3), *sel(6)]
    s += use_at(0.5, -59.2, -1.5, 8) + use_at(0.5, -59.2, -1.5, 8) + sel(7) + use_at(0.5, -59.2, -1.5, 8)
    s += [server("setblock 0 -60 -2 minecraft:cauldron", 3)] + use_at(0.5, -59.2, -1.5, 8)
    s += [note("bucket in the air, milk bucket on a block"), *sel(1), look(0, -40), tap("key.use"), wait(6), *sel(9)] + use_at(1.5, -60.0, -0.5, 8)
    return s


def fire():
    s = start("gamerule tnt_explodes false",
              "fill 0 -61 3 3 -61 3 minecraft:obsidian", "fill 0 -57 3 3 -57 3 minecraft:obsidian",
              "fill 0 -60 3 0 -58 3 minecraft:obsidian", "fill 3 -60 3 3 -58 3 minecraft:obsidian",
              "setblock -2 -60 2 minecraft:campfire[lit=false]", "setblock -1 -60 3 minecraft:candle[lit=false]",
              "setblock -3 -60 0 minecraft:tnt", "setblock 2 -60 -2 minecraft:candle_cake",
              "setblock -2 -59 -2 minecraft:netherrack", "setblock -2 -60 -2 minecraft:stone")
    s += [slot(1, "minecraft:flint_and_steel"), slot(2, "minecraft:fire_charge 8"), wait(5)]
    s += [note("flint: inside the obsidian frame, on the inner face of the top (fire needs the portal)"), *sel(1)]
    s += use_at(1.5, -57.0, 3.5, 30)
    s += [server("fill 1 -60 3 2 -58 3 minecraft:air", 10)]
    s += [note("flint: on the frame's bottom (fire survives)")] + use_at(1.5, -60.0, 3.5, 30)
    s += [server("fill 1 -60 3 2 -58 3 minecraft:air", 10)]
    s += [note("flint: campfire, candle, candle cake, tnt, netherrack top, grass side")] + use_at(-1.5, -59.6, 2.5) + use_at(-0.5, -59.7, 3.5)
    s += use_at(2.5, -59.6, -1.5) + use_at(-2.5, -59.5, 0.5, 10) + use_at(-1.5, -58.0, -1.5) + use_at(1.5, -60.0, 1.5)
    s += [server("setblock -2 -60 2 minecraft:campfire[lit=false]", 3), server("setblock -3 -60 0 minecraft:tnt", 3),
          server("setblock -1 -60 3 minecraft:candle[lit=false]", 3), server("fill -4 -60 -4 4 -58 4 minecraft:air replace minecraft:fire", 5)]
    s += [note("fire charge: same targets"), *sel(2)] + use_at(-1.5, -59.6, 2.5) + use_at(-0.5, -59.7, 3.5) + use_at(-2.5, -59.5, 0.5, 10)
    s += use_at(1.5, -60.0, -0.5) + use_at(1.5, -60.0, 3.5, 30)
    s += [note("fire charge into the air"), look(0, -45), tap("key.use"), wait(10)]
    return s


def pearl_eye_fishing():
    s = start("fill -3 -63 4 3 -61 9 minecraft:water", "setblock 2 -60 -2 minecraft:end_portal_frame[facing=north]",
              "setblock -2 -60 -2 minecraft:end_portal_frame[facing=north,eye=true]",
              "summon minecraft:cow -3.5 -60 1.5 {NoAI:1b}")
    s += [slot(1, "minecraft:ender_pearl 4"), slot(2, "minecraft:ender_eye 4"), slot(3, "minecraft:fishing_rod"), wait(5)]
    s += [note("ender pearl: throw, cooldown, throw again"), *sel(1), look(0, -20), tap("key.use"), wait(5), tap("key.use"), wait(40), tap("key.use"), wait(60)]
    s += [server("tp golem 0.5 -60 0.5 0 0", 20)]
    s += [note("eye of ender: into a frame, into a filled frame, in the air"), *sel(2)] + use_at(2.5, -59.2, -1.5, 10) + use_at(-1.5, -59.2, -1.5, 10)
    s += [look(0, -20), tap("key.use"), wait(30)]
    s += [note("fishing rod: cast into water, wait, reel in"), *sel(3), look(0, 20), tap("key.use"), wait(50), tap("key.use"), wait(20)]
    s += [note("fishing rod: cast and reel right away"), tap("key.use"), wait(4), tap("key.use"), wait(15)]
    s += [note("fishing rod: hook the cow and pull"), lookat(-3.5, -59.3, 1.5), tap("key.use"), wait(25), tap("key.use"), wait(20)]
    s += [note("fishing rod: cast, switch slot (line breaks)"), look(0, 20), tap("key.use"), wait(20), *sel(1), wait(10), *sel(3), wait(5)]
    return s


def fireworks_glide():
    s = start()
    s += [server("item replace entity golem armor.chest with minecraft:elytra", 3), slot(1, "minecraft:firework_rocket 16"),
          slot(2, "minecraft:firework_rocket[fireworks={flight_duration:3}] 4"), wait(5), *sel(1)]
    s += [note("firework on the ground"), *use_at(1.5, -60.0, 2.5, 20)]
    s += [note("firework in the air while standing (nothing)"), look(0, -30), tap("key.use"), wait(10)]
    s += [note("jump off a height, glide, boost twice"), server("tp golem 0.5 -20 0.5 0 0", 20), wait(5), tap("key.jump", 2), wait(3), tap("key.jump", 2), wait(5)]
    s += [{"until": "fallFlying", "timeout": 60}, look(0, 10), tap("key.use"), wait(30), tap("key.use"), wait(40)]
    s += [note("long-flight rocket, slot change while gliding"), *sel(2), tap("key.use"), wait(20), *sel(1), wait(20), {"until": "onGround", "timeout": 400}, wait(10)]
    return s


def eating():
    s = start("effect give golem minecraft:hunger 20 255 true")
    s += [slot(1, "minecraft:cooked_beef 8"), slot(2, "minecraft:golden_apple 2"), slot(3, "minecraft:potion[potion_contents={potion:\"minecraft:healing\"}]"),
          slot(4, "minecraft:milk_bucket"), slot(5, "minecraft:honey_bottle 2"), slot(6, "minecraft:suspicious_stew"),
          slot(7, "minecraft:dried_kelp 8"), slot(8, "minecraft:chorus_fruit 2"), slot(9, "minecraft:ominous_bottle"), wait(140)]
    for n, t in [(1, 40), (2, 40), (3, 40), (4, 40), (5, 50), (6, 40), (7, 25), (9, 40)]:
        s += [note(f"consume slot {n}"), *sel(n)] + hold("key.use", t) + [wait(10)]
    s += [note("chorus fruit (teleports)"), server("effect give golem minecraft:hunger 10 255 true", 100), *sel(8)] + hold("key.use", 40) + [wait(20)]
    s += [server("tp golem 0.5 -60 0.5 0 0", 20)]
    s += [note("interrupted: release early, switch slot mid-eat, sneak mid-eat, walk while eating"), *sel(1)] + hold("key.use", 12) + [wait(10)]
    s += [key("key.use", True), wait(15), tap("key.hotbar.7"), wait(10), key("key.use", False), wait(10), *sel(1)]
    s += [key("key.use", True), wait(10), tap("key.sneak", 5), wait(10), key("key.forward", True), wait(20), key("key.forward", False), key("key.use", False), wait(10)]
    s += [note("full hunger: cannot eat beef, can eat golden apple and drink"), server("effect give golem minecraft:saturation 5 255 true", 40), *sel(1)]
    s += hold("key.use", 20) + [wait(5), *sel(2)] + hold("key.use", 40) + [wait(5), slot(3, "minecraft:potion"), *sel(3)] + hold("key.use", 40) + [wait(10)]
    s += [note("hold use across the end of eating (eats again)"), server("effect give golem minecraft:hunger 10 255 true", 100), *sel(1)] + hold("key.use", 75) + [wait(10)]
    return s


def using_keys():
    s = start("setblock 0 -60 2 minecraft:stone", "setblock 1 -60 2 minecraft:oak_log", "effect give golem minecraft:hunger 10 255 true")
    s += [slot(1, "minecraft:bow"), slot(2, "minecraft:cooked_beef 8"), slot(3, "minecraft:iron_pickaxe"), slot(4, "minecraft:shield"),
          slot(5, "minecraft:stone 4"), slot(9, "minecraft:arrow 32"), wait(100), look(0, -10)]
    s += [note("bow drawn: number key"), *sel(1), key("key.use", True), wait(10), tap("key.hotbar.2"), wait(5), key("key.use", False), wait(5)]
    s += [note("bow drawn: scroll down / up"), *sel(1), key("key.use", True), wait(10), {"scroll": -1}, wait(5), {"scroll": 1}, wait(5), key("key.use", False), wait(5)]
    s += [note("bow drawn: drop key, swap offhand"), *sel(1), key("key.use", True), wait(8), tap("key.drop"), wait(5), key("key.use", False), wait(5)]
    s += [slot(1, "minecraft:bow"), *sel(1), key("key.use", True), wait(8), tap("key.swapOffhand"), wait(8), key("key.use", False), wait(5), tap("key.swapOffhand"), wait(5)]
    s += [note("eating: swap offhand, scroll, drop"), *sel(2), key("key.use", True), wait(10), tap("key.swapOffhand"), wait(10), key("key.use", False), wait(5)]
    s += [tap("key.swapOffhand"), wait(5), key("key.use", True), wait(10), {"scroll": 1}, wait(5), key("key.use", False), wait(5)]
    s += [*sel(2), key("key.use", True), wait(10), tap("key.drop"), wait(10), key("key.use", False), wait(5)]
    s += [note("mining: number key, scroll, drop, swap offhand mid-break"), *sel(3), lookat(0.5, -59.5, 2.0)]
    s += [key("key.attack", True), wait(8), tap("key.hotbar.5"), wait(6), tap("key.hotbar.3"), wait(6), {"scroll": 1}, wait(5), {"scroll": -1}, wait(5)]
    s += [tap("key.drop"), wait(6), key("key.attack", False), wait(5), slot(3, "minecraft:iron_pickaxe"), *sel(3)]
    s += [key("key.attack", True), wait(8), tap("key.swapOffhand"), wait(10), tap("key.swapOffhand"), wait(30), key("key.attack", False), wait(5)]
    s += [note("shield up: switch slot, use with other hand"), offhand("minecraft:shield"), *sel(5), lookat(1.5, -59.5, 3.0)]
    s += [key("key.use", True), wait(10), tap("key.hotbar.6"), wait(10), key("key.use", False), wait(10)]
    s += [note("attack while using (bow drawn)"), *sel(1), look(0, -10), key("key.use", True), wait(10), tap("key.attack"), wait(10), key("key.use", False), wait(10)]
    return s


def pick_block():
    s = start("setblock 0 -60 2 minecraft:stone", "setblock 1 -60 2 minecraft:chest{Items:[{Slot:0b,id:\"minecraft:diamond\",count:3}]}",
              "setblock -1 -60 2 minecraft:oak_log", "setblock 2 -60 2 minecraft:red_bed[part=foot,facing=south]",
              "setblock 2 -60 3 minecraft:red_bed[part=head,facing=south]", "setblock -2 -60 2 minecraft:water",
              "summon minecraft:cow -1.5 -60 -2.5 {NoAI:1b}", "summon minecraft:armor_stand 1.5 -60 -2.5")
    s += [slot(1, "minecraft:dirt 4"), slot(3, "minecraft:stone 2"), server("item replace entity golem inventory.5 with minecraft:oak_log 3", 3), wait(5)]
    s += [note("survival: pick stone (in hotbar), log (in main inventory), chest (absent), bed, water"), *sel(1)]
    for x, y, z in [(0.5, -59.5, 2.0), (-0.5, -59.5, 2.0), (1.5, -59.5, 2.0), (2.5, -59.5, 2.0), (-1.5, -59.9, 2.5)]:
        s += [lookat(x, y, z), tap("key.pickItem"), wait(8)]
    s += [note("survival: pick a cow, an armor stand")] + [lookat(-1.5, -59.3, -2.5), tap("key.pickItem"), wait(8), lookat(1.5, -59.3, -2.5), tap("key.pickItem"), wait(8)]
    s += [note("creative: the same, then ctrl+pick on the chest"), cmd("gamemode creative", 10), *sel(1)]
    for x, y, z in [(0.5, -59.5, 2.0), (-0.5, -59.5, 2.0), (1.5, -59.5, 2.0), (2.5, -59.5, 2.0), (-1.5, -59.3, -2.5), (1.5, -59.3, -2.5)]:
        s += [lookat(x, y, z), tap("key.pickItem"), wait(8)]
    s += [lookat(1.5, -59.5, 2.0), {"raw": 341, "down": True}, tap("key.pickItem"), wait(2), {"raw": 341, "down": False}, wait(8)]
    s += [note("creative: pick into a full hotbar, pick at the sky")]
    for n in range(1, 10):
        s += [slot(n, f"minecraft:{['sand','gravel','glass','oak_planks','cobblestone','bricks','granite','diorite','andesite'][n - 1]}")]
    s += [*sel(4), lookat(0.5, -59.5, 2.0), tap("key.pickItem"), wait(8), look(0, -60), tap("key.pickItem"), wait(8), cmd("gamemode survival", 10)]
    return s


def adventure():
    s = start("setblock 0 -60 2 minecraft:stone", "setblock 1 -60 2 minecraft:dirt", "setblock -1 -60 2 minecraft:oak_log",
              "setblock 2 -60 1 minecraft:oak_door", "setblock -2 -60 1 minecraft:chest", "setblock 2 -60 -1 minecraft:lever")
    s += [slot(1, "minecraft:diamond_pickaxe[can_break={blocks:\"minecraft:stone\"}]"), slot(2, "minecraft:diamond_pickaxe"),
          slot(3, "minecraft:cobblestone[can_place_on={blocks:\"minecraft:grass_block\"}] 8"), slot(4, "minecraft:cobblestone 8"),
          slot(5, "minecraft:water_bucket"), slot(6, "minecraft:oak_log[can_place_on={blocks:[\"minecraft:stone\",\"minecraft:dirt\"]}] 4"),
          slot(7, "minecraft:flint_and_steel[can_place_on={blocks:\"minecraft:grass_block\"}]"), slot(8, "minecraft:bone_meal 4"), wait(5)]
    s += [cmd("gamemode adventure", 10)]
    s += [note("adventure: can_break pickaxe on stone (breaks) and on dirt (no)"), *sel(1), lookat(0.5, -59.5, 2.0), key("key.attack", True), wait(40), key("key.attack", False), wait(5)]
    s += [lookat(1.5, -59.5, 2.0), key("key.attack", True), wait(20), key("key.attack", False), wait(5)]
    s += [note("plain pickaxe on the log (no)"), *sel(2), lookat(-0.5, -59.5, 2.0), key("key.attack", True), wait(20), key("key.attack", False), wait(5)]
    s += [note("can_place_on cobblestone on grass (ok), on the log (no); plain cobblestone (no)"), *sel(3)] + use_at(1.5, -60.0, -0.5) + use_at(-0.5, -59.0, 2.5)
    s += sel(4) + use_at(-1.5, -60.0, -0.5)
    s += [note("water bucket (no), log on dirt side (ok), flint on grass (ok), bone meal on grass (no)"), *sel(5)] + use_at(0.5, -60.0, -1.5)
    s += sel(6) + use_at(1.5, -59.5, 1.95) + sel(7) + use_at(-0.5, -60.0, -1.5) + sel(8) + use_at(1.5, -60.0, -2.5)
    s += [note("adventure: door, chest, lever still work"), *sel(9)] + use_at(2.5, -59.5, 1.2) + use_at(2.5, -59.5, 1.2)
    s += use_at(-1.5, -59.5, 1.5, 5) + [{"until": "screen", "timeout": 40}, wait(5), {"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}, wait(10)]
    s += use_at(2.5, -59.6, -0.5)
    s += [cmd("gamemode survival", 10)]
    return s


def spectator():
    s = start("setblock 0 -60 2 minecraft:chest{Items:[{Slot:0b,id:\"minecraft:diamond\",count:3}]}", "setblock 2 -60 2 minecraft:oak_door",
              "setblock -2 -60 2 minecraft:lever", "summon minecraft:cow -1.5 -60 -2.5 {NoAI:1b}", "setblock 1 -60 -2 minecraft:crafting_table")
    s += [slot(1, "minecraft:stone 8"), slot(2, "minecraft:flint_and_steel"), slot(3, "minecraft:ender_pearl 2"), wait(5)]
    s += [cmd("gamemode spectator", 15)]
    s += [note("spectator: chest opens read-only"), *use_at(0.5, -59.5, 2.0, 5), {"until": "screen", "timeout": 40}, wait(5)]
    s += [{"click": {"slot": 0}}, wait(5), {"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}, wait(10)]
    s += [note("spectator: door, lever, crafting table, block placement, attack a block")] + use_at(2.5, -59.5, 2.0) + use_at(-1.5, -59.6, 2.0) + use_at(1.5, -59.5, -1.5, 10)
    s += [lookat(1.5, -60.0, 0.5), tap("key.use"), wait(5), tap("key.attack"), wait(5)]
    s += [note("spectator: left-click the cow (spectate it), sneak to leave"), lookat(-1.5, -59.3, -2.5), tap("key.attack"), wait(20), tap("key.sneak", 3), wait(20)]
    s += [note("spectator: hotbar keys open the spectator menu, scroll changes fly speed"), tap("key.hotbar.1"), wait(10), tap("key.hotbar.1"), wait(10)]
    s += [{"scroll": 1}, wait(5), {"scroll": -1}, wait(5), {"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}, wait(10)]
    s += [note("spectator: use key in the air, pick block"), look(0, -10), tap("key.use"), wait(5), lookat(0.5, -59.5, 2.0), tap("key.pickItem"), wait(5)]
    s += [cmd("gamemode survival", 10)]
    return s


def shulker_lid():
    esc = [{"raw": 256, "down": True}, wait(1), {"raw": 256, "down": False}]
    s = start("setblock 0 -60 3 minecraft:shulker_box[facing=up]", "setblock 3 -60 3 minecraft:shulker_box[facing=west]",
              "setblock 0 -60 7 minecraft:purple_shulker_box[facing=north]", "setblock 0 -60 10 minecraft:shulker_box[facing=up]",
              "setblock 0 -59 10 minecraft:stone")
    s += [note("standing on top of an upward box: open (the lid lifts the player), close (falls back)"),
          server("tp golem 0.5 -59 3.5 0 90", 20), look(0, 90, 3), tap("key.use"), {"until": "screen", "timeout": 60}, wait(20), *esc, wait(25)]
    s += [note("again, closing after 3 ticks while the lid is still rising"), tap("key.use"), {"until": "screen", "timeout": 60}, wait(3), *esc, wait(25)]
    s += [note("pressed against a west-facing box: opening pushes the player west, then walk into the closing lid"),
          server("tp golem 2.6 -60 3.5 -90 0", 20), lookat(3.0, -59.5, 3.5, 4), tap("key.use"), {"until": "screen", "timeout": 60}, wait(15), *esc,
          key("key.forward", True), wait(25), key("key.forward", False), wait(10)]
    s += [note("north-facing box: stand in the lid's way, open, close at once, walk into it while it closes"),
          server("tp golem 0.5 -60 5.6 180 0", 20), lookat(0.5, -59.5, 7.0, 4), tap("key.use"), {"until": "screen", "timeout": 60}, wait(4), *esc,
          key("key.forward", True), wait(20), key("key.forward", False), wait(10)]
    s += [note("jump on top of the open-and-closing box"), server("tp golem 0.5 -60 5.6 180 0", 20), lookat(0.5, -59.5, 7.0, 4), tap("key.use"),
          {"until": "screen", "timeout": 60}, wait(12), *esc, key("key.forward", True), tap("key.jump", 3), wait(15), key("key.forward", False), wait(20)]
    s += [note("box with a block on its lid (cannot open: no screen)"), server("tp golem 0.5 -60 8.6 0 0", 20), lookat(0.5, -59.5, 10.0, 4), tap("key.use"), wait(20)]
    s += [note("sneaking on top of an opening box"), server("setblock 0 -59 10 minecraft:air", 5), server("tp golem 0.5 -59 10.5 0 90", 20), look(0, 90, 3), key("key.sneak", True), tap("key.use"),
          {"until": "screen", "timeout": 60}, wait(15), *esc, wait(20), key("key.sneak", False), wait(10)]
    return s


SCRIPTS = {
    "shield-crossbow": shield_crossbow,
    "trident-riptide": trident_riptide,
    "spear": spear,
    "bow-draw-times": bow_draw_times,
    "entities-animals": entities_animals,
    "entities-objects": entities_objects,
    "signs-waxed": signs_waxed,
    "dark-crops": dark_crops,
    "buckets-cauldrons": buckets_cauldrons,
    "fire": fire,
    "pearl-eye-fishing": pearl_eye_fishing,
    "fireworks-glide": fireworks_glide,
    "eating": eating,
    "using-keys": using_keys,
    "pick-block": pick_block,
    "adventure": adventure,
    "spectator": spectator,
    "shulker-lid": shulker_lid,
}

if __name__ == "__main__":
    for name, f in SCRIPTS.items():
        write(name, f())
        print(name)
