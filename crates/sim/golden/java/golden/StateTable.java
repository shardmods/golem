package golden;

import it.unimi.dsi.fastutil.doubles.DoubleList;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.tags.BlockTags;
import net.minecraft.tags.FluidTags;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.BubbleColumnBlock;
import net.minecraft.world.level.block.FenceGateBlock;
import net.minecraft.world.level.block.IceBlock;
import net.minecraft.world.level.block.LadderBlock;
import net.minecraft.world.level.block.ScaffoldingBlock;
import net.minecraft.world.level.block.TrapDoorBlock;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.DiscreteVoxelShape;
import net.minecraft.world.phys.shapes.VoxelShape;

/**
 * Per-state data the Rust sim needs (golem-sim's BlockProps + collision AABBs), computed from the
 * real game objects. This is also the reference for how an extractor should fill BlockProps.
 */
public final class StateTable {
   private final IdentityHashMap<BlockState, Integer> index = new IdentityHashMap<>();
   private final List<BlockState> states = new ArrayList<>();

   public int id(final BlockState s) {
      Integer i = this.index.get(s);
      if (i == null) {
         i = this.states.size() + 1; // 0 is air
         this.index.put(s, i);
         this.states.add(s);
      }
      return i;
   }

   static final int AIR = 1, CLIMBABLE = 1 << 1, FENCES = 1 << 2, WALLS = 1 << 3, FENCE_GATE = 1 << 4, SUPPRESSES_BOUNCE = 1 << 5, CAN_GLIDE_THROUGH = 1 << 6,
      FALL_DAMAGE_RESETTING = 1 << 7, SUFFOCATING = 1 << 8, BLOCKS_MOTION = 1 << 9, COLLISION_SHAPE_FULL_BLOCK = 1 << 10, LARGE_COLLISION_SHAPE = 1 << 11,
      ICE = 1 << 12, SCAFFOLDING = 1 << 13, POWDER_SNOW = 1 << 14, BUBBLE_COLUMN = 1 << 15, BLOCKS_FLUID_FLOW = 1 << 16;

