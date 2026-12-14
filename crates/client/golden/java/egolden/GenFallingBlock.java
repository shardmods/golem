package egolden;

import golden.Rig;
import java.io.PrintWriter;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.item.FallingBlockEntity;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;

/**
 * Falling sand as the real client ticks it (ClientLevel.tickEntities -> FallingBlockEntity.tick:
 * gravity, move, applyEffectsFromBlocks, air drag; not authoritative): five entities over a
 * stone floor at y 63, each in its own column:
 *
 *   floor  x 0   dropped from y 70
 *   slime  x 3   slime block at (3, 63, 0)
 *   web    x 6   cobweb at (6, 66, 0)
 *   wall   x 9   from y 66 with delta (0.3, 0.2, 0) toward a stone wall at x 11 (y 64..70)
 *   snow   x 13  powder snow at (13, 64, 0)
 *   snowwall      from (-1.5, 64, 1.5) with delta (-0.5, 0, 0) along the floor into powder snow at
 *                 (-4, 64, 1) (solid to a falling block from the side, unlike to a walker)
 *
 *   heavy crates/client/golden/run.sh <ver> GenFallingBlock   (GOLDEN_OUT=crates/client/data/falling_block_<ver>.txt)
 *
 * Lines: "bounce <slime getBounceRestitution bits|->", then per tick and entity
 * "<tick> <name> x y z dx dy dz onGround" (doubles as raw bits).
 */
public final class GenFallingBlock {
   public static void main(final String[] args) throws Exception {
      Rig rig = new Rig();
      rig.loadChunks(-16, -16, 16, 16);
      // ClientLevel.onChunkLoaded -> entityStorage.startTicking: entities in these chunks tick
      for (int cx = -1; cx <= 1; cx++) {
         for (int cz = -1; cz <= 1; cz++) {
            rig.level.onChunkLoaded(new ChunkPos(cx, cz));
         }
      }
      for (int x = -6; x <= 15; x++) {
         for (int z = -2; z <= 2; z++) {
            rig.setBlock(x, 63, z, Blocks.STONE.defaultBlockState());
         }
      }
      rig.setBlock(3, 63, 0, Blocks.SLIME_BLOCK.defaultBlockState());
      rig.setBlock(6, 66, 0, Blocks.COBWEB.defaultBlockState());
      for (int y = 64; y <= 70; y++) {
         for (int z = -2; z <= 2; z++) {
            rig.setBlock(11, y, z, Blocks.STONE.defaultBlockState());
         }
      }
      rig.setBlock(13, 64, 0, Blocks.POWDER_SNOW.defaultBlockState());
      rig.setBlock(-4, 64, 1, Blocks.POWDER_SNOW.defaultBlockState());
      String[] names = {"floor", "slime", "web", "wall", "snow", "snowwall"};
      double[][] start = {{0.5, 70.0, 0.5}, {3.5, 70.0, 0.5}, {6.5, 70.0, 0.5}, {9.5, 66.0, 0.5}, {13.5, 70.0, 0.5}, {-1.5, 64.0, 1.5}};
      Entity[] es = new Entity[names.length];
      for (int i = 0; i < names.length; i++) {
         Entity e = GenRideCheck.entityType("FALLING_BLOCK").create(rig.level, EntitySpawnReason.LOAD);
         e.setId(1000 + i);
         Rig.set(e, FallingBlockEntity.class, "blockState", Blocks.SAND.defaultBlockState());
         e.snapTo(start[i][0], start[i][1], start[i][2], 0.0F, 0.0F);
         if (names[i].equals("wall")) {
            e.setDeltaMovement(new Vec3(0.3, 0.2, 0.0));
         }
         if (names[i].equals("snowwall")) {
            e.setDeltaMovement(new Vec3(-0.5, 0.0, 0.0));
         }
         rig.level.addEntity(e);
         es[i] = e;
      }
      try (PrintWriter out = new PrintWriter(args[0])) {
         String bounce = "-";
         try {
            float b = (Float)Block.class.getMethod("getBounceRestitution").invoke(Blocks.SLIME_BLOCK);
            bounce = String.format("%08x", Float.floatToRawIntBits(b));
         } catch (NoSuchMethodException e) {
         }
         out.println("bounce " + bounce);
         for (int t = 0; t < 40; t++) {
            rig.level.tickEntities();
            for (int i = 0; i < es.length; i++) {
               Entity e = es[i];
               Vec3 d = e.getDeltaMovement();
               out.printf("%d %s %016x %016x %016x %016x %016x %016x %b%n", t, names[i],
                  Double.doubleToRawLongBits(e.getX()), Double.doubleToRawLongBits(e.getY()), Double.doubleToRawLongBits(e.getZ()),
                  Double.doubleToRawLongBits(d.x), Double.doubleToRawLongBits(d.y), Double.doubleToRawLongBits(d.z), e.onGround());
            }
         }
      }
   }
}
