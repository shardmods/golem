#!/usr/bin/env python3
"""Writes the starter corpus scripts (lab/scripts/corpus/*.jsonl). Script format: lab/SCRIPTS.md.

Coordinates refer to the world presets in lab/worlds (superflat ground: feet at y=-60; the course's
lane runs toward +Z from spawn 0,-60,0; chest/table/furnace/anvil at x=4; pond at x=-12..-5).
The recording player is `golem` (op). `server` steps run on the server console (not in the tape as
client output); `cmd` steps are typed into chat by the client like a human would.
"""
import json
from pathlib import Path

OUT = Path(__file__).resolve().parent / "corpus"
OUT.mkdir(exist_ok=True)


def write(name, meta, steps):
    lines = [json.dumps({"meta": meta})] + [json.dumps(s) for s in steps]
    (OUT / f"{name}.jsonl").write_text("\n".join(lines) + "\n")


def wait(n):
    return {"wait": n}


def key(k, down):
    return {"key": k, "down": down}


def tap(k, ticks=1):
    return {"tap": k, "ticks": ticks}


def server(c, after=5):
    return {"server": c, "after": after}


def cmd(c, after=2):
    return {"cmd": c, "after": after}


def until(c, timeout=400):
    return {"until": c, "timeout": timeout}


def hold(k, ticks):
    return [key(k, True), wait(ticks), key(k, False)]


def tp(x, y, z, yaw=0, pitch=0):
    return server(f"tp golem {x} {y} {z} {yaw} {pitch}", after=10)


SETTLE = [wait(40)]

# ---------------------------------------------------------------- 1. idle
write("idle-60s", {"world": "flat", "timeout": 300}, [wait(1200)])

# ---------------------------------------------------------------- 2. walk / jump / sprint / sneak
write("walk-jump-sprint-sneak", {"world": "flat"}, SETTLE + [
    key("key.forward", True), wait(40), tap("key.jump", 2), wait(20),
    key("key.sprint", True), wait(40), tap("key.jump", 2), wait(12), tap("key.jump", 2), wait(12), tap("key.jump", 2), wait(20),
    key("key.sprint", False), wait(10),
    {"turn": [600, 0], "ticks": 20}, wait(5),
    key("key.forward", False), wait(10),
    key("key.sneak", True), wait(5), key("key.forward", True), wait(30), key("key.forward", False), wait(5), key("key.sneak", False), wait(10),
    *hold("key.left", 15), *hold("key.right", 15), *hold("key.back", 15),
    key("key.forward", True), key("key.left", True), wait(20), key("key.left", False), key("key.right", True), wait(20),
    key("key.right", False), key("key.forward", False), wait(5),
    # double-tap forward to sprint
    tap("key.forward", 2), wait(3), key("key.forward", True), wait(30), key("key.forward", False), wait(10),
    # held jump (auto-repeat) while walking, then sprint-jump with strafing and turning
    key("key.forward", True), key("key.jump", True), wait(40), key("key.jump", False),
    key("key.sprint", True), key("key.jump", True), {"turn": [-900, 0], "ticks": 30}, key("key.jump", False), key("key.sprint", False),
    key("key.forward", False), wait(10),
    {"turn": [-300, 200], "ticks": 10}, {"turn": [0, -500], "ticks": 10}, {"turn": [137, 61], "ticks": 1}, wait(5),
    # sneak toggling while moving backwards, jump while sneaking
    key("key.back", True), key("key.sneak", True), wait(10), tap("key.jump", 2), wait(15), key("key.sneak", False), wait(5), key("key.back", False),
    wait(20),
])

