package egolden.ticks;

import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.PrimedTnt;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * PrimedTnt on the client: gravity, move, block effects, air drag, the ground bounce, the fuse
 * counting down in the synched data, discarded when it runs out.
 */
public final class PrimedTntTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // primed with the usual hop and a sideways kick; lands, bounces, slides; the fuse runs out
      c.begin("hop", 45);
      c.fill(-4, 63, -4, 4, 63, 4, Blocks.STONE.defaultBlockState());
      c.spawn(0, tnt(c, 0.5, 64.0, 0.5, new Vec3(-0.02 * Math.sin(1.0), 0.2, -0.02 * Math.cos(1.0)), 40), 0);
      c.spawn(0, tnt(c, 2.5, 64.0, 0.5, new Vec3(0.25, 0.3, 0.1), 80), 0);
      c.run();
      // on ice and on slime, then the server resets the fuse mid-way
      c.begin("ice-slime", 40);
      c.fill(-4, 63, -4, 4, 63, -1, Blocks.ICE.defaultBlockState());
      c.fill(-4, 63, 1, 4, 63, 4, Blocks.SLIME_BLOCK.defaultBlockState());
      Entity a = tnt(c, -3.5, 64.0, -2.5, new Vec3(0.4, 0.0, 0.0), 80);
      c.spawn(0, a, 0);
      c.spawn(0, tnt(c, 0.5, 68.0, 2.5, Vec3.ZERO, 80), 0);
      ((PrimedTnt)a).setFuse(12);
      c.frame(20, new net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket(a.getId(), a.getEntityData().packDirty()));
      c.run();
      // in a water current
      c.begin("water", 40);
      c.fill(-4, 60, -4, 6, 60, 4, Blocks.STONE.defaultBlockState());
      c.block(0, 61, 0, Blocks.WATER.defaultBlockState());
      for (int x = 1; x <= 6; x++) {
         c.block(x, 61, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, x)));
      }
      c.spawn(0, tnt(c, 1.5, 61.2, 0.5, Vec3.ZERO, 80), 0);
      c.run();
   }

   static Entity tnt(final Cases c, final double x, final double y, final double z, final Vec3 delta, final int fuse) throws Exception {
      PrimedTnt e = (PrimedTnt)c.create("TNT");
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(delta);
      e.setFuse(fuse);
      return e;
   }
}
