# Input scripts

A script drives the real client through its real input path so that a tape can be recorded without
a human. It is a JSON-lines file: one step per line, `#` or `//` lines are comments. The first line
may be a `meta` object for the lab.

Everything a step does goes in through the handlers the platform callbacks call
(`KeyboardHandler.keyPress` / `charTyped`, `MouseHandler.onButton` / `onMove` / `onScroll`). The
driver never calls game logic: vanilla turns the events into behaviour, and the recorder's hooks on
those same handlers put them on the tape like any human input.

**Timing.** The script starts on the first client tick where the player is in the world and no
screen or overlay is open (a `Note` `script-start tick=N` marks it). Steps run in order. Keys,
buttons, characters and scrolls are injected just before a tick starts; mouse movement just after a
tick ends (vanilla applies it once per frame, after that frame's ticks, so it takes effect on the
next tick). A script therefore produces the same inputs on the same script ticks whatever the frame
rate is. Steps that do not wait run in the same tick as the step before them.

```json
{"meta": {"world": "course", "timeout": 600}}
{"wait": 40}
{"key": "key.forward", "down": true}
{"until": "z>12.4", "timeout": 600}
{"tap": "key.jump", "ticks": 2}
{"lookat": [4.5, -59.5, 3.5], "ticks": 5}
{"tap": "key.use"}
{"until": "container"}
{"click": {"slot": 1}}
{"click": {"slot": 54, "shift": true}}
{"cmd": "gamemode creative"}
```

## meta (first line, optional)

| key | default | meaning |
|-----|---------|---------|
| `world` | `flat` | world preset: `flat`, `course`, `default` (lab/worlds) |
| `timeout` | 600 | seconds before the lab kills the job |
| `width`, `height`, `guiScale` | 640, 480, 2 | client window |
| `options` | | extra `options.txt` entries, `key=value,key=value` (e.g. `mouseSensitivity=0.8,toggleSprint=true,autoJump=true`) |
| `properties` | | `server.properties` overrides, `key=value,key=value` (e.g. `accepts-transfers=true`) |
| `devCommands` | false | start the server with `-DMC_DEBUG_ENABLED -DMC_DEBUG_DEV_COMMANDS`: vanilla's dev commands, e.g. `debugconfig config <player>` / `debugconfig unconfig <uuid>` (play → configuration → play). Not `serverpack push`: in 26.2 it builds the packet with a null prompt and the server's encoder throws, disconnecting the player; offer packs with `properties` `resource-pack=...` instead |
| `packs` | false | serve `lab/sandbox/packs/` on `http://127.0.0.1:8000/` (pack-a.zip sha1 44aa65aaa88231fafa701da921b3b95b5b398cd0, pack-b.zip 295e91547f884fdf662335775e62d3cfd1df3607) |
| `packPrompt` | | text of the button to click (`yes`, `no`, `proceed`, `disconnect`) when a server resource pack prompt (`PackConfirmScreen`) opens while joining, before the script starts; use with `properties` `resource-pack=http://127.0.0.1:8000/pack-a.zip,resource-pack-sha1=...` |

## Steps

