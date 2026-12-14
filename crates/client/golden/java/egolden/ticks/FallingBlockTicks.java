package egolden.ticks;

import golden.Rig;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.FallingBlockEntity;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;

/** FallingBlockEntity: gravity, move, block effects and air drag on the client. */
public final class FallingBlockTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // dropped onto a stone floor
      c.begin("floor", 30);
      c.fill(-2, 63, -2, 2, 63, 2, Blocks.STONE.defaultBlockState());
      c.spawn(0, sand(c, 0.5, 70.0, 0.5, Vec3.ZERO), Block.getId(Blocks.SAND.defaultBlockState()));
      c.run();
      // onto slime (26.3 bounces on the client)
      c.begin("slime", 40);
      c.block(0, 63, 0, Blocks.SLIME_BLOCK.defaultBlockState());
      c.spawn(0, sand(c, 0.5, 70.0, 0.5, Vec3.ZERO), Block.getId(Blocks.SAND.defaultBlockState()));
      c.run();
      // sideways into a wall, then a server position update mid-flight
      c.begin("wall", 30);
      c.fill(-2, 63, -2, 4, 63, 2, Blocks.STONE.defaultBlockState());
      c.fill(3, 64, -2, 3, 70, 2, Blocks.STONE.defaultBlockState());
      Entity e = sand(c, 0.5, 66.0, 0.5, new Vec3(0.3, 0.2, 0.0));
      c.spawn(0, e, Block.getId(Blocks.GRAVEL.defaultBlockState()));
      c.frame(10, new net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket(e.getId(), new Vec3(-0.2, 0.3, 0.1)));
      c.run();
      // through a cobweb, into powder snow sideways
      c.begin("web-snow", 40);
      c.fill(-4, 63, -2, 2, 63, 2, Blocks.STONE.defaultBlockState());
      c.block(0, 66, 0, Blocks.COBWEB.defaultBlockState());
      c.block(-3, 64, 1, Blocks.POWDER_SNOW.defaultBlockState());
      c.spawn(0, sand(c, 0.5, 70.0, 0.5, Vec3.ZERO), Block.getId(Blocks.SAND.defaultBlockState()));
      c.spawn(0, sand(c, -0.5, 64.0, 1.5, new Vec3(-0.5, 0.0, 0.0)), Block.getId(Blocks.SAND.defaultBlockState()));
      c.run();
      // landed, then the block under it is removed (Cases.blockAt) and it falls on
      c.begin("floor-removed", 40);
      c.fill(-2, 60, -2, 2, 60, 2, Blocks.STONE.defaultBlockState());
      c.block(0, 63, 0, Blocks.STONE.defaultBlockState());
      c.spawn(0, sand(c, 0.5, 66.0, 0.5, Vec3.ZERO), Block.getId(Blocks.SAND.defaultBlockState()));
      c.blockAt(20, 0, 63, 0, Blocks.AIR.defaultBlockState());
      c.run();
      // an air block state discards itself on its first tick
      c.begin("air", 3);
      c.spawn(0, sand(c, 0.5, 70.0, 0.5, Vec3.ZERO), 0);
      c.run();
   }

   static Entity sand(final Cases c, final double x, final double y, final double z, final Vec3 delta) throws Exception {
      Entity e = c.create("FALLING_BLOCK");
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(delta);
      return e;
   }
}