   /** BlockState.blocksMotion() (removed in 26.3, where FlowingFluid.getFlow uses a tag instead). */
   static boolean blocksMotion(final BlockState s) {
      try {
         return (Boolean)BlockBehaviour.BlockStateBase.class.getMethod("blocksMotion").invoke(s);
      } catch (NoSuchMethodException e) {
         return false;
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** Block.getBounceRestitution() (26.2+), else 0. */
   static float bounceRestitution(final Block b) {
      try {
         return (Float)Block.class.getMethod("getBounceRestitution").invoke(b);
      } catch (NoSuchMethodException e) {
         return 0.0F;
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** state.is(BlockTags.<name>) where the tag constant exists in this version. */
   @SuppressWarnings("unchecked")
   static boolean isTag(final BlockState s, final String name) {
      try {
         return s.is((net.minecraft.tags.TagKey<Block>)BlockTags.class.getField(name).get(null));
      } catch (NoSuchFieldException e) {
         return false;
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** toAabbs() of the shape with any OffsetDoubleList layers (state offset) stripped. */
   static List<AABB> baseAabbs(final VoxelShape shape) throws Exception {
      Field shapeField = VoxelShape.class.getDeclaredField("shape");
      shapeField.setAccessible(true);
      DiscreteVoxelShape d = (DiscreteVoxelShape)shapeField.get(shape);
      DoubleList[] coords = new DoubleList[3];
      for (Direction.Axis ax : Direction.Axis.values()) {
         DoubleList c = shape.getCoords(ax);
         while (c.getClass().getSimpleName().equals("OffsetDoubleList")) {
            Field f = c.getClass().getDeclaredField("delegate");
            f.setAccessible(true);
            c = (DoubleList)f.get(c);
         }
         coords[ax.ordinal()] = c;
      }
      List<AABB> out = new ArrayList<>();
      d.forAllBoxes((x1, y1, z1, x2, y2, z2) -> out.add(new AABB(coords[0].getDouble(x1), coords[1].getDouble(y1), coords[2].getDouble(z1), coords[0].getDouble(x2), coords[1].getDouble(y2), coords[2].getDouble(z2))), true);
      return out;
   }

   static void dumpState(final Out o, final BlockState s) throws Exception {
      Block b = s.getBlock();
      BlockPos zero = BlockPos.ZERO;
      EmptyBlockGetter g = EmptyBlockGetter.INSTANCE;
      o.f32(b.getFriction());
      o.f32(b.getSpeedFactor());
      o.f32(b.getJumpFactor());
      o.f32(bounceRestitution(b));
      int flags = 0;
      if (s.isAir()) flags |= AIR;
      if (s.is(BlockTags.CLIMBABLE)) flags |= CLIMBABLE;
      if (s.is(BlockTags.FENCES)) flags |= FENCES;
      if (s.is(BlockTags.WALLS)) flags |= WALLS;
      if (b instanceof FenceGateBlock) flags |= FENCE_GATE;
      if (isTag(s, "SUPPRESSES_BOUNCE")) flags |= SUPPRESSES_BOUNCE;
      if (isTag(s, "CAN_GLIDE_THROUGH")) flags |= CAN_GLIDE_THROUGH;
      if (s.is(BlockTags.FALL_DAMAGE_RESETTING)) flags |= FALL_DAMAGE_RESETTING;
      if (s.isSuffocating(g, zero)) flags |= SUFFOCATING;
      if (blocksMotion(s)) flags |= BLOCKS_MOTION;
      if (s.isCollisionShapeFullBlock(g, zero)) flags |= COLLISION_SHAPE_FULL_BLOCK;
      if (s.hasLargeCollisionShape()) flags |= LARGE_COLLISION_SHAPE;
      if (b instanceof IceBlock) flags |= ICE;
      if (s.is(Blocks.SCAFFOLDING)) flags |= SCAFFOLDING;
      if (s.is(Blocks.POWDER_SNOW)) flags |= POWDER_SNOW;
      if (s.is(Blocks.BUBBLE_COLUMN)) flags |= BUBBLE_COLUMN;
      if (isTag(s, "BLOCKS_FLUID_FLOW")) flags |= BLOCKS_FLUID_FLOW;
      o.i32(flags);
      int kind = 0, ka = 0, kb = 0;
      if (s.is(Blocks.COBWEB)) {
         kind = 1;
      } else if (s.is(Blocks.SWEET_BERRY_BUSH)) {
         kind = 2;
      } else if (s.is(Blocks.POWDER_SNOW)) {
         kind = 3;
      } else if (s.is(Blocks.HONEY_BLOCK)) {
         kind = 4;
      } else if (s.is(Blocks.SLIME_BLOCK)) {
         kind = 5;
      } else if (s.is(Blocks.BUBBLE_COLUMN)) {
         kind = 6;
         ka = s.getValue(BubbleColumnBlock.DRAG_DOWN) ? 1 : 0;
      } else if (s.is(Blocks.SCAFFOLDING)) {
         kind = 7;
         ka = s.getValue(ScaffoldingBlock.DISTANCE);
         kb = s.getValue(ScaffoldingBlock.BOTTOM) ? 1 : 0;
      } else if (s.is(Blocks.LADDER)) {
         kind = 8;
         ka = s.getValue(LadderBlock.FACING).ordinal();
      } else if (b instanceof TrapDoorBlock) {
         kind = 9;
         ka = s.getValue(TrapDoorBlock.OPEN) ? 1 : 0;
         kb = s.getValue(TrapDoorBlock.FACING).ordinal();
      } else if (s.is(Blocks.WATER)) {
         kind = 10;
      } else if (s.is(Blocks.END_PORTAL) || s.is(Blocks.END_GATEWAY)) {
         kind = 11;
      } else if (s.is(Blocks.MOVING_PISTON)) {
         kind = 12;
      } else if (b instanceof net.minecraft.world.level.block.BedBlock) {
         kind = 13;
      }
      o.u8(kind);
      o.u8(ka);
      o.u8(kb);
      FluidState f = s.getFluidState();
      o.u8(f.isEmpty() ? 0 : f.is(FluidTags.WATER) ? 1 : f.is(FluidTags.LAVA) ? 2 : 3);
      o.u8(f.isEmpty() ? 0 : f.getAmount());
      o.bool(!f.isEmpty() && f.hasProperty(net.minecraft.world.level.material.FlowingFluid.FALLING) && f.getValue(net.minecraft.world.level.material.FlowingFluid.FALLING));
      int sturdy = 0;
      for (Direction d : Direction.values()) {
         if (s.isFaceSturdy(g, zero, d)) {
            sturdy |= 1 << d.ordinal();
         }
      }
      o.u8(sturdy);
      int offsetType = 0;
      float maxH = 0.0F, maxV = 0.0F;
      if (s.hasOffsetFunction()) {
         Method mh = BlockBehaviour.class.getDeclaredMethod("getMaxHorizontalOffset");
         mh.setAccessible(true);
         Method mv = BlockBehaviour.class.getDeclaredMethod("getMaxVerticalOffset");
         mv.setAccessible(true);
         maxH = (Float)mh.invoke(b);
         maxV = (Float)mv.invoke(b);
         boolean anyY = false;
         for (int i = 0; i < 64 && !anyY; i++) {
            Vec3 off = s.getOffset(new BlockPos(i * 7, 0, i * 13 + 1));
            anyY = off.y != 0.0;
         }
         offsetType = anyY ? 2 : 1;
      }
      o.u8(offsetType);
      o.f32(maxH);
      o.f32(maxV);
      VoxelShape shape = s.getCollisionShape(g, zero, CollisionContext.empty());
      List<AABB> boxes = s.hasOffsetFunction() ? baseAabbs(shape) : shape.toAabbs();
      o.i32(boxes.size());
      for (AABB bx : boxes) {
         o.f64(bx.minX);
         o.f64(bx.minY);
         o.f64(bx.minZ);
         o.f64(bx.maxX);
         o.f64(bx.maxY);
         o.f64(bx.maxZ);
      }
   }

   public void dump(final Out o) throws Exception {
      o.i32(this.states.size());
      for (BlockState s : this.states) {
         dumpState(o, s);
      }
   }
}
