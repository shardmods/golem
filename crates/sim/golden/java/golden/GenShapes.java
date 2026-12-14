package golden;

import it.unimi.dsi.fastutil.doubles.DoubleList;
import java.lang.reflect.Field;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Random;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.border.WorldBorder;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.BooleanOp;
import net.minecraft.world.phys.shapes.CubeVoxelShape;
import net.minecraft.world.phys.shapes.DiscreteVoxelShape;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.VoxelShape;

/**
 * Golden vectors for the VoxelShape port: every distinct collision/outline shape of every block
 * state (its toAabbs() list plus the real grid structure), and randomized collide / joinIsNotEmpty /
 * clip results computed by the real game code.
 */
public final class GenShapes {
   static Field SHAPE;
   static Random rnd = new Random(0x5AA9E5L);

   static DiscreteVoxelShape disc(final VoxelShape s) throws Exception {
      return (DiscreteVoxelShape)SHAPE.get(s);
   }

   /** The reconstruction golem-math performs: optimize()-style fold over the box list. */
   static VoxelShape rebuild(final List<AABB> boxes) {
      VoxelShape r = Shapes.empty();
      for (AABB b : boxes) {
         r = Shapes.joinUnoptimized(r, Shapes.create(b), BooleanOp.OR);
      }
      return r;
   }

   static boolean sameStructure(final VoxelShape a, final VoxelShape b) throws Exception {
      if (a instanceof CubeVoxelShape != b instanceof CubeVoxelShape) {
         return false;
      }
      DiscreteVoxelShape da = disc(a), db = disc(b);
      for (Direction.Axis ax : Direction.Axis.values()) {
         if (da.getSize(ax) != db.getSize(ax)) {
            return false;
         }
         DoubleList ca = a.getCoords(ax), cb = b.getCoords(ax);
         if (ca.size() != cb.size()) {
            return false;
         }
         for (int i = 0; i < ca.size(); i++) {
            if (Double.doubleToRawLongBits(ca.getDouble(i)) != Double.doubleToRawLongBits(cb.getDouble(i))) {
               return false;
            }
         }
         if (da.firstFull(ax) != db.firstFull(ax) || da.lastFull(ax) != db.lastFull(ax)) {
            return false;
         }
      }
      for (int x = 0; x < da.getXSize(); x++) {
         for (int y = 0; y < da.getYSize(); y++) {
            for (int z = 0; z < da.getZSize(); z++) {
               if (da.isFull(x, y, z) != db.isFull(x, y, z)) {
                  return false;
               }
            }
         }
      }
      return true;
   }

   static void dumpStructure(final Out o, final VoxelShape s) throws Exception {
      DiscreteVoxelShape d = disc(s);
      o.bool(s == Shapes.block());
      o.bool(s instanceof CubeVoxelShape);
      o.i32(d.getXSize());
      o.i32(d.getYSize());
      o.i32(d.getZSize());
      for (Direction.Axis ax : Direction.Axis.values()) {
         DoubleList c = s.getCoords(ax);
         o.i32(c.size());
         for (int i = 0; i < c.size(); i++) {
            o.f64(c.getDouble(i));
         }
      }
      for (int x = 0; x < d.getXSize(); x++) {
         for (int y = 0; y < d.getYSize(); y++) {
            for (int z = 0; z < d.getZSize(); z++) {
               o.bool(d.isFull(x, y, z));
            }
         }
      }
   }

   static void box(final Out o, final AABB b) {
      o.f64(b.minX);
      o.f64(b.minY);
      o.f64(b.minZ);
      o.f64(b.maxX);
      o.f64(b.maxY);
      o.f64(b.maxZ);
   }

   static final double[] NUDGE = {0.0, 0.0, 1.0E-7, -1.0E-7, 1.0E-8, -1.0E-8, 5.0E-8, -5.0E-8, 2.0E-7, -2.0E-7, 1.0E-5, -1.0E-5, 1.1E-7, 0.9E-7};