| step | effect |
|------|--------|
| `{"wait": N}` | let N ticks pass |
| `{"until": COND, "timeout": N}` | wait until COND holds; the script **fails** after N ticks (default 400) |
| `{"key": NAME, "down": bool}` | press or release the key or mouse button bound to KeyMapping NAME (`key.forward`, `key.attack`, `key.hotbar.3`, ...) |
| `{"tap": NAME, "ticks": N}` | press now, release N ticks later (default 1) without blocking the script |
| `{"raw": GLFW_KEY, "down": bool}` / `{"rawtap": GLFW_KEY, "ticks": N}` | a key by GLFW code (256 escape, 257 enter, 258 tab, 259 backspace, 262-265 arrows, 340 shift, 341 control, letters and digits); translated to the client's key numbering on 26.3 |
| `{"button": 0\|1\|2, "down": bool}` | mouse button (left, right, middle) at the current cursor position |
| `{"type": TEXT}` | character events (text box input) |
| `{"scroll": DY}` | mouse wheel |
| `{"mouse": [dx, dy]}` | one mouse movement of dx, dy pixels (after the current tick) |
| `{"turn": [dx, dy], "ticks": N}` | the movement spread evenly over N ticks; blocks until done |
| `{"look": [yaw, pitch], "ticks": N}` | mouse movement that turns the player to that rotation in N ticks (default 5); computed from the sensitivity option, exact to float rounding |
| `{"lookat": [x, y, z], "ticks": N}` | same, toward a point in the world (re-aimed every tick) |
| `{"lookat_rel": [dx, dy, dz], "ticks": N}` | same, toward eye position + offset (fixed when the step starts) |
| `{"chat": TEXT}` | open chat with `key.chat`, type, press enter; waits for the chat screen to open and close |
| `{"cmd": "gamemode creative", "after": N}` | same, typing `/gamemode creative` |
| `{"click": {"slot": I, "button": 0, "shift": false, "double": false}}` | move the cursor to slot I (index in the open menu's `slots`) and click: press on this tick, release on the next |
| `{"click": {"widget": I \| "text"}}` | click the I-th visible widget of the screen, or the one whose label contains the text (e.g. the death screen's respawn button is widget 0) |
| `{"click": {"xy": [gx, gy]}}` | click at GUI-scaled coordinates |
| `{"hover": I}` / `{"hover": [gx, gy]}` | move the cursor over a slot or point (then use `tap` for number-key swaps, `key.drop`, ...) |
| `{"drag": [I, J, K], "button": 0}` | press on slot I, drag over J, K, release (quick-craft) |
| `{"server": "give golem diamond", "after": N}` | run a command on the server console, then wait N ticks (default 5). Out of band: the client only sees its effects |
| `{"note": TEXT}` | write a `Note` record |
| `{"away": true}` / `{"away": false}` | allow the player to be gone (a reconfiguration or transfer the script triggers) without failing the script; pair with `{"until": "inWorld"}` |
| `{"fuzz": {"seed": S, "ticks": N, "gui": true, "actions": true}}` | seeded random play for N ticks (below) |
| `{"end": true}` | stop here |

When the last step is done the driver releases every held key, writes `End "ok"` and stops the
client. A failing step (`until` timeout, a click with no such slot, a disconnect) writes
`End "failed: ..."`; the lab reports the job as `script-failed` and keeps its logs.

## Conditions

`onGround`, `inWorld` (player and level present, no screen, no overlay; the only condition the script may wait on while there is no player, e.g. through a reconfiguration or transfer), `noOverlay`, `screen` (any screen open), `noScreen`, `screen:<SimpleClassName>` (e.g.
`screen:DeathScreen`, `screen:ChatScreen`, `screen:InventoryScreen`), `container` (a container menu
other than the inventory is open), `dead`, `alive`, `inWater`, `riding`, `flying` (creative flight),
`fallFlying` (elytra), `usingItem`, `grabbed`, `x<V`, `x>V`, `y<V`, `y>V`, `z<V`, `z>V`,
`health<V`, `food<V`. Prefix `!` negates (`!riding`).

## Slot numbers

`click`/`hover`/`drag` use the index in the open menu's slot list: chest (27 slots) 0-26, then the
player's main inventory 27-53 and hotbar 54-62; crafting table: result 0, grid 1-9, inventory 10-36,
hotbar 37-45; furnace and anvil: 0-2, inventory 3-29, hotbar 30-38; own inventory: result 0, grid
1-4, armor 5-8, inventory 9-35, hotbar 36-44, offhand 45; creative picker: items 0-44, hotbar 45-53.

## Fuzzer

`fuzz` plays at random from a `SplittableRandom(seed)`: holds and releases movement keys, jump,
sprint, sneak, attack and use with per-tick probabilities; turns with a damped random walk of whole
pixels plus occasional flicks; changes hotbar slots by key and wheel; swaps offhand, drops, picks
block; opens the inventory and there hovers random slots, left/right/shift-clicks, presses hotbar
keys, drop and swap-offhand over slots, clicks outside the window, and closes it with escape or the
inventory key; respawns from the death screen. Every decision depends only on the seed, the tick and
which screen is open, so a seed is reproducible as far as the game is. `"gui": false` keeps the
inventory closed, `"actions": false` leaves out attack and use.

`"rich": {"targets": [[x, y, z], ...], "kit": ["minecraft:item 16", ...], "kitEvery": 300}` adds,
from a second random stream seeded from the same seed (without `rich` the plain fuzzer's decisions
are exactly as before): aiming over 3-8 ticks at a listed target, a random living entity within 4
blocks or a random non-air block within 3, then acting on it (tap or hold use for 2-44 ticks, tap or
hold attack for 5-79 ticks, pick block, or nothing); more hotbar changes; every `kitEvery` ticks a
`give` of a random kit item on the server console (noted on the tape like a `server` step); movement
keys pressed and released while a container screen is open; and half the time the held keys stay
down while the inventory opens. `lab/scripts/fuzz-rich/` (generated by
`lab/scripts/interact/gen_fuzz_rich.py`) uses it on the course with a per-seed kit.