# ---------------------------------------------------------------- 3. obstacle course
write("obstacle-course", {"world": "course", "timeout": 600}, SETTLE + [
    key("key.forward", True),
    until("z>12.4", 600), key("key.jump", True), until("z>17.4", 600), key("key.jump", False),       # water
    # powder snow: sink in and freeze for a while, then get leather boots (which let you climb out of it)
    until("z>36.4", 1200), wait(60), server("item replace entity golem armor.feet with minecraft:leather_boots"),
    key("key.jump", True), until("z>39.4", 1200), key("key.jump", False),
    until("z>49.0", 1200),                                                                          # gate, door, trapdoor, scaffolding
    until("z>53.5", 1200),                                                                          # ladder up, vines down
    # bubble columns: up through the rising one, then sidestep the dragging one (it pins a swimmer to the floor)
    until("z>55.4", 600), key("key.jump", True), until("z>57.1", 600), key("key.left", True), until("x>1.25", 400),
    key("key.left", False), until("z>59.4", 800), key("key.jump", False),
    until("z>61.5", 400), key("key.forward", False), wait(20),
    # a short dip into the dragging bubble column
    tp(0.5, -60, 58.5, 0, 0), wait(40), tp(0.5, -60, 61.5, 0, 0),
    # back through the scaffolding: climb it with jump, descend with sneak
    tp(0.5, -60, 46.2, 0, 0), key("key.forward", True), wait(12), key("key.forward", False),
    key("key.jump", True), wait(15), key("key.jump", False), wait(5), *hold("key.sneak", 20), wait(10),
    # slime bounce and honey slide
    tp(0.5, -52, 25.5, 0, 0), until("onGround", 200), wait(40),
    tp(0.5, -60, 29.5, 180, 0), *hold("key.forward", 40), tap("key.jump", 2), wait(30),
    # soul sand + ice with sprint
    tp(0.5, -60, 33.0, 180, 0), key("key.forward", True), key("key.sprint", True), wait(120), key("key.sprint", False), key("key.forward", False),
    wait(20),
])

# ---------------------------------------------------------------- 4. swim
write("swim", {"world": "course"}, SETTLE + [
    tp(-8.5, -60, 1.5, 0, 0),
    key("key.forward", True), until("inWater", 200), wait(10),
    key("key.sprint", True), {"turn": [0, 260], "ticks": 8}, wait(25),          # dive: sprint-swim downwards
    {"turn": [0, -260], "ticks": 8}, wait(20), {"turn": [300, -150], "ticks": 10}, wait(20),
    key("key.sprint", False), key("key.forward", False),
    key("key.jump", True), wait(40), key("key.jump", False),                      # float up
    key("key.sneak", True), wait(25), key("key.sneak", False),                    # sink
    key("key.jump", True), key("key.forward", True), {"look": [0, 0], "ticks": 10}, wait(60),
    until("z>20.6", 600), key("key.jump", False), wait(10), key("key.forward", False), wait(20),
])

# ---------------------------------------------------------------- 5. break + place in survival
write("break-place-survival", {"world": "flat"}, SETTLE + [
    server("give golem minecraft:cobblestone 16"), server("give golem minecraft:iron_pickaxe 1"), server("give golem minecraft:oak_planks 8"),
    wait(10),
    tap("key.hotbar.3"), wait(5),
    {"lookat": [0.5, -60.0, 2.5], "ticks": 10}, wait(5),
    *hold("key.attack", 30), wait(10),                                # dig the grass block by hand
    tap("key.hotbar.1"), wait(5),
    {"lookat": [0.5, -61.0, 2.5], "ticks": 5}, tap("key.use", 1), wait(8),   # fill the hole with cobble
    {"lookat": [1.5, -60.0, 2.5], "ticks": 5}, tap("key.use", 1), wait(8),   # one on top of the ground
    {"lookat": [1.5, -59.0, 2.5], "ticks": 5}, tap("key.use", 1), wait(8),   # and a pillar
    {"lookat": [-1.5, -60.0, 2.5], "ticks": 8}, key("key.use", True), wait(12), key("key.use", False), wait(5),  # held use: repeat placing
    tap("key.hotbar.2"), wait(5),
    {"lookat": [1.5, -58.4, 2.5], "ticks": 8}, *hold("key.attack", 25), wait(5),   # mine cobble with the pickaxe
    {"lookat": [1.5, -59.4, 2.5], "ticks": 5}, key("key.attack", True), wait(6), key("key.attack", False), wait(10),  # abort a dig
    key("key.attack", True), wait(25), {"lookat": [0.5, -60.4, 2.5], "ticks": 5}, wait(25), key("key.attack", False),   # dig through, retarget
    wait(10),
    tap("key.pickItem"), wait(5), tap("key.swapOffhand"), wait(5), tap("key.drop"), wait(5),
    {"scroll": -1}, wait(3), {"scroll": 1}, wait(3),
    # place against a block while sneaking, jump-place under self
    {"look": [0, 90], "ticks": 5}, tap("key.hotbar.1"), wait(3), tap("key.jump", 2), wait(3), tap("key.use", 1), wait(20),
    wait(20),
])