   /** A coordinate near the shape: uniformly random, or snapped to a grid line (+ nudge). */
   static double near(final VoxelShape s, final Direction.Axis ax, final int origin) {
      if (rnd.nextInt(3) == 0) {
         DoubleList c = s.getCoords(ax);
         double v = c.getDouble(rnd.nextInt(c.size())) + origin + NUDGE[rnd.nextInt(NUDGE.length)];
         if (rnd.nextInt(8) == 0) {
            v = rnd.nextBoolean() ? Math.nextUp(v) : Math.nextDown(v);
         }
         return v;
      }
      return origin + rnd.nextDouble() * 3.0 - 1.0;
   }

   static AABB nearBox(final VoxelShape s, final BlockPos pos) {
      double[] lo = new double[3], hi = new double[3];
      Direction.Axis[] axes = Direction.Axis.values();
      double[] sizes = rnd.nextInt(3) == 0 ? new double[]{0.6F, 1.8F, 0.6F} : new double[]{rnd.nextDouble() * 1.5 + 0.01, rnd.nextDouble() * 2.0 + 0.01, rnd.nextDouble() * 1.5 + 0.01};
      for (int i = 0; i < 3; i++) {
         int origin = axes[i].choose(pos.getX(), pos.getY(), pos.getZ());
         double a = near(s, axes[i], origin);
         if (rnd.nextBoolean()) {
            lo[i] = a;
            hi[i] = rnd.nextInt(6) == 0 ? near(s, axes[i], origin) : a + sizes[i];
         } else {
            hi[i] = a;
            lo[i] = a - sizes[i];
         }
      }
      return new AABB(lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]);
   }

   static BlockPos rpos() {
      switch (rnd.nextInt(4)) {
         case 0:
            return BlockPos.ZERO;
         case 1:
            return new BlockPos(rnd.nextInt(33) - 16, rnd.nextInt(33) - 16, rnd.nextInt(33) - 16);
         case 2:
            return new BlockPos(rnd.nextInt(60000) - 30000, rnd.nextInt(380) - 64, rnd.nextInt(60000) - 30000);
         default:
            return new BlockPos(rnd.nextInt(59999000) - 29999500, rnd.nextInt(380) - 64, rnd.nextInt(59999000) - 29999500);
      }
   }

   public static void main(final String[] args) throws Exception {
      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();
      SHAPE = VoxelShape.class.getDeclaredField("shape");
      SHAPE.setAccessible(true);
      Path dir = Path.of(args[1]);

      IdentityHashMap<VoxelShape, Integer> seen = new IdentityHashMap<>();
      java.util.HashMap<String, VoxelShape> byBoxes = new java.util.HashMap<>();
      List<VoxelShape> shapes = new ArrayList<>();
      List<VoxelShape> overrides = new ArrayList<>();
      java.util.TreeSet<String> offsetBlocks = new java.util.TreeSet<>();
      int states = 0, identityDistinct = 0, mismatch = 0, blockIdentityOdd = 0, offsetStates = 0, ambiguous = 0;
      StringBuilder report = new StringBuilder();
      for (BlockState state : Block.BLOCK_STATE_REGISTRY) {
         states++;
         if (state.hasOffsetFunction()) {
            offsetStates++;
            offsetBlocks.add(BuiltInRegistries.BLOCK.getKey(state.getBlock()).getPath());
         }
         for (int k = 0; k < 2; k++) {
            VoxelShape s;
            try {
               s = k == 0 ? state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO) : state.getShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
            } catch (Throwable t) {
               report.append("THROW ").append(k).append(' ').append(state).append(' ').append(t).append('\n');
               continue;
            }
            if (seen.putIfAbsent(s, 0) != null) {
               continue;
            }
            identityDistinct++;
            List<AABB> boxes = s.toAabbs();
            boolean unitCube = boxes.size() == 1 && boxes.get(0).equals(new AABB(0, 0, 0, 1, 1, 1));
            if (unitCube != (s == Shapes.block())) {
               blockIdentityOdd++;
               report.append("BLOCK-IDENTITY ").append(state).append(" kind=").append(k).append('\n');
            }
            if (state.hasOffsetFunction()) {
               continue;
            }
            StringBuilder key = new StringBuilder();
            for (AABB b : boxes) {
               for (double v : new double[]{b.minX, b.minY, b.minZ, b.maxX, b.maxY, b.maxZ}) {
                  key.append(Long.toHexString(Double.doubleToRawLongBits(v))).append(',');
               }
            }
            VoxelShape prev = byBoxes.putIfAbsent(key.toString(), s);
            if (prev != null) {
               if (!sameStructure(prev, s)) {
                  ambiguous++;
                  report.append("AMBIGUOUS (same toAabbs, different grid) ").append(state).append(" kind=").append(k).append('\n');
               }
               continue;
            }
            shapes.add(s);
            if (!sameStructure(s, rebuild(boxes))) {
               mismatch++;
               overrides.add(s);
               report.append("NON-CANONICAL (needs override) ").append(state).append(" kind=").append(k).append(" boxes=").append(boxes).append('\n');
            }
         }
      }

      String summary = "states=" + states + " identityDistinctShapes=" + identityDistinct + " distinctByBoxes=" + shapes.size() + " nonCanonical=" + mismatch
         + " ambiguous=" + ambiguous + " blockIdentityOdd=" + blockIdentityOdd + " offsetStates=" + offsetStates;
      System.out.println("GenShapes: " + summary);
      java.nio.file.Files.createDirectories(dir);
      java.nio.file.Files.writeString(dir.resolve("shapes_report.txt"), summary + "\noffsetBlocks=" + offsetBlocks + "\n" + report);
      // Shapes whose vanilla grid is not what the optimize()-style rebuild produces: golem-math embeds these.
      try (Out o = new Out(Path.of(args[0]).resolve("shape_overrides_" + System.getProperty("golden.ver") + ".bin"))) {
         o.i32(overrides.size());
         for (VoxelShape s : overrides) {
            List<AABB> boxes = s.toAabbs();
            o.i32(boxes.size());
            for (AABB b : boxes) {
               box(o, b);
            }
            dumpStructure(o, s);
         }
      }

      try (Out o = new Out(dir.resolve("shapes.bin"))) {
         o.i32(shapes.size());
         for (VoxelShape s : shapes) {
            List<AABB> boxes = s.toAabbs();
            o.i32(boxes.size());
            for (AABB b : boxes) {
               box(o, b);
            }
            dumpStructure(o, s);
         }

         // collide
         int nCollide = Integer.getInteger("golden.scale", 100) * 120;
         o.i32(nCollide);
         for (int i = 0; i < nCollide; i++) {
            int idx;
            VoxelShape s;
            do {
               idx = rnd.nextInt(shapes.size());
               s = shapes.get(idx);
            } while (s.isEmpty());
            boolean moved = rnd.nextInt(5) != 0;
            BlockPos pos = moved ? rpos() : BlockPos.ZERO;
            VoxelShape m = moved ? s.move(pos) : s;
            AABB b = nearBox(s, pos);
            Direction.Axis ax = Direction.Axis.values()[rnd.nextInt(3)];
            double dist;
            switch (rnd.nextInt(6)) {
               case 0:
                  dist = (rnd.nextDouble() - 0.5) * 2.0E-7;
                  break;
               case 1:
                  dist = (rnd.nextDouble() - 0.5) * 0.2;
                  break;
               case 2:
                  dist = rnd.nextBoolean() ? -0.0784000015258789 : 0.41999998688697815;
                  break;
               default:
                  dist = (rnd.nextDouble() - 0.5) * 4.0;
            }
            o.i32(idx);
            o.i32(pos.getX());
            o.i32(pos.getY());
            o.i32(pos.getZ());
            o.bool(moved);
            box(o, b);
            o.i32(ax.ordinal());
            o.f64(dist);
            o.f64(m.collide(ax, b, dist));
         }

         // joinIsNotEmpty(shape.move(pos), Shapes.create(box), AND)  (BlockCollisions)
         int nJoin = Integer.getInteger("golden.scale", 100) * 80;
         o.i32(nJoin);
         for (int i = 0; i < nJoin; i++) {
            int idx;
            VoxelShape s;
            do {
               idx = rnd.nextInt(shapes.size());
               s = shapes.get(idx);
            } while (s.isEmpty());
            boolean moved = rnd.nextInt(8) != 0;
            BlockPos pos = moved ? rpos() : BlockPos.ZERO;
            VoxelShape m = moved ? s.move(pos) : s;
            AABB b = nearBox(s, pos);
            if (!moved && rnd.nextBoolean()) {
               // cube-representable entity boxes exercise the DiscreteCubeMerger path
               int x0 = rnd.nextInt(8), y0 = rnd.nextInt(8), z0 = rnd.nextInt(8);
               b = new AABB(x0 / 8.0, y0 / 8.0, z0 / 8.0, (x0 + 1 + rnd.nextInt(8 - x0)) / 8.0, (y0 + 1 + rnd.nextInt(8 - y0)) / 8.0, (z0 + 1 + rnd.nextInt(8 - z0)) / 8.0);
            }
            o.i32(idx);
            o.i32(pos.getX());
            o.i32(pos.getY());
            o.i32(pos.getZ());
            o.bool(moved);
            box(o, b);
            o.bool(Shapes.joinIsNotEmpty(m, Shapes.create(b), BooleanOp.AND));
         }

         // clip
         int nClip = Integer.getInteger("golden.scale", 100) * 60;
         o.i32(nClip);
         for (int i = 0; i < nClip; i++) {
            int idx;
            VoxelShape s;
            do {
               idx = rnd.nextInt(shapes.size());
               s = shapes.get(idx);
            } while (s.isEmpty());
            BlockPos pos = rpos();
            Vec3 from = new Vec3(pos.getX() + rnd.nextDouble() * 4.0 - 1.5, pos.getY() + rnd.nextDouble() * 4.0 - 1.5, pos.getZ() + rnd.nextDouble() * 4.0 - 1.5);
            Vec3 to = rnd.nextInt(3) == 0
               ? new Vec3(pos.getX() + rnd.nextDouble() * 4.0 - 1.5, pos.getY() + rnd.nextDouble() * 4.0 - 1.5, pos.getZ() + rnd.nextDouble() * 4.0 - 1.5)
               : new Vec3(pos.getX() + rnd.nextDouble(), pos.getY() + rnd.nextDouble(), pos.getZ() + rnd.nextDouble());
            if (rnd.nextInt(10) == 0) {
               from = new Vec3(pos.getX() + rnd.nextDouble(), pos.getY() + rnd.nextDouble(), pos.getZ() + rnd.nextDouble());
            }
            BlockHitResult hit = s.clip(from, to, pos);
            o.i32(idx);
            o.i32(pos.getX());
            o.i32(pos.getY());
            o.i32(pos.getZ());
            o.f64(from.x);
            o.f64(from.y);
            o.f64(from.z);
            o.f64(to.x);
            o.f64(to.y);
            o.f64(to.z);
            o.bool(hit != null);
            if (hit != null) {
               o.f64(hit.getLocation().x);
               o.f64(hit.getLocation().y);
               o.f64(hit.getLocation().z);
               o.i32(hit.getDirection().ordinal());
               o.bool(hit.isInside());
            }
         }

         // world border collision shapes
         double[][] borders = {{0.0, 0.0, 5.9999968E7}, {0.5, -0.5, 100.0}, {1000.25, -333.75, 33.3}, {8.0, 8.0, 1.0}};
         o.i32(borders.length);
         for (double[] bd : borders) {
            WorldBorder wb = new WorldBorder();
            wb.setCenter(bd[0], bd[1]);
            wb.setSize(bd[2]);
            o.f64(wb.getMinX());
            o.f64(wb.getMinZ());
            o.f64(wb.getMaxX());
            o.f64(wb.getMaxZ());
            VoxelShape s = wb.getCollisionShape();
            dumpStructure(o, s);
            // a few collides against it
            for (int i = 0; i < 200; i++) {
               double x = rnd.nextBoolean() ? wb.getMinX() + rnd.nextDouble() * 2.0 : wb.getMaxX() - rnd.nextDouble() * 2.0;
               double z = rnd.nextBoolean() ? wb.getMinZ() + rnd.nextDouble() * 2.0 : wb.getMaxZ() - rnd.nextDouble() * 2.0;
               AABB b = new AABB(x - 0.3, 64.0, z - 0.3, x + 0.3, 65.8, z + 0.3);
               Direction.Axis ax = rnd.nextBoolean() ? Direction.Axis.X : Direction.Axis.Z;
               double dist = (rnd.nextDouble() - 0.5) * 3.0;
               box(o, b);
               o.i32(ax.ordinal());
               o.f64(dist);
               o.f64(s.collide(ax, b, dist));
            }
         }
      }
   }
}
