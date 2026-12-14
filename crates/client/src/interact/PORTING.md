# Porting block and item classes (interact/blocks, interact/items)

Golem must send byte-identical packets to the real Minecraft client, so every client-side block /
item method that influences what happens on a right click is ported **literally** from the
decompiled 26.2 source, `ref/src/26.2/net/minecraft/world/level/block/<Class>.java` and
`ref/src/26.2/net/minecraft/world/item/<Class>.java`. Never write from memory of older Minecraft
versions; read the Java file and translate it statement by statement, keeping the order of checks.

## How dispatch works

`blocks/mod.rs` keeps one `BlockClass` per Java class: the methods that class itself declares.
Calling e.g. `blocks::update_shape(lv, state, ...)` walks the block's Java class chain (most
derived first) and calls the first class that registered `update_shape`; no class = Java's default.
So: register a method on exactly the Java class that declares it (an abstract parent like
`VegetationBlock` too), and subclasses inherit it automatically. `items/mod.rs` does the same for
item classes (`ItemClass`). `crates/client/golden/java_methods_26.2.txt` lists, for every class,
which of these methods it declares and their size in lines (`B <class> <parent> concrete|abstract <method>:<lines>...`).

Block methods (signatures in `blocks/mod.rs`):

| field | Java | default when no class has it |
|---|---|---|
| `get_state_for_placement(lv, block, ctx) -> Option<u16>` | `getStateForPlacement(BlockPlaceContext)` (`null` = None) | `Some(default state)` |
| `can_be_replaced(lv, state, ctx) -> bool` | `canBeReplaced(state, BlockPlaceContext)` | `blocks::can_be_replaced_default` |
| `can_survive(lv, state, pos) -> bool` | `canSurvive` | true |
| `update_shape(lv, state, pos, direction, neighbour_pos, neighbour_state) -> u16` | `updateShape` (`directionToNeighbour` = `direction`) | state unchanged |
| `set_placed_by(c, pos, state, stack)` | `setPlacedBy` | nothing |
| `use_without_item(c, state, hit) -> IResult` | `useWithoutItem` | `IResult::Pass` |
| `use_item_on(c, state, stack, hand, hit) -> IResult` | `useItemOn` | `IResult::TryEmptyHand` |
| `get_signal` / `get_direct_signal(lv, state, pos, direction) -> i32`, `own_signal(lv, state, pos)` | `getSignal` / `getDirectSignal` / `ownSignal` | `ownSignal` / 0 / 0 |

Item methods (`items/mod.rs`): `use_on(c, &UseOnCtx)`, `use_(c, hand)`, `get_use_duration(stack, v)`,
and for `BlockItem` subclasses `update_placement_context`, `get_placement_state`, `can_place`,
`place_block`, `must_survive`.

A call to `super.method(...)` in Java = call the parent's Rust function directly if it is ported
(e.g. `vegetation_can_survive(lv, state, pos)`), or the framework default
(`blocks::can_be_replaced_default`, `place::block_item_get_placement_state`, ...). A Java call
`state.canSurvive(level, pos)` on some (maybe other) state = `blocks::can_survive(lv, state, pos)`
(dispatches); same for `blocks::update_shape`, `blocks::can_be_replaced`,
`blocks::get_state_for_placement`.

## Worked examples (read them first)

`blocks/slab.rs`, `blocks/stair.rs`, `blocks/door.rs` (placement, survival, shape updates,
setPlacedBy, use), `blocks/containers.rs` (`useWithoutItem` returning SUCCESS, simple facings),
`items/weapons.rs` (`BowItem.use`), `items/tools.rs` (`ShovelItem.useOn`),
`items/block_items.rs` (`DoubleHighBlockItem.placeBlock`).

## What is available

* `lv: &Lv` (blocks/mod.rs) — read-only level: `lv.get(pos)` (`getBlockState`),
  `lv.fluid_is_water(pos)` (`getFluidState(pos).is(Fluids.WATER)`), `lv.is_water_at(pos)`
  (`isWaterAt`, FluidTags.WATER), `lv.in_tag(state, "logs")` (`state.is(BlockTags.LOGS)`, tag path
  without namespace), `lv.face_sturdy(pos, dir, SupportType::Full|Center|Rigid)`,
  `lv.can_support_rigid_block(pos)`, `lv.can_support_center(pos, dir)`, `lv.max_y()`, `lv.min_y()`,
  `lv.has_neighbor_signal(pos)`, `lv.get_signal(pos, dir)`, `lv.get_direct_signal(pos, dir)`,
  `lv.get_best_neighbor_signal(pos)`, `lv.may_build()`, `lv.has_infinite_materials()`, `lv.player`
  (`golem_sim::LocalPlayer`: `get_y_rot()`, `get_x_rot()`, `is_shift_key_down()`, `position()`,
  `abilities()`), `lv.c` (the `Client`), `lv.t` (the table below).