# ---------------------------------------------------------------- 6. creative flight
write("creative-flight", {"world": "flat"}, SETTLE + [
    cmd("gamemode creative"), wait(10),
    tap("key.jump", 1), wait(3), tap("key.jump", 1), until("flying", 40),
    key("key.jump", True), wait(25), key("key.jump", False), wait(5),
    key("key.forward", True), wait(30), key("key.sprint", True), wait(40), {"turn": [500, 100], "ticks": 20}, wait(20),
    key("key.sprint", False), key("key.forward", False), wait(15),
    key("key.sneak", True), wait(15), key("key.sneak", False), wait(5),
    *hold("key.left", 15), *hold("key.back", 15),
    tap("key.jump", 1), wait(3), tap("key.jump", 1), until("!flying", 40), until("onGround", 400), wait(10),
    # creative instant break and place
    server("give golem minecraft:stone 1"), wait(5),
    {"lookat_rel": [0, -1.62, 2.5], "ticks": 8}, tap("key.attack", 1), wait(10), tap("key.use", 1), wait(10),
    # creative inventory: take an item from the picker into the hotbar, then destroy one
    tap("key.inventory"), until("screen:CreativeModeInventoryScreen", 40), wait(5),
    {"click": {"slot": 3}}, wait(2), {"click": {"slot": 47}}, wait(2), {"click": {"slot": 5, "button": 1}}, wait(2), {"click": {"slot": 48}}, wait(2),
    {"click": {"slot": 46}}, wait(2), {"click": {"xy": [4, 4]}}, wait(5),
    {"rawtap": 256}, until("noScreen", 40), wait(5),
    tap("key.hotbar.3"), wait(5), tap("key.use", 1), wait(10),
    cmd("gamemode survival"), wait(20),
])

# ---------------------------------------------------------------- 7. inventory: chest, crafting table, own inventory
write("inventory-chest-crafting", {"world": "course"}, SETTLE + [
    tp(2.5, -60, 3.5, -90, 0), {"lookat": [4.5, -59.5, 3.5], "ticks": 5}, wait(5),
    tap("key.use"), until("container", 60), wait(5),
    {"click": {"slot": 1}}, {"click": {"slot": 54}},                       # planks -> hotbar 1
    {"click": {"slot": 0, "shift": True}},                                   # diamonds: quick move
    {"click": {"slot": 2, "button": 1}}, {"click": {"slot": 55}},          # half the sticks -> hotbar 2
    {"click": {"slot": 13}}, {"click": {"slot": 60}},                      # raw iron -> hotbar 7
    {"click": {"slot": 14}}, {"click": {"slot": 61}},                      # coal -> hotbar 8
    {"click": {"slot": 9}}, {"click": {"slot": 59}},                       # sword -> hotbar 6
    {"click": {"slot": 3}}, {"drag": [27, 28, 29, 30]}, wait(2),             # iron ingots: drag-spread over 4 slots
    {"click": {"slot": 27}}, {"click": {"slot": 27, "double": True}}, {"click": {"slot": 31}},   # double-click collect
    {"hover": 4}, tap("key.hotbar.9"), wait(3),                              # number-key swap (beef <-> hotbar 9)
    {"hover": 12}, tap("key.drop"), wait(3),                                 # Q over a slot: throw one cobblestone
    {"hover": 11}, tap("key.swapOffhand"), wait(3),                          # F over a slot: arrows to offhand
    {"click": {"slot": 10}}, {"click": {"xy": [4, 4]}}, wait(3),              # pick up the bow, drop it outside the window
    {"click": {"slot": 26, "button": 1}}, {"click": {"slot": 26, "button": 1}}, wait(3),
    tap("key.inventory"), until("noScreen", 40), wait(10),
    # crafting table: 2 planks -> sticks
    tp(2.5, -60, 5.5, -90, 0), {"lookat": [4.5, -59.5, 5.5], "ticks": 5}, wait(5),
    tap("key.use"), until("container", 60), wait(5),
    {"click": {"slot": 37}}, {"click": {"slot": 1, "button": 1}}, {"click": {"slot": 4, "button": 1}}, {"click": {"slot": 37}},
    wait(5), {"click": {"slot": 0}}, {"click": {"slot": 40}},
    {"click": {"slot": 37}}, {"click": {"slot": 1, "button": 1}}, {"click": {"slot": 37}}, wait(5),
    {"click": {"slot": 0, "shift": True}}, wait(5),                            # shift-click the result (a button)
    {"rawtap": 256}, until("noScreen", 40), wait(10),
    # own inventory 2x2 grid
    tap("key.inventory"), until("screen:InventoryScreen", 40), wait(5),
    {"click": {"slot": 36}}, {"click": {"slot": 1, "button": 1}}, {"click": {"slot": 36}}, wait(3),
    {"click": {"slot": 0}}, {"click": {"slot": 20}}, wait(3),
    {"click": {"slot": 41, "shift": True}}, wait(3),                            # sword hotbar -> inventory
    {"rawtap": 256}, until("noScreen", 40), wait(20),
])

