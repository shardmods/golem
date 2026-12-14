# extractor

Boots the real game's registries (`SharedConstants.tryDetectVersion(); Bootstrap.bootStrap();`) and
dumps everything the client simulation needs into `golem/data/<ver>.bin`, which
`golem/src/data` embeds and reads. No value in those files is hand-typed.

## Regenerating

```sh
heavy extractor/run.sh 26.1.2 26.2 26.3      # ~10 s per version, -Xmx2g
PATH=$HOME/.cargo/bin:$PATH heavy cargo test -p golem data::
```

`run.sh` compiles `Extract.java` with plain `javac` against the unpacked server bundle
(`ref/gen/<ver>/{libraries,versions}`; if that is missing it unpacks `ref/jars/<ver>-server.jar`
itself) and runs it. Needs JDK 25+ (`JAVA_HOME`, default `~/re-tools/jdk-25.0.5+8`); the reference
tree can be moved with `GOLEM_REF`. Output:

- `golem/data/<ver>.bin` — the data file (checked in)
- `extractor/out/<ver>.summary.txt` — counts, the list of dynamic-shape blocks, tag rules, and
  item components that have no static network encoding (not checked in)

### A new game version

1. Put the server jar at `ref/jars/<ver>-server.jar` and run `extractor/run.sh <ver>`.
2. If `javac` fails, an API moved. Add a small reflective shim next to the existing ones
   ("version shims" in `Extract.java`: `blocksMotion`, `isViewBlocking`, `isInstantaneous`,
   `VanillaRegistries` lookup, vanilla pack layers, `EntityType` constants).
3. If the run throws, read the message: the extractor refuses to guess. Typical causes are a new
   `VoxelShape` class, a shape function consulting a block tag (`Tags not bound`), a probe finding
   a dependence the bytecode analysis missed, or an enum that changed.
4. Add a `Ver` variant and an `include_bytes!` arm in `golem/src/data/mod.rs`, then run the tests
   (they cross-check every registry id and block state id against Mojang's `--reports` output in
   `ref/gen/<ver>/out/reports`).

## What is extracted, and how

- **Registries**: every registry in `BuiltInRegistries.REGISTRY`, names in network-id order.
- **Block states**: for every id in `Block.BLOCK_STATE_REGISTRY`, the flags and numbers listed
  under `STAT`/`STCD` below, and five shapes (collision, outline, visual, support, interaction)
  taken with `EmptyBlockGetter.INSTANCE, BlockPos.ZERO, CollisionContext.empty()`.
- **Shapes** are deduplicated and stored in the game's exact internal form (coordinate lists and
  voxel bitset) as well as `toAabbs()`, so `VoxelShape.collide` can be ported bit for bit.
- **Dynamic shapes**: a stored shape is flagged when the real one depends on the
  `CollisionContext` (ctx), the world (level) or the position (pos). Two independent methods must
  agree: (a) probing — 257 synthetic contexts, a recording `BlockGetter`, several positions; and
  (b) a bytecode walk (`java.lang.classfile`) of the block class's shape methods. A dependence seen
  by probing but not by the bytecode walk aborts the run; the reverse is flagged and logged.
- **Offset blocks** (bamboo, pointed dripstone, flowers, ...): shapes are stored *without* the
  offset. The extractor checks, at several positions, that the real shape equals
  `base.move(state.getOffset(pos))`. Offset type and max offsets are stored per block.
- **Tags** are left unbound during extraction, so any code path that consults a tag throws
  instead of silently answering false. Predicates that do consult one (26.3: `isSuffocating` reads
  `#minecraft:causes_suffocation`) are resolved into a *tag rule*: the extractor finds which tags
  flip the result, proves the predicate is a plain OR over them, stores the value under vanilla
  tags and records the rule.
