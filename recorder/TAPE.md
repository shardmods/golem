# Tape format (version 1)

A tape is what one run of the **real vanilla client** did: every packet it handled, every packet it
sent, its tick and frame boundaries and every input it consumed, in the exact order they happened.
It is written by the `golem-rec` javaagent (`recorder/`) and read by `golem/src/tape` (Rust) and
`lab/tapetool.py` (Python).

## Container

```
tape    := magic record*
magic   := "GOLEMTP1"                      (8 bytes)
record  := varint(tag) varint(len) body    (len = byte length of body)
body    := varint(dt) payload              (dt = nanoseconds since the previous record)
```

* `varint` is unsigned LEB128 (7 bits per byte, low group first), up to 64 bits. `zigzag` is a varint
  holding `(v << 1) ^ (v >> 63)`. These are the tape's own encodings; packet frames inside the tape
  keep Minecraft's encoding untouched.
* `u8`, `i32`, `i64`, `f32`, `f64` are fixed width, **little-endian**. Floats are raw IEEE-754 bits
  (`floatToRawIntBits` / `doubleToRawLongBits`), so they compare exactly.
* `str` is `varint(byte length)` + UTF-8. `bool` is a `u8` 0/1.
* The tape is append-only. The recorder flushes after every tick, on notes, on `End` and from a JVM
  shutdown hook, so a killed client leaves a valid prefix; a reader must treat a short final record
  as end of tape.
* Unknown tags, unknown `Input`/`Gui` kinds and trailing bytes in a known payload must be skipped:
  that is how the format grows.
* Records from all threads go through one lock, and the timestamp is taken under it: file order is
  time order. `dt` is `System.nanoTime()` based (monotonic); `Meta` holds the wall clock at start.

## Records

| tag | name | payload |
|----|------|---------|
| 0 | Meta | `varint n`, then n × (`str key`, `str value`) |
| 1 | FrameStart | `varint frame`, `bool advanceGameTime` |
| 2 | TickStart | `varint tick` |
| 3 | TickEnd | `varint tick` |
| 4 | PacketIn | `varint conn`, `u8 proto`, `u8 flags`, frame bytes to end of record |
| 5 | PacketOut | `varint conn`, `u8 proto`, `u8 flags`, `varint seq`, frame bytes to end of record |
| 6 | Input | `u8 kind`, kind-specific (below) |
| 7 | State | `varint tick`, `u8 present`, player snapshot if present = 1 (below) |
| 8 | Gui | `u8 kind`, kind-specific (below) |
| 9 | Note | `str text` |
| 10 | End | `str reason` |
| 11 | Mark | `str name`, `u8 flags` (bit 0: not on the main thread) |

`proto`: 0 handshake, 1 status, 2 login, 3 configuration, 4 play. `conn` numbers the client's
connections from 0 (a tape made with quick-play has one).

### Meta (first record of the tape, written on the first frame)

Keys: `tape.format`, `recorder`, `game.version`, `game.id`, `game.protocol`, `input.keyAux`
(`scancode` up to 26.2, `keycode` in 26.3), `player.name`, `player.uuid`,
`window.{screenWidth,screenHeight,framebufferWidth,framebufferHeight,guiScale,guiScaledWidth,guiScaledHeight,focused}`,
`time.wallMillis`, `time.nanoTime`, `java.version`, `os`, then the options that change behaviour:
`opt.sensitivity` (the exact double, as `Double.toString`), `opt.invertMouseX`, `opt.invertMouseY`,
`opt.mouseWheelSensitivity`, `opt.discreteMouseScroll`, `opt.toggleCrouch`, `opt.toggleSprint`,
`opt.toggleAttack`, `opt.toggleUse`, `opt.sprintWindow`, `opt.autoJump`, `opt.renderDistance`,
`opt.simulationDistance`, `opt.smoothCamera`, `opt.operatorItemsTab`, `opt.clientInformation` (the
`ClientInformation` record the client sends, as text), one `bind.<key mapping name>` per KeyMapping
(e.g. `bind.key.forward = key.keyboard.w`), `options.txt` (the whole file), and for lab recordings
`golem.script`, `golem.label`, `golem.world`, `golem.seed`, `script.text` (the script that drove it).

### Frames and ticks

