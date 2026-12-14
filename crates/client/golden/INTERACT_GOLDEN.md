# Interaction goldens

`crates/client/data/interact_<ver>.bin` holds cases run through the REAL client code on a JVM rig
(`java/igolden/IRig.java`: a real `LocalPlayer` in a real `ClientLevel`, outbound packets captured
from a fake `Connection`) and their outcome. `cargo test` replays every case against golem without
Java (`crates/client/src/interact/golden.rs`).

```sh
heavy crates/client/golden/run-interact.sh 26.2          # regenerate (≈75 s, ≈440k cases)
heavy cargo test --release -p golem-client interact::golden -- --nocapture
GOLDEN_ONLY=DoorBlock GOLDEN_SHOW=3 heavy cargo test --release -p golem-client interact::golden -- --nocapture
```

Replay options (environment): `GOLDEN_ONLY=ClassA,ClassB` (target block class, held item class,
held block item's block class or target entity class), `GOLDEN_KIND=use|attack|entity|attack-entity`, `GOLDEN_CASE=i,j`, `GOLDEN_SHOW=n` (print
n failures in full), `GOLDEN_SIGS=n` (most common failure signatures), `GOLDEN_REPORT=file`
(per-class pass table), `GOLDEN_VER=26.2`, `GOLDEN_BLESS=1` (rewrite the pass set), `GOLDEN_DIR=dir`
(read the `.bin` / `.pass` from another directory, e.g. a partial set made with
`GOLDEN_OUT=dir/interact_26.2.bin GOLDEN_JAVA_OPTS=-Dgolden.sets=entities`).

## Gate

`crates/client/data/interact_<ver>.pass` is a zlib-compressed bitset: bit *i* set = case *i* passed
when last blessed. The test fails when a blessed case fails. Bless after a change that only adds
passes (`GOLDEN_BLESS=1`, full case set). Regenerating the `.bin` changes case indices: re-bless
in the same commit.

## Case generation (`java/igolden/Cases.java`)

Target block at (8, 70, 8), stone below unless stated. Sets:

* `use` — every block, ≤12 sampled states, faces UP/NORTH, empty hand and stone; plus sneaking,
  off-hand only, adventure and spectator on the default state.
* `items` — 12 tool-like items on every block's default state; ≈330 interesting items on one block
  per class (survival UP, survival WEST, creative); every item on stone (standing, sneaking,
  creative, off hand) and into the air (survival, creative, falling, shield in the off hand).
* `place` — every block item placed against stone: 36 cases over faces, hit points, yaw/pitch,
  sneaking, creative, a floor under the place position for some.
* `env` — one block item per block class placed next to / into ≈60 neighbour kinds (fences,
  walls, panes, stairs, slabs, fluids, replaceable plants, snow, ...), clicking its own block in
  sampled states from every face (stacking, double slabs, candles), and with the player standing
  in the place position.
* `attack` — every block × 12 tools: `startAttack` + 8 × `continueAttack(true)`, on the ground, in
  the air and in creative; creative breaking next to reshaping blocks.