- **Items**: class, block, max stack size, max damage and the default components, built against
  the vanilla registries like the game's own "Default Components" report. Each component is
  stored in the game's network encoding (its own `StreamCodec`). Components whose value references
  a data-driven registry (jukebox songs, trim materials, ...) have no session-independent
  encoding and are marked as such.
- **Entity types**, **fluids and fluid states**, **mob effects** (with attribute modifiers),
  **attributes**, the **default attribute set** of every living entity type.
- **Vanilla tags** of every static registry, resolved by the game's `TagLoader` from the vanilla
  datapack in the jar. The server sends the live tags; these are the fallback and test fixture.

## Binary format (version 1)

Little-endian throughout. `f32`/`f64` are raw IEEE-754 bits. `str` is a `u32` index into `STRS`.
An absent optional id is `0xFFFFFFFF`.

```
header   "GOLEMDAT"  u32 format_version  u32 section_count
         section_count × { char[4] tag, u32 offset, u32 length }     offsets are from file start
```

Sections start on 8-byte boundaries; nothing inside a section is padded. Readers must consume
each section exactly.

| tag | contents |
| --- | --- |
| `STRS` | `u32 n`, `u32 offset[n+1]` (into the blob), UTF-8 blob |
| `META` | `str id`, `str name`, `u32 protocol_version`, `u32 world_version`, `str series`, `str version_json`, `u32 caps` (bit 0: `blocksMotion()` exists; bit 1: `isViewBlocking` takes a near-plane box) |
| `REGS` | `u32 n`; per registry (in registry-of-registries id order): `str name`, `u32 count`, `str entry[count]` (index = network id) |
| `ENUM` | `u32 n`; per table: `str name`, `u32 count`, `str constant[count]` (index = ordinal). Tables: `push_reaction`, `mob_effect_category`, `attribute_sentiment`, `attribute_operation`, `support_type`, `direction`, `mob_category` |
| `CLSS` | `u32 n`; per class: `str simple_name`, `u32 parent` (class index or none). Java class chains of blocks, items, fluids, entities, effects |
| `TAGS` | `u32 n`; per registry: `str registry`, `u32 tags`; per tag (sorted by name): `str name`, `u32 count`, `u32 id[count]` (in `TagLoader` order) |
| `BLKS` | `u32 n`; per block (index = block id): see below |
| `SPRP` | property value indices: for block `b` and its `i`-th state, `nprops` bytes at `b.prop_values_offset + i * nprops`, one value index per property |
| `STAT` | `u32 n`; per block state id: 32-byte hot record, see below |
| `STCD` | `u32 n`; per block state id: 16-byte cold record, see below |
| `TRUL` | `u32 n`; per rule: `u32 count`, `count × { str block_tag, u32 flag_mask }`. Rule 0 is empty |
| `SHAP` | `u32 n`; per shape: see below. Id 0 is `Shapes.empty()`, id 1 is `Shapes.block()` |
| `FLUD` | `u32 n`; per fluid: `u32 class, source_fluid, flowing_fluid, first_state, num_states, default_state, bucket_item?`, `f32 explosion_resistance`. Then `u32 m`; per fluid state id: `u16 fluid`, `u8 amount`, `u8 flags` (1 source, 2 falling, 4 empty), `f32 own_height`, `u32 legacy_block_state` |
| `ITEM` | `u32 n`; per item: `u32 class, block?, max_stack_size, max_damage, ncomponents`; per component (sorted by type id): `u32 type`, `u8 encodable`, `u32 len`, `u8 bytes[len]` |
| `ENTT` | `u32 n`; per entity type: `f32 width, height, eye_height`, `u8 flags` (1 fixed, 2 fireImmune, 4 canSummon, 8 canSerialize, 16 trackDeltas, 32 canSpawnFarFromPlayer, 64 living), `u8 mob_category`, `u32 client_tracking_range, update_interval, class` |
| `ATTR` | `u32 n`; per attribute: `f64 default, min, max`, `u8 client_syncable`, `u8 sentiment` |
| `EFCT` | `u32 n`; per effect: `u32 class`, `u8 category`, `u8 instantaneous`, `u32 color`, `u32 nmods`; per modifier: `u32 attribute`, `str id`, `f64 amount` (amplifier 0; scales by `amplifier + 1`), `u8 operation` |
| `DATT` | `u32 n`; per entity type with a default attribute supplier: `u32 entity_type`, `u32 count`, `count × { u32 attribute, f64 base }` (sorted by attribute id) |