# ---------------------------------------------------------------- 7b. furnace, anvil, villager
write("stations-furnace-anvil-villager", {"world": "course", "timeout": 600}, SETTLE + [
    server("give golem minecraft:raw_iron 3"), server("give golem minecraft:coal 2"), server("give golem minecraft:iron_sword 1"),
    server("give golem minecraft:emerald 32"), server("xp add golem 10 levels"), wait(10),
    tp(2.5, -60, 7.5, -90, 0), {"lookat": [4.5, -59.5, 7.5], "ticks": 5}, wait(5),
    tap("key.use"), until("container", 60), wait(5),
    {"click": {"slot": 30}}, {"click": {"slot": 0}}, {"click": {"slot": 31}}, {"click": {"slot": 1}},
    wait(230), {"click": {"slot": 2}}, {"click": {"slot": 35}}, wait(3),
    {"rawtap": 256}, until("noScreen", 40), wait(10),
    tp(2.5, -60, 9.5, -90, 0), {"lookat": [4.5, -59.6, 9.5], "ticks": 5}, wait(5),
    tap("key.use"), until("screen:AnvilScreen", 60), wait(5),
    {"click": {"slot": 32}}, {"click": {"slot": 0}}, wait(3), {"type": "Sting"}, wait(5),
    {"click": {"slot": 2}}, {"click": {"slot": 32}}, wait(3),
    {"rawtap": 256}, until("noScreen", 40), wait(10),
    tp(2.5, -60, 24.5, -90, 0), {"lookat": [4.5, -58.8, 24.5], "ticks": 5}, wait(5),
    tap("key.use"), until("screen:MerchantScreen", 60), wait(10),
    {"click": {"widget": 0}}, wait(5), {"click": {"widget": 1}}, wait(5), {"click": {"slot": 2, "shift": True}}, wait(5),
    {"rawtap": 256}, until("noScreen", 40), wait(20),
])

