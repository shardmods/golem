# golem-client architecture

`Client` (src/client.rs) is a sans-IO state machine mirroring the vanilla client:

| vanilla | golem |
|---|---|
| a packet reaching its listener method | `Client::handle(frame)` |
| netty delivering a packet / `Minecraft.runTick` draining `packetProcessor` | `on_frame_received` / `run_frame` (live driver only) |
| `Minecraft.tick()` | `Client::tick()` |
| GLFW callbacks, chat screen submit, GUI actions | `Client::input(&InputEvent)` (src/input.rs; same events a tape records) |
| `connection.send(packet)` | `Client::send(Serverbound)`; frames come out of `pop_out()` in order |

Everything golem sends must be byte-identical to what vanilla sends for the same inbound packets,
inputs and ticks. The proof is `golem-verify <tape>` (crates/verify): it replays a tape recorded from
the real client (format: recorder/TAPE.md, tapes: lab/tapes/26.2/*.tape, scripts next to them) and
compares outbound frames (two ordered streams: main thread, netty thread) and per-tick player state.

## Subsystems and their hooks

Each subsystem is one module owning one `State` struct stored in `Client` (`c.entities`, `c.interact`,
`c.inventory`, `c.chat`). The core calls:

* `on_packet(c, &CbPlayPacket)` for every play packet, in this order: entities, inventory, chat,
  interact; then the core's own handler (level, teleports, abilities, attributes, ...).
* `on_input(c, &InputEvent) -> bool`: interact, inventory, chat, entities; first to return true wins;
  the core handles movement keys and `Turn` last.
* tick hooks, in `Minecraft.tick` order (26.2):
  1. `interact::tick_game_mode` (`MultiPlayerGameMode.tick`: `ensureHasSentCarriedItem`)
  2. `chat::tick`, then the core's `listener_tick` (`ClientPacketListener.tick`)
  3. `inventory::tick_screen` (`gui.tick()`)
  4. `interact::tick_keybinds` (`pick`, `handleKeybinds`, continue-attack/use)
  5. `entities::tick_entities` (`level.tickEntities()`), which must call `Client::tick_player()` at
     the local player's place in entity order
  6. the core sends `ClientTickEnd`

The local player's movement is `c.play.player` (`golem_sim::LocalPlayer`); the world is
`c.play.level` (`golem_world::Level`) viewed through `simworld::SimWorld`.

## Rules

* Port literally from `ref/src/<ver>/net/minecraft/...` (decompiled, Mojang names). Mirror method
  names; cite the Java method in a comment. Never approximate, never work from memory of older
  versions.
* 26.2 first; branch on `c.v` for 26.1.2 / 26.3 after diffing the same classes.
* A change is done when the relevant tapes pass further than before and `idle-60s` and
  `walk-jump-sprint-sneak` still PASS. If no tape exercises a behaviour, write a script for it in
  lab/scripts and record it (`lab/record`, runs on boat).
* Fields that vanilla itself does not reproduce between runs get a mask in the verifier, with a
  comment saying why; every mask use is counted in the report.

## Driver requests

The core is sans-IO. Where vanilla blocks or hops to another thread (`Util.ioPool()`, the
resource-pack downloader, the resource reload), the client pushes a request onto
`Client::net_events` and continues; the driver performs the work and answers through a method on
`Client` (on the bot's own thread, between `handle`/`tick`/`input` calls). Rules:

* Handle the events of one `handle`/`tick`/`input` call in order, **after** writing every frame that
  call queued (`pop_out()`): e.g. the `ServerboundKeyPacket` queued just before `EnableEncryption`
  must leave in plaintext.
* An unanswered request is never fatal; the client simply stays where vanilla would wait.

| `NetEvent` | vanilla | driver does | answer |
|---|---|---|---|
| `SetCompression(t)` | `handleCompression` | set both directions' threshold | — |
| `Disconnected(why)` | `onDisconnect` | close the socket | — |
| `JoinSession { server_hash }` | `handleHello` → `ioPool`: `sessionService.joinServer(profileId, accessToken, hash)` | `golem_auth::services` join (`POST /session/minecraft/join`) with the account token | `Client::session_joined(Ok(()))`, or `Err(reason)` with the text `golem_auth::services::LoginFailed` maps to (`disconnect.loginFailedInfo.*`); on a LAN server (`session.options.lan`) an error is only logged |
| `EnableEncryption { secret }` | `setEncryption` → `connection.setEncryptionKey` | install AES/CFB8 (key = IV = secret) on both directions, from the next byte on | — |
| `PrepareKeyPair` | `ProfileKeyPairManager.prepareKeyPair()` (play `handleLogin` on an online-mode server, or a refresh) | fetch `/player/certificates` (`golem_auth::keys`) | `client.chat.key_pair_ready(Some(pair))` / `None` on failure; applied by the next tick (sends `chat_session_update`) |
| `DownloadResourcePacks { request, packs }` | `DownloadedPackSource` → `DownloadQueue` | GET each `url`, check `sha1` when given | `Client::resource_packs_downloaded(request, &failed_ids)` |
| `ReloadResourcePacks { request, packs }` | `ReloadInstance` after the pack set changed | nothing to load headless: answer immediately | `Client::resource_packs_reloaded(request, true)` |
| `Transfer { host, port }` | `handleTransfer` → `ConnectScreen.startConnecting(…, TransferState)` | close this socket (the client already dropped the connection state), resolve and connect to `host:port`, reset the codec | `Client::start_transfer(handshake_host, port)` (keeps cookies and chat history, sends `ClientIntent.TRANSFER`) |

**The handshake host** (`Config.host`, and the host given to `start_transfer`) is not the text the
person typed: `ConnectScreen.connect` sends `InetSocketAddress.getHostName()` of the *resolved*
address. For an IP literal that is a reverse-DNS lookup (`127.0.0.1` → `localhost`, which is what
every lab tape shows), for a name it is the name after SRV resolution (`ServerNameResolver`). The
driver resolves, so the driver computes this.

The resource-pack prompt: `session.options.server_packs = Prompt { accept }` answers
`PackConfirmScreen` at once; `Ask` leaves it open (requests pushed meanwhile join it, as in
vanilla) until `Client::answer_pack_prompt(bool)` or `InputEvent::Gui { name: "packPrompt", ints: [1|0] }`
(what tapes record); `Client::pack_prompt_open()` tells whether one is waiting.

Other things the driver supplies:

* `Client::set_wall_clock_millis(epoch_ms)` once at start (and after a clock jump): chat timestamps
  (`Instant.now()`) are wall-clock, the rest of the client runs on `set_time_nanos`.
* `client.chat.set_services_keys(keys)` (Mojang `GET /publickeys`, `golem_auth::services`) before
  the play phase, to verify other players' signed chat. Without it incoming signed chat is still
  acknowledged correctly; only signature validation is skipped.
* `client.session.options` (`session::Options`): the server-list entry's resource-pack policy
  (`Enabled` / `Disabled` / `Prompt { accept }`, what the person at the prompt answers), `lan`, and
  whether to accept a code of conduct.
* `Client::set_client_information(info)`: an options change (`Options.broadcastOptions`).

## Tick rate and freezing (`/tick rate`, `/tick freeze`, `/tick step`)

`ClientboundTickingStatePacket` / `ClientboundTickingStepPacket` set the client level's
`TickRateManager` (`c.entities.tick_rate`, crates/client/src/entities/tickrate.rs). What it does
on the client, and who does it:

* `Minecraft.tick()` starts with `level.tickRateManager().tick()` (`runGameElements = !frozen ||
  frozenTicksToRun > 0`, step countdown): **core**, `Client::tick` →
  `entities::tick_rate_tick` (done).
* `ClientLevel.tickEntities()` skips frozen entities (`!runsNormally() && !(entity instanceof
  Player) && entity.countPlayerPassengers() <= 0`): **entities** (done). The local player, and
  anything carrying a player, still tick; `Minecraft.tick()` itself (keys, item use, packets,
  `ClientTickEnd`) runs as usual.
* `ClientLevel.tick()` stops the world border, the game time (`c.entities.game_time`) and weather
  while not running normally: game time **entities** (done); the world border is the core's
  (`WorldBorder` lerp is not frozen yet: core, not done).
* 26.3 stepped interpolation advances `getRelativeTickSpeed()` (= `tickrate / 20` above 20 TPS)
  per tick: **entities** (done).
* **Driver (timing loop):** `Minecraft.deltaTracker` is `new DeltaTracker.Timer(20, 0,
  this::getTickTargetMillis)`, and `advanceGameTime(ms)` divides the elapsed milliseconds by
  `getTickTargetMillis(50)` = `c.entities.tick_rate.tick_target_millis(50.0)`: while the level runs
  normally, `max(50, 1000 / tickrate)`, otherwise 50. So a slower server tick rate (e.g. `/tick
  rate 10`) makes the client tick every 100 ms; a faster one does not speed the client up; a
  frozen level keeps 50 ms ticks. The driver must call `tick_target_millis(50.0)` each frame
  (the value is a float of ms; vanilla computes `deltaTicks = (float)(now - last) /
  targetMspt` and keeps the fractional residual) instead of assuming 50 ms.
* Rendering-only uses (`textureManager.tick`, gizmos, camera partial tick of frozen entities,
  sounds) have no protocol effect.

## Chat, session, registries and tags

* `chat` (src/chat): `ClientPacketListener`'s chat state, `sendChat`/`sendCommand`/
  `sendUnattendedCommand`, the chat screen (`ChatScreen`, `EditBox`, `CommandSuggestions`) driven by
  the same `Key`/`Char` inputs a tape records, and the command tree (`golem_auth::command`).
  Read-only views: `chat.screen_text()`, `chat.visible_suggestions()`, `chat.events`,
  `chat.has_chat_session()`, `chat.enforces_secure_chat()`, `chat.permission_level()`.
* `session` (src/session.rs): login (`ClientHandshakePacketListenerImpl`), configuration
  (`ClientConfigurationPacketListenerImpl`) and the play half of `ClientCommonPacketListenerImpl`
  (cookies, transfers, resource packs via a port of `ServerPackManager`, server links, report
  details, code of conduct). `session.cookies`, `session.server_brand`, `session.enabled_features`.
* `registry` (src/registry.rs): `c.registries` (what `registry_data` synchronised: `elements`,
  `name_of`, `id_of`) and `c.tags` (`update_tags`, per registry, falling back to the vanilla data
  pack's tags for registries the server did not send): `contains(v, registry, tag, id)`, `ids`,
  `has_tag`, `tag_names`. Block tags that differ from vanilla rebuild a per-connection
  `simworld::StateTable` (`c.state_table()`); everything that asks "is this block climbable / in
  this tag" must go through `c.state_table()` or `c.tags`, never `StateTable::get(v)`, which is
  the vanilla-tag table.
* `Client::reset_connection()` (transfer, reconnect) clears protocol state, level, registries and
  tags; cookies and `chat.recent_chat` survive, as in vanilla.

## Inventory and screens

`inventory` (src/inventory) owns the local player's inventory and menus (`golem-menu`'s
`Containers`: `player.getInventory()`, `inventoryMenu`, `containerMenu`), the screens over them and
everything a GUI sends. Read-only views for the other subsystems, on `c.inventory`:
`held(Hand)`, `selected_slot()`, `equipment(EquipmentSlot)`, `carried()`, `container_id()`,
`state_id()`, `has_container_open()`, `is_screen_open()`, `screen_class()`, `inventory()`,
`containers()`, `env()`. Predictions other subsystems make go through `set_selected_slot`,
`remove_from_selected(all)`, `set_held(hand, stack)`. Worn items reach the movement simulation
through `entities::equipment::apply_worn_equipment` whenever they change.

* **Replay rule (raw input vs `Gui::Action`).** Screens are driven only by raw input, as in vanilla:
  `MouseButton` (window coordinates → GUI coordinates → `getHoveredSlot` through each screen's
  geometry), `Key`, `Char`, `Scroll`, `MouseMove` (cursor position) and `Frame`. A tape's
  `Gui::Action` records of calls this module makes (`containerInput`, `inventoryButtonClick`,
  `placeRecipe`, `creativeItemAdd/Drop`, `slotStateChanged`, `anvilName`, `merchantSelect`,
  `signDone`, `bookSave/Sign`, `respawn`) are never replayed: the module logs its own calls
  (`take_gui_call()`) and the verifier compares the two logs in order (quick-craft middle calls as a
  multiset: vanilla iterates a `HashSet<Slot>`). Other `Gui::Action`s (interact's) still go to
  `Client::input`. `Gui::Screen` records go to `Client::input` too: golem has already made its own
  screen changes (`take_screen_change()` logs them); the record cross-checks them and is followed
  only for screens golem does not model (loading, pause, book view ...).
* **Frames.** `InputEvent::Frame` is the end of a rendered frame: `MouseHandler
  .handleAccumulatedMovement` (`mouseMoved`/`mouseDragged`, so drag-distribute only advances once
  per frame) and the render pass (`hoveredSlot`, which hotbar/drop keys use, and `onStopHovering`,
  which sends `ServerboundSelectBundleItemPacket(slot, -1)` when the cursor leaves a bundle). The
  verifier sends one at every `FrameStart` record. The exception is a 26.3 SDL cursor event that
  vanilla read in the next frame's `pollEvents`: there the `Frame` goes before that event (recorder/TAPE.md,
  "Frames and ticks"). A live driver must send one per frame, after
  that frame's ticks and after that frame's `Turn` (if the mouse moved). `turnPlayer` runs every
  frame while the window is active and the mouse grabbed, also with nothing accumulated: for a
  frame without a `Turn`, `Client::input(Frame)` applies `turn(0, 0)`, which re-rounds a boat
  passenger's yaw (`AbstractBoat.clampRotation`). So a driver must send `Frame` for every rendered
  frame, not only for frames with input, or riders' yaw drifts by an ulp from vanilla's.
* **Window.** `c.inventory.window` (screen and GUI-scaled sizes) lays the screens out; the verifier
  takes it from the tape's Meta. `c.inventory.clock_offset_nanos` turns the driver clock into
  `Util.getMillis()` for the 250 ms double-click rule.
* The inventory key reaches the module through `interact::open_inventory` →
  `inventory::open_inventory_key` (`isServerControlledInventory` → `PlayerCommand OPEN_INVENTORY`,
  else `InventoryScreen`, which turns into `CreativeModeInventoryScreen` with infinite materials).
* `inventory::sync(c)`: abilities and game mode into the menus' player, worn equipment into the
  movement simulation; interact calls it at the start of its hooks (the verifier before each State
  record).
* **What a live driver feeds this module.** Only raw input, as GLFW/SDL would deliver it, in the
  order it happens within a frame:
  1. `MouseMove { x, y }` (window coordinates) whenever the OS cursor moves. While a screen is open
     the cursor is free; on screen open/close the module re-centres it as `MouseHandler` does.
  2. `MouseButton { action (1 press, 0 release), button (GLFW numbering up to 26.2; SDL 1 left,
     3 right, 2 middle on 26.3), mods, x, y, mappings }`: `x`/`y` are the cursor's window
     coordinates, `mappings` the key mappings bound to that button (`key.attack`, `key.use`,
     `key.pickItem`, ...). Double clicks are two presses less than 250 ms apart on the client clock.
  3. `Key { action (1 press, 2 repeat, 0 release), key (GLFW key code; 26.3: SDL scancode), mods,
     mappings }` with the mappings bound to that key (`key.inventory`, `key.drop`,
     `key.swapOffhand`, `key.hotbar.N`, `key.pickItem`, `key.chat`, ...), then `Char { codepoint }`
     for each character the key produced (text fields read only `Char`).
  4. `Scroll { dx, dy }` and `Focus { focused }`.
  5. At the end of every rendered frame, after the frame's ticks and its `Turn`: `Frame` (the
     render pass: hovered slot, drags, bundle hover packets, the recipe book's frame time).
  Also: `c.inventory.window` set to the driver's window (screen size and GUI-scaled size, as
  `Window.getGuiScaledWidth/Height` give them for the GUI scale) before the first screen opens;
  `c.now_nanos()` advancing with the driver's clock (`Util.getNanos`; `clock_offset_nanos` stays 0
  live). Screens this module opens are not reported back with `InputEvent::Screen`; only screens
  owned elsewhere are (the driver's `LevelLoadingScreen`).
* **For a controller** (all from the events above, never by calling menu code directly): open the
  inventory with a `key.inventory` press/release; click slot `i` by moving the cursor to
  `c.inventory.slot_window_pos(i)`, letting a `Frame` pass (the hovered slot is set by render), and
  pressing/releasing a button (shift in `mods` for quick-move); drag by press, moves with `Frame`s
  over the slots, release; type with `Char` (plus `Key` for enter, backspace, arrows); press widget
  buttons (Done, Sign, Leave Bed, recipe-book button) by clicking their window position
  (`crate::inventory::widgets(c)`: each widget's name and window-coordinate centre); close with
  escape (GLFW 256 / SDL 41) or `key.inventory`. Read back with `screen_class()`, `containers()`
  (menus, slots, carried), `carried()`, `container_id()`, and `take_gui_call()` (what the game would
  have called: `containerInput`, `anvilName`, `signDone`, `bookSave`, ...).