### `BLKS` record

```
u32 class            u32 first_state      u32 num_states     u32 default_state    u32 item?
f32 friction         f32 speed_factor     f32 jump_factor    f32 explosion_resistance
f32 destroy_time     u8 flags (1 hasCollision, 2 dynamicShape)
u8 offset_type (0 none, 1 XZ, 2 XYZ)      f32 max_horizontal_offset   f32 max_vertical_offset
u32 nprops           u32 prop_values_offset
nprops × { str name, u8 kind (0 bool, 1 int, 2 enum), u32 nvalues, str value[nvalues] }
```

A block's states are contiguous: `first_state .. first_state + num_states`.

### `STAT` record (32 bytes)

```
u32 flags            u16 block            u16 collision_shape   u16 outline_shape
u8 fluid_state       u8 light_emission
f32 friction         f32 speed_factor     f32 jump_factor       f32 destroy_speed
u8 push_reaction (ordinal in ENUM push_reaction)    u8 light_dampening    u16 tag_rule
```

Flag bits:

| bit | meaning | bit | meaning |
| --- | --- | --- | --- |
| 0 | isAir | 15 | collision depends on level |
| 1 | canBeReplaced() | 16 | collision depends on position (offset) |
| 2 | blocksMotion() (≤ 26.2) | 17 | outline depends on context |
| 3 | isSolid() | 18 | outline depends on level |
| 4 | liquid() | 19 | outline depends on position (offset) |
| 5 | requiresCorrectToolForDrops | 20 | has offset function |
| 6 | isSuffocating at ZERO | 21 | block.hasDynamicShape() |
| 7 | isViewBlocking at ZERO | 22 | useShapeForLightOcclusion |
| 8 | isRedstoneConductor at ZERO | 23 | propagatesSkylightDown |
| 9 | canOcclude | 24 | ignitedByLava |
| 10 | isSolidRender | 25 | isRandomlyTicking |
| 11 | hasBlockEntity | 26 | isSignalSource |
| 12 | collision shape is the full cube | 27 | block hasCollision |
| 13 | collision shape exceeds the unit cube | 28 | fluid state is empty |
| 14 | collision depends on context | | |

Bits named in the state's tag rule hold the value under vanilla tags; at runtime they are set iff
the block is in one of the rule's tags.

### `STCD` record (16 bytes)

```
u16 visual_shape   u16 support_shape   u16 interaction_shape   u16 occlusion_shape
u32 face_sturdy    bit = direction.ordinal() * 3 + supportType.ordinal()
u16 shape_deps     3 bits (1 ctx, 2 level, 4 pos) per shape: collision, outline, visual, support, interaction
u16 reserved
```

### `SHAP` record

```
u8 class (0 ArrayVoxelShape, 1 CubeVoxelShape, 2 SliceShape)
u8 flags (1 = the Shapes.block() instance, 2 = the Shapes.empty() instance)     u16 reserved
u32 nx   u32 ny   u32 nz   u32 naabb
f64 xs[nx+1]   f64 ys[ny+1]   f64 zs[nz+1]          getCoords(axis)
naabb × { f64 minX, minY, minZ, maxX, maxY, maxZ }   toAabbs(), in order
u8 voxels[ceil(nx*ny*nz / 8)]                        bit (x*ny + y)*nz + z, LSB first = isFull(x, y, z)
```

Shapes are deduplicated on class, instance flags, coordinates and voxels.