# ---------------------------------------------------------------- 8. combat
write("combat", {"world": "course"}, SETTLE + [
    server("give golem minecraft:iron_sword 1"), wait(5),
    tp(2.9, -60, 20.5, -90, 0), {"lookat": [4.5, -59.0, 20.5], "ticks": 5}, wait(10),
    tap("key.attack"), wait(14), tap("key.attack"), wait(3), tap("key.attack"), wait(20),    # full, spam, full
    key("key.sprint", True), key("key.forward", True), wait(3), tap("key.attack"), key("key.forward", False), key("key.sprint", False), wait(15),
    tap("key.jump", 2), wait(7), tap("key.attack"), wait(20),                                     # falling (critical) hit
    tap("key.attack"), wait(14), tap("key.attack"), wait(14), tap("key.attack"), wait(14),
    {"lookat": [6.5, -59.3, 20.5], "ticks": 5}, tap("key.attack"), wait(10),                    # miss (out of reach): swing only
    tap("key.use"), wait(10),                                                                     # interact with nothing
    # a live zombie that fights back
    server("summon minecraft:zombie 2.5 -60 16.5 {equipment:{head:{id:\"minecraft:leather_helmet\",count:1}}}"), wait(5),
    tp(2.5, -60, 20.5, 180, 0), wait(5),
    *sum(([{"lookat": [2.5, -59.2, 19.0], "ticks": 2}, tap("key.attack"), wait(11)] for _ in range(12)), []),
    wait(20), server("kill @e[type=minecraft:zombie,nbt=!{NoAI:1b}]"), wait(20),
])

# ---------------------------------------------------------------- 9. chat + commands
write("chat-commands", {"world": "flat"}, SETTLE + [
    {"chat": "hello world"}, {"chat": "second message with unicode: café ☃"},
    cmd("say hi from golem"), cmd("time query daytime"), cmd("gamemode creative"), cmd("gamemode spectator"), cmd("gamemode adventure"),
    cmd("gamemode survival"), cmd("give @s minecraft:diamond 3"), cmd("effect give @s minecraft:speed 10 1"),
    cmd("tp @s 5 -60 5"), cmd("tp @s ~ ~10 ~ 45 -30", after=40), cmd("doesnotexist foo"), cmd("msg golem whisper to self"),
    cmd("me waves"), cmd("effect clear @s"), cmd("xp add @s 5 levels"), cmd("clear @s"),
    {"chat": "x" * 200},
    # open chat with the command key, type, then abandon with escape
    tap("key.command"), until("screen:ChatScreen", 40), wait(2), {"type": "tp @s 0 "}, wait(10), {"rawtap": 256}, until("noScreen", 40),
    # chat history: up arrow re-sends the previous message
    tap("key.chat"), until("screen:ChatScreen", 40), wait(2), {"rawtap": 265}, wait(2), {"rawtap": 257}, until("noScreen", 40),
    wait(20),
])

# ---------------------------------------------------------------- 10. eat
write("eat-food", {"world": "flat"}, SETTLE + [
    server("give golem minecraft:golden_apple 2"), server("give golem minecraft:cooked_beef 4"),
    server("effect give golem minecraft:hunger 4 255 true"), wait(100),
    tap("key.hotbar.1"), wait(3), key("key.use", True), wait(40), key("key.use", False), wait(10),   # golden apple (always edible)
    tap("key.hotbar.2"), wait(3), key("key.use", True), wait(40), key("key.use", False), wait(10),   # beef, if hungry
    key("key.use", True), wait(12), key("key.use", False), wait(10),                                   # aborted bite
    key("key.use", True), wait(75), key("key.use", False), wait(10),                                   # held through two items
    key("key.forward", True), key("key.use", True), wait(40), key("key.use", False), key("key.forward", False),   # eat while walking
    wait(40),
])

# ---------------------------------------------------------------- 11. bow
write("bow-charge", {"world": "flat"}, SETTLE + [
    server("give golem minecraft:bow 1"), server("give golem minecraft:arrow 32"), wait(10),
    {"look": [0, -10], "ticks": 5},
    key("key.use", True), wait(30), key("key.use", False), wait(10),      # full draw
    key("key.use", True), wait(6), key("key.use", False), wait(10),       # weak shot
    key("key.use", True), wait(2), key("key.use", False), wait(10),       # too short: no arrow
    key("key.use", True), wait(10), {"turn": [200, -40], "ticks": 10}, wait(10), key("key.use", False), wait(10),   # aim while drawn
    key("key.use", True), wait(10), tap("key.hotbar.2"), wait(5), key("key.use", False), wait(5), tap("key.hotbar.1"), wait(5),  # switch away mid-draw
    key("key.forward", True), key("key.sprint", True), wait(5), key("key.use", True), wait(25), key("key.use", False),
    key("key.sprint", False), key("key.forward", False), wait(30),
])