* `FrameStart` is the entry of `Minecraft.runTick(boolean)`: one per rendered frame. In a frame
  vanilla first handles the packets queued for the main thread
  (`packetProcessor.processQueuedPackets()`), runs its scheduled tasks, runs 0 to 10 ticks, applies
  the accumulated mouse movement once (`MouseHandler.handleAccumulatedMovement` -> `turnPlayer`), then
  renders (which re-picks `hitResult` with the frame's partial tick).
* Input that the platform layer delivers (GLFW callbacks up to 26.2, SDL events on 26.3) runs in
  `RenderSystem.pollEvents`, which `Minecraft.run` calls just before `runTick`. Its records
  therefore sit just before `FrameStart` N, yet they happened after frame N-1's
  `handleAccumulatedMovement` and render (no record marks the end of a render). On 26.3,
  `SDLEventHandler` hands each event to `minecraft.execute`, which on the game thread runs it at
  once. Lab recordings get two kinds of such input: the SDL motion event that a cursor warp
  (`grabMouse`/`releaseMouse` → `SDL_WarpMouseInWindow`) produces on the next poll, and nothing
  else, since nobody touches the real mouse or keyboard. The lab driver's scripted input instead
  runs from the `Minecraft.tick` hooks: keys and buttons before `TickStart`, cursor moves after
  `TickEnd` and the State record. All of it is inside `runTick` and before the render.
  `golem-verify` tells an SDL motion event from a scripted one by its relative motion (the driver
  passes `xrel = x - xpos` exactly; see `polled_cursor_moves` in crates/verify) and replays the
  former after the previous frame's render. A GLFW `MouseMove` has no relative motion, so the two
  cannot be told apart there (no GLFW tape has a cursor record at frame start). A record written at
  the end of `runTick` would make the boundary explicit for every kind of input.
* `TickStart` / `TickEnd` are the entry and return of `Minecraft.tick()`. `tick` counts calls since
  the client started (it is not `clientTickCount` of any level). Everything between the two records
  happened inside that tick.

### PacketIn

One record per clientbound packet **at the moment its handler ran**, with the raw frame (varint
packet id + body, after decryption and decompression, exactly the bytes the decoder consumed).

* Main-thread packets (`PacketUtils.ensureRunningOnSameThread` handlers) are recorded when the main
  thread handles them, not when netty received them.
* `flags & 1` (off-thread): the handler ran on the netty thread. In 26.x that is: all login packets,
  `keep_alive`, `chunk_batch_start`, `chunk_batch_finished`, `pong_response`, `debug_sample`,
  `low_disk_space_warning`, `player_combat_enter/end`, `disconnect`, `transfer`, discarded custom
  payloads, and in configuration `update_enabled_features` and `reset_chat`. Such a record is
  written when the handler returns, or just before the first packet the handler sends, so replies
  always come after their cause. Its position relative to main-thread records is the real
  interleaving of that run, which is not tied to tick structure.
* Bundles: the client receives `bundle_delimiter, p1..pn, bundle_delimiter` and handles all of it in
  one main-thread task. The tape has the opening delimiter (`flags & 4`), each sub-packet as it is
  handled (`flags & 2`), and the closing delimiter (`flags & 4`). Feeding the frames to a client in
  tape order reproduces the bundle.
* A packet that was received but never handled (connection already closed) is not on the tape.

### PacketOut

One record per serverbound packet at the moment the client called `Connection.sendPacket` (that is
`Connection.send`, plus the handshake packet, which vanilla sends through `sendPacket` directly).
The frame is varint packet id + body, **before** compression and encryption, encoded with the same
`ProtocolInfo` codec the pipeline's `PacketEncoder` uses.

* `seq` counts sends from 0 across all threads.
* `flags & 1`: sent from a thread other than the main thread (replies to off-thread packets:
  `keep_alive`, `chunk_batch_received`, login/configuration replies).
* The recorder cross-checks every frame against the bytes the real `PacketEncoder` later produced.
  A difference is written as a `Note` starting with `encode-mismatch`; a tape with such a note must
  not be used. `wire-reorder seq=N after=M` notes say that packet N reached the wire after packet M
  although it was sent first; this happens when a main-thread send (which hops to the event loop)
  races an off-thread send, and tells the verifier which reorderings vanilla itself produces.

### Input (`u8 kind`)

| kind | name | payload | hook |
|----|------|---------|------|
| 0 | Key | `u8 action` (0 release, 1 press, 2 repeat), `zigzag key` (GLFW key), `zigzag aux`, `varint mods`, `bool screenOpen`, `varint n`, n × `str mapping` | `KeyboardHandler.keyPress` |
| 1 | Char | `varint codepoint` | `KeyboardHandler.charTyped` |
| 2 | MouseButton | `u8 action`, `varint button`, `varint mods`, `f64 x`, `f64 y`, `bool screenOpen`, `varint n`, n × `str mapping`, `i64 nanos` | `MouseHandler.onButton` |
| 3 | MouseMove | `f64 x`, `f64 y`, `u8 flags` (1 grabbed, 2 ignoreFirstMove was set, 4 window active) | `MouseHandler.onMove` |
| 4 | Scroll | `f64 dx`, `f64 dy` (raw offsets) | `MouseHandler.onScroll` |
| 5 | Turn | `f64 dx`, `f64 dy`, `f64 dt`, `u8 flags` (1 smooth camera, 2 scoping) | `MouseHandler.turnPlayer` |
| 6 | Focus | `bool focused` | `Window.onFocus` |
| 7 | Chat | `str text` | `ClientPacketListener.sendChat` |
| 8 | Command | `str command` (no slash) | `ClientPacketListener.sendCommand` |
| 9 | UnattendedCommand | `str command` | `ClientPacketListener.sendUnattendedCommand` |
| 10 | MouseMoveRel | `f64 x`, `f64 y`, `f64 xrel`, `f64 yrel`, `u8 flags` | `MouseHandler.onMove` (26.3, SDL) |

* Key numbering follows the client's platform layer. Up to 26.2 (GLFW): `key` is a GLFW key code,
  `aux` the scancode, `mods` GLFW modifier bits (shift 1, control 2, alt 4), repeat is action 2,
  mouse buttons are 0 left, 1 right, 2 middle, and characters arrive as `Char`. On 26.3 (SDL): `key`
  is an SDL scancode, `aux` the SDL keycode, `mods` SDL modifier bits (left shift 1, left control
  0x40, left alt 0x100), repeat is action 255 (-1), mouse buttons are SDL's (1 left, 2 middle,
  3 right), and mouse motion is `MouseMoveRel`. `Meta` `input.keyAux` and the `bind.*` entries say
  which one a tape uses; the `mapping` names are the same on every version.
