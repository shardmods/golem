package egolden.ticks;

import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * ItemEntity on the client: Entity.baseTick (fluid pushing), gravity or fluid drag, move (or the
 * resting branch: applyEffectsFromBlocksForLastMovements every 3 of 4 ticks), ground friction,
 * the ground bounce, and updateFluidInteraction again at the end.
 */
public final class ItemEntityTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // dropped with a sideways push: falls, bounces, slides to rest on stone, then rests
      c.begin("drop", 60);
      c.fill(-3, 63, -3, 6, 63, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, item(c, 0.5, 66.0, 0.5, new Vec3(0.12, 0.2, 0.05)), 0);
      c.spawn(0, item(c, 2.5, 64.0, 0.5, Vec3.ZERO), 0);
      c.run();
      // sliding on ice and on soul sand (block friction, speed factor)
      c.begin("ice-soulsand", 50);
      c.fill(-3, 63, -3, 6, 63, -1, Blocks.ICE.defaultBlockState());
      c.fill(-3, 63, 1, 6, 63, 3, Blocks.SOUL_SAND.defaultBlockState());
      c.spawn(0, item(c, -2.5, 64.0, -1.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.spawn(0, item(c, -2.5, 63.875, 2.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.run();
      // into still water (floats up), and into a current (flowing water pushes it twice a tick)
      c.begin("water", 60);
      c.fill(-3, 60, -3, 6, 60, 3, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 0, 62, 3, Blocks.WATER.defaultBlockState());
      c.block(2, 61, 0, Blocks.WATER.defaultBlockState());
      for (int x = 3; x <= 6; x++) {
         c.block(x, 61, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, (x - 2) * 2)));
      }
      c.spawn(0, item(c, -1.5, 66.0, 0.5, Vec3.ZERO), 0);
      c.spawn(0, item(c, 3.5, 61.5, 0.5, Vec3.ZERO), 0);
      c.run();
      // into lava
      c.begin("lava", 30);
      c.fill(-2, 60, -2, 2, 60, 2, Blocks.STONE.defaultBlockState());
      c.fill(-1, 61, -1, 1, 61, 1, Blocks.LAVA.defaultBlockState());
      c.spawn(0, item(c, 0.5, 63.0, 0.5, new Vec3(0.0, 0.1, 0.0)), 0);
      c.run();
      // through a cobweb
      c.begin("cobweb", 40);
      c.fill(-2, 63, -2, 2, 63, 2, Blocks.STONE.defaultBlockState());
      c.block(0, 65, 0, Blocks.COBWEB.defaultBlockState());
      c.spawn(0, item(c, 0.5, 68.0, 0.5, new Vec3(0.02, 0.0, 0.0)), 0);
      c.run();
      // an item entity whose stack is empty discards itself on its first tick
      c.begin("empty", 3);
      Entity e = c.create("ITEM");
      e.snapTo(0.5, 70.0, 0.5, 0.0F, 0.0F);
      c.spawn(0, e, 0);
      c.run();
   }

   static Entity item(final Cases c, final double x, final double y, final double z, final Vec3 delta) throws Exception {
      ItemEntity e = (ItemEntity)c.create("ITEM");
      e.setItem(new ItemStack(Items.COBBLESTONE, 3));
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(delta);
      return e;
   }
}