# ---------------------------------------------------------------- 12. boat
write("boat-ride", {"world": "course"}, SETTLE + [
    server("kill @e[type=minecraft:oak_boat]"), server("summon minecraft:oak_boat -8.5 -60.4 4.5"), wait(10),
    tp(-8.5, -60, 2.2, 0, 0), {"lookat": [-8.5, -60.2, 4.5], "ticks": 5}, wait(5),
    tap("key.use"), until("riding", 60), wait(10),
    {"look": [0, 10], "ticks": 5},
    key("key.forward", True), wait(60), key("key.left", True), wait(20), key("key.left", False), key("key.right", True), wait(30),
    key("key.right", False), wait(20), key("key.forward", False), wait(10),
    *hold("key.back", 20), *hold("key.left", 15), *hold("key.right", 15), {"turn": [400, 0], "ticks": 10}, wait(10),
    key("key.forward", True), key("key.sprint", True), wait(40), key("key.sprint", False), key("key.forward", False), wait(20),
    tap("key.sneak", 2), until("!riding", 60), wait(30),
])

# ---------------------------------------------------------------- 13. elytra
write("elytra-flight", {"world": "flat", "timeout": 600}, SETTLE + [
    server("item replace entity golem armor.chest with minecraft:elytra"), server("give golem minecraft:firework_rocket 16"),
    server("effect give golem minecraft:resistance 600 4 true"), wait(10),
    tp(0.5, 60, 0.5, 0, 0), wait(6),
    tap("key.jump", 1), until("fallFlying", 60),
    {"look": [0, 10], "ticks": 5}, wait(20), {"turn": [300, 0], "ticks": 20}, wait(10),
    tap("key.use", 1), wait(30), {"look": [90, -25], "ticks": 15}, wait(20), tap("key.use", 1), wait(20),
    {"turn": [-500, 150], "ticks": 25}, wait(20), {"look": [180, 35], "ticks": 10},
    until("onGround", 1500), wait(20),
    # take off again from the ground: jump, then jump in the air, rocket
    {"look": [0, -30], "ticks": 5}, tap("key.jump", 2), wait(4), tap("key.jump", 1), wait(2), tap("key.use", 1), wait(40),
    {"look": [0, 40], "ticks": 10}, until("onGround", 1500), wait(20),
])

# ---------------------------------------------------------------- 14. respawn after death
write("respawn-after-death", {"world": "flat"}, SETTLE + [
    *hold("key.forward", 20),
    cmd("kill @s"), until("screen:DeathScreen", 100), wait(30),
    {"click": {"widget": 0}}, until("alive", 100), until("noScreen", 100), wait(20),
    *hold("key.forward", 20),
    tp(0.5, -20, 0.5, 0, 0), until("screen:DeathScreen", 200), wait(30),     # fall to death
    {"click": {"widget": 0}}, until("alive", 100), until("noScreen", 100), wait(20),
    tap("key.jump", 2), wait(30),
])