* `bedata` — blocks with block entity data from the server (signs, ...).
* `entities` — right-clicking (kind 2) and attacking (kind 3) every pickable entity type
  (`java/igolden/EntityCases.java`): variants per type (adult / baby, tamed by the player / by
  someone else, sitting, hurt, saddled, chested, armoured, sheared, ridden by a zombie, leashed to
  the player, holding a pig's lead, and per-class states such as a brown mooshroom, a dancing
  allay, a panda on its back, a scared armadillo, a dancing or admiring piglin), × held items (empty,
  the type's foods and taming items, ≈35 generic items: named and plain name tag, lead, shears,
  buckets, saddle, armour, carpet, chest, dyes, bowl, brush, spawn eggs, golden dandelion, a block,
  ...) in the main hand; a smaller item set sneaking, in creative, in the off hand (alone and with a
  block in the main hand), in adventure and spectator; empty hand / sword attacks in survival and
  creative.

  An entity case is built the way a server sends it: a "server" copy of each entity is created
  (`EntityType.create(level, LOAD)`; item frames and leash knots with their block constructors),
  configured, and its pairing packets come from the real `ServerEntity.sendPairingData` (add entity,
  entity data, attributes, equipment, passengers, leash link) on an allocated `ServerEntity`. The
  real `ClientPacketListener` handles them (that creates the client's entity), and the same frames
  go into the file: the Rust replay feeds them through `Client::handle`. The target stands at
  (8.5, 70, 8.5) on stone facing north; the player 1.2 blocks in front of its north face; the hit is
  on that face (`EntityHitResult`, at a fraction of its height: 0.5, five heights for armor stands).
  No frame is rendered, so delayed leash holders stay unresolved until game code asks
  `getLeashHolder()` (golem resolves them on `InputEvent::Frame`, as `EntityRenderer.shouldRender`
  does every frame).

Each case resets the rig: blocks set with `LevelChunk.setBlockState(pos, state, 0)` (no neighbour
updates; creates empty block entities), player `snapTo`, no velocity, `onGround` as given, not
sprinting, `keyPresses` = shift only, inventory cleared then main item in slot 0 / off item in slot
40 (default components), `attackStrengthTicker` 100, no cooldowns, `rightClickDelay` = `missTime` =
0, `MultiPlayerGameMode` destroy state cleared, prediction sequence 0, `Minecraft.hitResult` set.
Item attribute modifiers of the held item are NOT applied (the player does not tick).

The rig loads the vanilla recipes (`RecipeManager` as the server builds it; 26.3 through
`ReloadableServerRegistries`) and gives the client the synchronised property sets and stonecutter
recipes (`ClientRecipeContainer`), so campfire inputs are real. Screens opened by an item use
(`writable_book` → `BookEditScreen`) are swallowed: `RigGui.setScreen` (26.2+, `java/igolden_gui`)
or `RigMinecraft.setScreen` (26.1.2, `java/igolden_mc`); user properties are the offline ones.
Cases that still throw on the rig are left out and listed by the generator (none since then).

The `.pass` ratchet is indexed by case number. After regenerating, copy the old `.bin`/`.pass`
to a directory and run once with `GOLDEN_REMAP=<dir> GOLDEN_BLESS=1`: the baseline is carried
over by case input.

## File format

Big-endian (`DataOutputStream`). Header: the 9 bytes `GOLEMINT3` (`GOLEMINT1` / `GOLEMINT2` files
are still read: without the v2 / v3 fields), `writeUTF(version)`, `int count`, then one zlib stream
with `count` cases:

| field | type |
|---|---|
| kind | u8: 0 use (`startUseItem`), 1 attack (`startAttack` + continueTicks × `continueAttack(true)`), 2 use on an entity, 3 attack an entity (as 0 / 1 with an `EntityHitResult`) |
| mode | u8 `GameType` id |
| flags | u8: shift \| onGround<<1 \| miss<<2 \| inside<<3 |
| continueTicks | u8 |
| x, y, z | f64 × 3 player position |
| yRot, xRot | f32 × 2 |
| main item, count | i32 registry id (-1 empty), u8 |
| off item, count | i32, u8 |
| blocks | u8 n, then n × (dx, dy, dz i8, state u16) relative to the target; later entries win |
| block entity data (v2) | u8 n, then n × (dx, dy, dz i8, u16 len, NBT tag as the client loaded it) |
| named (v3) | u8: bit 0 / 1 = the main / off hand stack has `CUSTOM_NAME` "Golem" |
| entity frames (v3) | u8 n, then n × (u16 len, frame = play clientbound codec output: varint id + body) |
| target (v3) | i32 entity id of the hit entity (kind 2 / 3), -1 otherwise |
| hit | dx, dy, dz i8; face u8 (`Direction` ordinal); location f64 × 3 (entity cases: the location on the entity) |
| packets | u8 n, then n × (u16 len, frame = play serverbound codec output: varint id + body) |
| results | u8 n, then n × UTF: `on:X` from `useItemOn`, `use:X` from `useItem`, `ent:X` from `interact` (entity); X ∈ SUCCESS, SUCCESS_SERVER, CONSUME, FAIL, PASS, TRY_WITH_EMPTY_HAND |
| block changes | u8 n, then n × (dx, dy, dz i8, state u16): every changed state within radius 3 |
| main, off after | (i32 item, u8 count) × 2 |
| out flags | u8: usingItem \| usedOffHand<<1 \| isDestroying<<2 \| sprinting<<3 |
| useItemRemaining, rightClickDelay, missTime, destroyDelay | i32 × 4 |
| destroyProgress | f32 |

## Masks

* Random plant age: `GrowingPlantHeadBlock.getStateForPlacement` (kelp, twisting / weeping / cave
  vines) sets `age` from the client level's random, which vanilla seeds from the clock. Two states
  of such a block that differ only in `age` compare equal; every run prints how many block states
  this mask accepted.

## Entity defaults

`GOLDEN_MAIN=GenEntityDefaults heavy crates/client/golden/run-interact.sh <ver>` writes
`crates/client/data/interact_entity_defaults_<ver>.txt`: the default base value of every attribute of
every living entity type (`DefaultAttributes`). A server sends only attributes that changed, so the
client's `getMaxHealth()` (and the health a new entity starts with) comes from these.