* `mapping` are the names of the KeyMappings bound to that key or button (`key.forward`, `key.jump`,
  `key.attack`, `key.use`, `key.sneak`, `key.sprint`, `key.hotbar.1`..`9`, `key.drop`,
  `key.swapOffhand`, `key.inventory`, `key.pickItem`, `key.chat`, `key.command`, ...). This is the
  level golem replays for gameplay; the raw key and the cursor position are there for screens.
* `x`/`y` are window coordinates (`MouseHandler.xpos/ypos`); while the mouse is grabbed they are
  virtual and unbounded. GUI coordinates are `x * guiScaledWidth / screenWidth`.
* `MouseButton` `nanos` is `Util.getNanos()` when the event was handled: `onButton` compares
  `Util.getMillis()` values (`nanos / 1000000`) for the 250 ms double-click rule. Tapes recorded
  before this field existed end the record after the mappings.
* `Turn` is the exact pair of doubles (`accumulatedDX`, `accumulatedDY`) that `turnPlayer` consumed
  that frame. It is only recorded when one of them is non-zero or smooth camera is on. The rotation
  change is `d * (s*0.6+0.2)^3 * 8 * 0.15` degrees with `s = opt.sensitivity` (see `turnPlayer`,
  `Entity.turn`); `dt` is the frame time vanilla passes in, which only matters for smooth camera.