# ---------------------------------------------------------------- 15. extras: game modes + effects, horse
write("modes-and-effects", {"world": "course"}, SETTLE + [
    server("effect give golem minecraft:speed 8 2 true"), key("key.forward", True), key("key.sprint", True), wait(40),
    tap("key.jump", 2), wait(30), key("key.sprint", False), key("key.forward", False),
    server("effect clear golem"), server("effect give golem minecraft:jump_boost 6 3 true"), tap("key.jump", 2), wait(50),
    server("effect give golem minecraft:slow_falling 6 0 true"), tap("key.jump", 2), wait(60),
    server("effect clear golem"), server("effect give golem minecraft:levitation 3 1 true"), wait(80), until("onGround", 400),
    server("effect give golem minecraft:slowness 5 3 true"), *hold("key.forward", 30), server("effect clear golem"),
    tp(0.5, -60, 0.5, 0, 0),
    server("gamemode spectator golem"), wait(10), key("key.forward", True), key("key.sneak", True), wait(20), key("key.sneak", False),
    {"scroll": 1}, {"scroll": 1}, wait(20), key("key.jump", True), wait(30), key("key.jump", False), key("key.forward", False),
    tap("key.hotbar.1"), wait(5), tap("key.attack"), wait(10),
    server("gamemode adventure golem"), until("onGround", 400), wait(10), {"lookat_rel": [0, -1.62, 2.0], "ticks": 5}, *hold("key.attack", 20),
    server("gamemode survival golem"), wait(20),
    # lava: fire resistance, walk through
    server("effect give golem minecraft:fire_resistance 30 0 true"), tp(6.5, -60, 12.5, 0, 0), key("key.forward", True), wait(15),
    key("key.jump", True), wait(60), key("key.jump", False), key("key.forward", False), wait(40),
])

write("horse-ride", {"world": "course"}, SETTLE + [
    tp(-20.5, -60, 30.5, 0, 0),
    server("summon minecraft:horse -20.5 -60 32.5 {Tame:1b,NoAI:1b,equipment:{saddle:{id:\"minecraft:saddle\",count:1}}}"), wait(10),
    {"lookat": [-20.5, -59.0, 32.5], "ticks": 5}, wait(5),
    tap("key.use"), until("riding", 60),
    server("data merge entity @e[type=minecraft:horse,limit=1,sort=nearest,x=-20,y=-60,z=32] {NoAI:0b}"), wait(10),
    key("key.forward", True), wait(60), {"turn": [400, 0], "ticks": 20}, wait(20),
    key("key.jump", True), wait(12), key("key.jump", False), wait(30),      # charged horse jump
    key("key.sprint", True), wait(30), key("key.sprint", False), key("key.forward", False), wait(10),
    tap("key.inventory"), until("screen", 40), wait(10), {"rawtap": 256}, until("noScreen", 40), wait(5),   # horse inventory
    tap("key.sneak", 2), until("!riding", 60), wait(30),
])

# natural terrain (default world, fixed seed): walk, sprint-jump and dig
write("default-world-walk", {"world": "default", "timeout": 600}, [wait(60)] + [
    key("key.forward", True), key("key.jump", True), wait(80), {"turn": [400, 60], "ticks": 20}, wait(60),
    key("key.sprint", True), wait(100), {"turn": [-800, 0], "ticks": 40}, wait(60), key("key.sprint", False),
    key("key.jump", False), wait(40), key("key.forward", False),
    {"look": [0, 70], "ticks": 10}, *hold("key.attack", 60), wait(10),
    {"turn": [600, -300], "ticks": 20}, key("key.forward", True), wait(100), key("key.forward", False), wait(20),
])

# ---------------------------------------------------------------- 16. fuzz
KIT = [
    server("give golem minecraft:cobblestone 64"), server("give golem minecraft:iron_sword 1"), server("give golem minecraft:iron_pickaxe 1"),
    server("give golem minecraft:cooked_beef 16"), server("give golem minecraft:bow 1"), server("give golem minecraft:arrow 32"),
    server("give golem minecraft:oak_planks 32"), server("give golem minecraft:water_bucket 1"), server("give golem minecraft:shield 1"),
    server("give golem minecraft:ladder 16"), server("give golem minecraft:iron_chestplate 1"), server("give golem minecraft:ender_pearl 4"),
    wait(10),
]
for seed in range(1, 21):
    world = "default" if seed % 7 == 0 else "course" if seed % 3 == 0 else "flat"
    pre = list(KIT)
    if seed % 5 == 0:
        pre.append(server("gamemode creative golem"))
    write(f"fuzz-{seed:02d}", {"world": world, "timeout": 420},
          SETTLE + pre + [{"fuzz": {"seed": seed, "ticks": 1500}}, wait(20)])

print(f"wrote {len(list(OUT.glob('*.jsonl')))} scripts to {OUT}")