* `lv.t: &Table` (world.rs) — block states: `t.with(s, "facing", "north")`, `t.with_bool`,
  `t.with_int`, `t.with_dir(s, "facing", Direction::North)`, `t.prop(s, "half") -> Option<&str>`,
  `t.prop_is(s, name, value)`, `t.get_bool`, `t.get_int`, `t.get_dir`, `t.has_prop`,
  `t.cycle(s, "open")`, `t.default_state(block)`, `t.default_of("minecraft:water")`, `t.air`,
  `t.block_of(s)`, `t.same_block(a, b)` (`a.is(b.getBlock())`), `t.is_block(s, "minecraft:stone")`
  (`state.is(Blocks.STONE)`), `t.instance_of(s, "LeavesBlock")` (`getBlock() instanceof X`, classes
  only), `t.flags(s).is_air() / is_replaceable() / is_solid() / blocks_motion() / is_liquid() /
  is_collision_full_block() / is_redstone_conductor() / is_signal_source() / can_occlude()`,
  `t.fluid(s)` (`.amount`, `.is_source()`), `t.fluid_is_water(s)`, `t.fluid_in_water_tag(s)`,
  `t.fluid_in_lava_tag(s)`, `t.face_sturdy(s, dir, support)`, `t.block_item(block)` (`asItem`),
  `t.collision(s)` / `t.outline(...)` shapes (`golem_math::VoxelShape`), `t.d` (raw game data).
  Property values are the Java serialized names (`"lower"`, `"north"`, `"true"`, `"inner_left"`).
* `ctx: &PlaceCtx` (place.rs) — `BlockPlaceContext`: `clicked_pos()`, `clicked_face()`,
  `click_location()`, `is_inside()`, `horizontal_direction()`, `rotation()`,
  `nearest_looking_direction()`, `nearest_looking_directions()`, `nearest_looking_vertical_direction()`,
  `is_secondary_use_active()`, `replacing_clicked_on_block()`, `can_place(lv)`, `ctx.item`
  (`getItemInHand()`), `ctx.hand`, `ctx.at(lv, pos, dir)` (`BlockPlaceContext.at`).
* `golem_math::{BlockPos, Direction, Vec3}`: `pos.above()`, `below()`, `relative(dir)`,
  `offset(dx,dy,dz)`; `Direction::VALUES` (Java `Direction.values()` order), `opposite()`,
  `clockwise()` (`getClockWise`), `counter_clockwise()`, `axis()` (`.is_horizontal()`),
  `step_x/y/z()`, `Direction::from_y_rot(f64)`, `Direction::from_2d_data_value`. Direction names:
  `world::dir_name(d)`, `world::dir_by_name(s)`.
* Mutations (only in `&mut Client` methods): `crate::interact::level::set_block(c, pos, state, flags)`
  (`level.setBlock`; `setBlockAndUpdate` = flags 3), `c.interact.inv.in_hand(hand)` /
  `in_hand_mut(hand)` / `set_in_hand(hand, stack)` (`player.getItemInHand` / `setItemInHand`),
  `items::consume(c, hand, n)` (`itemStack.consume(n, player)`), `items::start_using_item(c, hand)`.
  To read the level inside a `&mut Client` method: `let Some(lv) = Lv::new(c) else { ... };` then
  drop `lv` before mutating (copy what you need out first).
* Items: `golem_proto::item::ItemStack` (`is_empty()`, `item` (registry id), `count`, `shrink`,
  `grow`, `get(Kind::X, c.v)` / `has(Kind::X, c.v)` for data components, `golem_item::{Kind, Value}`),
  `items::item_is(c, stack, "minecraft:bucket")` (`stack.is(Items.BUCKET)`),
  `items::item_in_tag(c, stack, "arrows")` (`stack.is(ItemTags.ARROWS)`),
  `blocks::item_is_block_item(t, stack, block)` (`stack.is(this.asItem())`),
  `items::has_infinite_materials(c)`.
* Results (`result.rs`): `IResult::SUCCESS` (swing), `IResult::SUCCESS_SERVER`, `IResult::CONSUME`,
  `IResult::Fail`, `IResult::Pass`, `IResult::TryEmptyHand`; `.without_item()`,
  `.held_item_transformed_to(stack)`.

## The client side only

This code runs on the CLIENT (`level.isClientSide()` is true; `level instanceof ServerLevel` is
false). Skip everything inside `if (!level.isClientSide())` / `if (level instanceof ServerLevel)`,
and skip sounds, particles, `gameEvent`, stats/awards, `scheduleTick`, advancement triggers. Keep
every check and every `level.setBlock` the client itself executes, in Java's order. Write a short
comment where you skip something non-obvious.

Golem has no block entity contents. Where Java reads a block entity (`level.getBlockEntity(pos)
instanceof X x` then x's contents), behave as for a freshly placed, empty block entity of that type
(that is what the goldens use) and mark it `// SEAM block entity: ...`. Java interfaces
(`instanceof SimpleWaterloggedBlock`, `BonemealableBlock`, ...) are not in the class table: decide
from the Java sources which classes implement them and write that list as a helper with a comment.

## Rules

* Edit ONLY your batch file(s) (named in your task). Do not edit `mod.rs`, `place.rs`, `world.rs`,
  other batch files or anything outside. If you need a helper, write it in your file. If the
  framework itself seems wrong, stop and report it instead of working around it.
* One `BlockClass { name: "JavaSimpleName", field: Some(fn), ..BlockClass::EMPTY }` per Java class,
  each method a separate `fn` with a doc comment naming the Java method. Keep Java's variable names
  (snake_case) and structure.
* Every cargo command must go through `heavy` (a hook rejects it otherwise). Use the commands from
  your task; do not run `cargo` in any other directory.

## Gate

`interact::golden` replays ≈393k cases recorded from the real client (format:
crates/client/golden/INTERACT_GOLDEN.md). `GOLDEN_ONLY=ClassA,ClassB` runs only the cases whose
target block / held item / placed block is one of those (concrete) classes; `GOLDEN_SHOW=n` prints
n failing cases in full (setup, both packet streams, results, differing blocks); `GOLDEN_SIGS=n`
groups failures by signature. A batch is accepted when its classes' cases pass (or every remaining
failure is explained by another class not in the batch) and the full run reports 0 regressions.