* Inputs lie between ticks, never inside one (GLFW events are delivered to the main thread between
  frames; the lab's input driver injects before `TickStart` and after `TickEnd`).

### State

Written right after every `TickEnd`. `present = 0` while there is no local player. Otherwise:

```
f64 x, y, z                    position
f64 dx, dy, dz                 deltaMovement
f32 yRot, xRot
varint flags                   bit 0 onGround, 1 horizontalCollision, 2 verticalCollision, 3 sprinting,
                               4 shiftKeyDown, 5 crouching, 6 swimming, 7 fallFlying, 8 usingItem,
                               9 inWater, 10 inLava, 11 onClimbable, 12 abilities.flying, 13 passenger,
                               14 minorHorizontalCollision, 15 deadOrDying, 16 mouse grabbed,
                               17 a screen is open, 18 window active
u8 pose                        Pose ordinal
u8 gameMode                    GameType id + 1 (0 = unknown)
u8 input                       LocalPlayer.input.keyPresses: forward 1, backward 2, left 4, right 8,
                               jump 16, shift 32, sprint 64 (the byte ServerboundPlayerInput carries)
varint selectedSlot
f32 health, varint food, f32 saturation
f64 fallDistance
zigzag vehicleId               -1 when not riding
u8 hitType                     0 none, 1 miss, 2 block, 3 entity   (Minecraft.hitResult)
  miss:   f64 x, y, z
  block:  zigzag x, y, z, u8 face (Direction ordinal), bool inside, f64 hitX, hitY, hitZ
  entity: varint entityId, f64 hitX, hitY, hitZ
zigzag containerId, varint stateId        of player.containerMenu
i64 inventoryHash              FNV-1a over the network encoding (ItemStack.OPTIONAL_STREAM_CODEC) of every
                               slot of the inventory menu, in slot order
i64 containerHash              same over the open container's slots; 0 if only the inventory is open
i32 carriedHash, varint carriedCount      the stack on the cursor (low 32 bits of the same hash)
zigzag entityId                the local player's entity id
varint xpLevel, f32 xpProgress
```

The hashes are stable across runs and machines for one game version (they hash the bytes the
network codec writes for each stack), so golem can compute the same value from its own inventory.

### Gui (`u8 kind`)

* kind 0, Screen: `str class` (Java class name, empty = screen closed), `zigzag containerId`
  (-1 unless a container screen), `str title`. Hook: `Gui.setScreen` (26.2+), `Minecraft.setScreen`
  (26.1.x).
* kind 1, Action: `str name`, `varint n`, n × `zigzag int`, `varint m`, m × `str`. Current names:

| name | ints | strs | hook |
|------|------|------|------|
| `containerInput` | containerId, slot, button, ContainerInput ordinal | ContainerInput name (`PICKUP`, `QUICK_MOVE`, `SWAP`, `CLONE`, `THROW`, `QUICK_CRAFT`, `PICKUP_ALL`) | `MultiPlayerGameMode.handleContainerInput` |
| `inventoryButtonClick` | containerId, buttonId | | `handleInventoryButtonClick` |
| `placeRecipe` | containerId, recipe index, useMaxItems | | `handlePlaceRecipe` |
| `creativeItemAdd` | slot, count, item hash | stack as text | `handleCreativeModeItemAdd` |
| `creativeItemDrop` | count, item hash | stack as text | `handleCreativeModeItemDrop` |
| `pickItemFromBlock` | x, y, z, includeData | | `handlePickItemFromBlock` |
| `pickItemFromEntity` | entityId, includeData | | `handlePickItemFromEntity` |
| `slotStateChanged` | slot, containerId, state | | `handleSlotStateChanged` |
| `releaseUsingItem` | | | `MultiPlayerGameMode.releaseUsingItem` |
| `anvilName` | | name | `AnvilScreen.onNameChanged` |
| `merchantSelect` | selected trade index | | `MerchantScreen.postButtonClick` |
| `signDone` | | the sign's lines | `AbstractSignEditScreen.onDone` |
| `bookSave` / `bookSign` | | | `BookEditScreen.saveChanges` / `BookSignScreen.saveChanges` |
| `respawn` | | | `LocalPlayer.respawn` |
| `packPrompt` | 1 accepted, 0 declined | | `DownloadedPackSource.allowServerPacks` / `rejectServerPacks` (only `PackConfirmScreen`'s callback calls them) |

New actions are added by one line in `Agent.HOOKS` and one method in `Hooks`.

### Note and End

`Note` is free text from the recorder: `script-start tick=N grabbed=.. focused=..` (the lab driver
starts counting script ticks here), `script: ...` (a script's own `note` step), `wire-reorder ...`,
and the failure notes `encode-mismatch ...`, `encode-at-send failed ...`, `hook-error ...`,
`packet-in without frame ...`, `script-failed ...`.

`End` is written when the script is done (`ok`, or `failed: ...`); the client is then stopped, and
whatever follows is shutdown. A tape without `End` was cut short.

### Mark

A named moment inside the client that no packet or input shows. Written where it happens, so its
position among the other records is its true order.

| name | when | hook |
|------|------|------|
| `loadingPacketsReceived` | the level-load tracker has the packets it needs and starts waiting for the renderer to compile the player's chunk section | `LevelLoadTracker.loadingPacketsReceived` |
| `playerSectionCompiled` | the renderer finished the player's chunk section: the `Runnable` handed out by `LevelLoadTracker.getPlayerCompiledSectionCallback` ran. The next `LevelLoadTracker.tickClientLoad` then turns the state to ready, which is what lets the client send `player_loaded` and close the loading screen. 26.2 and 26.3 only (26.1.x has no such callback) | the lambda inside `getPlayerCompiledSectionCallback` |

`playerSectionCompiled` can appear more than once per load (the section can be compiled again while
the tracker is still waiting), and not at all when the load ends by its 30 s timeout or because the
player is outside the build height, dead or a spectator. The hook only observes the call; the
`AtomicBoolean` it sets is vanilla's own.

## How it is recorded (and why it does not perturb the client)

`golem-rec.jar` is a `-javaagent`. With the JDK's `java.lang.classfile` API it inserts a static call
at the entry and/or returns of about 35 vanilla methods (26.x jars are not obfuscated). The game is
the official client jar started with its own main class: no mod loader, no mixins, and the brand it
sends is `vanilla`. Hooks only read. The recorder sends nothing, never blocks the netty thread on
the main thread, and adds no tasks to the client's queues. The two costs are the time to append to
the tape (microseconds) and one extra encode of each outbound packet at send time, into a private
buffer, which is how `PacketOut` gets its bytes at the true send position; the real encoder's
output is then compared against it.

Which methods are hooked is listed in `recorder/src/golem/rec/Agent.java`;
`java -cp golem-rec.jar golem.rec.Agent --check <client.jar>` verifies the list against a client jar.
