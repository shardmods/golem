package egolden.ticks;

import java.lang.reflect.Field;
import net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.projectile.arrow.AbstractArrow;
import net.minecraft.world.entity.projectile.arrow.ThrownTrident;
import net.minecraft.world.level.block.BubbleColumnBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * Arrows (AbstractArrow, Arrow, SpectralArrow, ThrownTrident without loyalty) on the client:
 * flight with gravity and air drag, water drag, the block check at the start of the tick, the hit
 * on a block and the stuck arrow (no motion, block effects only), a server motion mid-flight, the
 * discard below the world, AbstractArrow.lerpMotion (a server motion frees a stuck arrow), bubble
 * columns (up, down, a stuck arrow in and above one), the trident's loyalty return to an owner and
 * the stuck arrow whose block is removed mid-case. Not covered: entity hits (see golem_sim::remote::arrows).
 */
public final class ArrowTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // shot in the air: a flat shot, a lob, straight up and straight down onto the floor
      c.begin("flight", 60);
      c.fill(-3, 63, -3, 40, 63, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, arrow(c, "ARROW", 0.5, 70.0, 0.5, new Vec3(1.8, 0.2, 0.3), false), 0);
      c.spawn(0, arrow(c, "ARROW", 0.5, 70.0, -1.5, new Vec3(1.2, 1.6, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", -2.5, 70.0, 0.5, new Vec3(0.0, 2.5, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", 2.5, 70.0, 1.5, new Vec3(0.0, -2.5, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", -1.5, 66.0, -1.5, new Vec3(-1.0, 0.7, 1.1), false), 0);
      c.run();
      // into a wall: sticks, then lies in the block (the shake and the stuck state)
      c.begin("wall", 40);
      c.fill(6, 60, -10, 6, 75, 10, Blocks.STONE.defaultBlockState());
      c.fill(-3, 63, -3, 5, 63, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, arrow(c, "ARROW", 0.5, 66.5, 0.5, new Vec3(2.9, 0.05, 0.1), false), 0);
      c.spawn(0, arrow(c, "ARROW", 0.5, 70.5, -0.5, new Vec3(2.2, -0.4, 0.4), false), 0);
      c.spawn(0, arrow(c, "SPECTRAL_ARROW", 0.5, 68.0, 3.5, new Vec3(2.5, 0.2, 0.0), false), 0);
      c.run();
      // a corner: the arrow's position is exactly on a block boundary
      c.begin("boundary", 12);
      c.fill(4, 60, -2, 9, 66, 2, Blocks.STONE.defaultBlockState());
      c.spawn(0, arrow(c, "ARROW", 4.0, 63.5, 0.0, new Vec3(0.5, 0.0, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", 2.5, 63.0, 0.5, new Vec3(1.5, 0.0, 0.0), false), 0);
      c.run();
      // into water (drag 0.6 per tick, gravity), and a shot underwater
      c.begin("water", 50);
      c.fill(-4, 60, -4, 8, 60, 4, Blocks.STONE.defaultBlockState());
      c.fill(0, 61, -2, 8, 64, 2, Blocks.WATER.defaultBlockState());
      c.block(0, 61, 2, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, 3));
      c.spawn(0, arrow(c, "ARROW", 1.5, 70.0, 0.5, new Vec3(0.3, -1.0, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", -1.5, 70.0, -0.5, new Vec3(0.6, -2.0, 0.2), false), 0);
      c.spawn(0, arrow(c, "ARROW", 2.5, 62.5, -0.5, new Vec3(1.0, 0.1, 0.0), false), 0);
      c.run();
      // a trident (no loyalty) in the air, into a wall and into water (inertia 0.99)
      c.begin("trident", 50);
      c.fill(6, 60, -10, 6, 75, 10, Blocks.STONE.defaultBlockState());
      c.fill(-4, 60, 20, 4, 60, 24, Blocks.STONE.defaultBlockState());
      c.fill(-4, 61, 21, 4, 64, 23, Blocks.WATER.defaultBlockState());
      c.spawn(0, arrow(c, "TRIDENT", 0.5, 66.5, 0.5, new Vec3(2.2, 0.1, 0.0), false), 0);
      c.spawn(0, arrow(c, "TRIDENT", 0.5, 70.0, 22.5, new Vec3(0.2, -1.5, 0.1), false), 0);
      c.run();
      // stuck arrows in a block: no motion, the block effects only
      c.begin("stuck-block", 20);
      c.block(0, 64, 0, Blocks.STONE.defaultBlockState());
      c.spawn(0, arrow(c, "ARROW", 0.5, 64.3, 0.5, Vec3.ZERO, true), 0);
      c.spawn(0, arrow(c, "SPECTRAL_ARROW", 0.5, 64.8, 0.5, new Vec3(0.0, -0.3, 0.0), true), 0);
      c.run();
      // an arrow marked stuck in the air: no block, no motion, no fall on the client
      c.begin("stuck-air", 10);
      c.spawn(0, arrow(c, "ARROW", 0.5, 80.0, 0.5, new Vec3(1.0, -0.5, 0.0), true), 0);
      c.run();
      // a server motion mid-flight (the arrow keeps flying with the new motion)
      c.begin("motion", 40);
      c.fill(-3, 63, -3, 40, 63, 3, Blocks.STONE.defaultBlockState());
      Entity m = arrow(c, "ARROW", 0.5, 70.0, 0.5, new Vec3(1.5, 0.5, 0.0), false);
      c.spawn(0, m, 0);
      c.frame(10, new ClientboundSetEntityMotionPacket(m.getId(), new Vec3(-0.4, 0.8, 1.2)));
      c.run();
      // falling out of the world: discarded once below the world's bottom minus 64
      c.begin("below", 6);
      c.spawn(0, arrow(c, "ARROW", 0.5, -120.0, 0.5, new Vec3(0.0, -3.0, 0.0), false), 0);
      c.run();
      // AbstractArrow.lerpMotion: a stuck arrow in the air gets a nonzero motion and flies on; a zero
      // motion keeps it stuck
      c.begin("lerp-motion", 30);
      c.fill(-3, 63, -3, 3, 63, 3, Blocks.STONE.defaultBlockState());
      Entity freed = arrow(c, "ARROW", 10.5, 80.0, 0.5, Vec3.ZERO, true);
      Entity kept = arrow(c, "SPECTRAL_ARROW", 12.5, 80.0, 0.5, Vec3.ZERO, true);
      c.spawn(0, freed, 0);
      c.spawn(0, kept, 0);
      c.frame(3, new ClientboundSetEntityMotionPacket(freed.getId(), new Vec3(0.6, 0.2, 0.3)));
      c.frame(3, new ClientboundSetEntityMotionPacket(kept.getId(), Vec3.ZERO));
      c.run();
      // a stuck arrow in a block is freed by a server motion too (and sticks again at the next block)
      c.begin("lerp-motion-block", 20);
      c.block(0, 64, 0, Blocks.STONE.defaultBlockState());
      Entity inBlock = arrow(c, "ARROW", 0.5, 64.3, 0.5, Vec3.ZERO, true);
      c.spawn(0, inBlock, 0);
      c.frame(2, new ClientboundSetEntityMotionPacket(inBlock.getId(), new Vec3(0.0, 0.5, 0.0)));
      c.run();
      // bubble columns: one flying up through a column (up), one flying down into one (down), a
      // stuck arrow in a column's top block and a stuck one above a column (ignored in the ground), a
      // free one at rest in a down column
      c.begin("bubble", 40);
      c.fill(0, 61, 0, 0, 66, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, false));
      c.fill(3, 61, 0, 3, 66, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, true));
      c.spawn(0, arrow(c, "ARROW", 0.5, 59.5, 0.5, new Vec3(0.0, 0.4, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", 3.5, 69.5, 0.5, new Vec3(0.0, -0.3, 0.0), false), 0);
      c.spawn(0, arrow(c, "ARROW", 0.5, 66.2, 0.5, Vec3.ZERO, true), 0);
      c.spawn(0, arrow(c, "ARROW", 0.2, 67.5, 0.2, Vec3.ZERO, true), 0);
      c.spawn(0, arrow(c, "ARROW", 0.7, 67.5, 0.7, Vec3.ZERO, false), 0);
      c.spawn(0, arrow(c, "ARROW", 3.5, 66.4, 0.5, Vec3.ZERO, false), 0);
      c.run();
      // the trident return (ThrownTrident.tick): loyalty 2 sticks in a wall, after 5 ticks in the
      // ground the dealt damage starts the return to its owner (an armor stand), discarded near it;
      // loyalty 3 from lower; loyalty 2 with no owner stays stuck
      c.begin("trident-return", 90);
      c.fill(-2, 60, -10, -2, 75, 10, Blocks.STONE.defaultBlockState());
      Entity owner = c.create("ARMOR_STAND");
      owner.snapTo(-6.5, 66.0, 0.5, 0.0F, 0.0F);
      owner.setNoGravity(true);
      c.spawn(0, owner, 0);
      Entity t1 = arrow(c, "TRIDENT", 0.5, 66.5, 0.5, new Vec3(-2.2, 0.1, 0.0), false);
      setData(t1, ThrownTrident.class, "ID_LOYALTY", (byte)2);
      c.spawn(0, t1, owner.getId());
      Entity t2 = arrow(c, "TRIDENT", 0.5, 63.5, 3.5, new Vec3(-2.6, 0.0, 0.0), false);
      setData(t2, ThrownTrident.class, "ID_LOYALTY", (byte)3);
      c.spawn(0, t2, owner.getId());
      Entity t3 = arrow(c, "TRIDENT", 0.5, 66.5, -3.5, new Vec3(-2.2, 0.0, 0.0), false);
      setData(t3, ThrownTrident.class, "ID_LOYALTY", (byte)2);
      c.spawn(0, t3, 0);
      c.run();
      // a stuck arrow whose block is removed: the client keeps it where it is (freeing it is server side)
      c.begin("stuck-removed", 20);
      c.block(0, 64, 0, Blocks.STONE.defaultBlockState());
      c.spawn(0, arrow(c, "ARROW", 0.5, 64.3, 0.5, Vec3.ZERO, true), 0);
      c.blockAt(5, 0, 64, 0, Blocks.AIR.defaultBlockState());
      c.run();
   }

   /** Sets a synched field of the template (a private static accessor of CLS). */
   static <T> void setData(final Entity e, final Class<?> cls, final String field, final T value) throws Exception {
      Field f = cls.getDeclaredField(field);
      f.setAccessible(true);
      @SuppressWarnings("unchecked")
      EntityDataAccessor<T> acc = (EntityDataAccessor<T>)f.get(null);
      e.getEntityData().set(acc, value);
   }

   /** A template arrow of the given type field, shot from (x, y, z) with the given motion. */
   static Entity arrow(final Cases c, final String typeField, final double x, final double y, final double z, final Vec3 delta, final boolean inGround) throws Exception {
      Entity e = c.create(typeField);
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(delta);
      if (inGround) {
         setInGround(e);
      }
      return e;
   }

   /** AbstractArrow.setInGround(true) on the template (its synched data goes with the spawn). */
   static void setInGround(final Entity e) throws Exception {
      Field f = AbstractArrow.class.getDeclaredField("IN_GROUND");
      f.setAccessible(true);
      @SuppressWarnings("unchecked")
      EntityDataAccessor<Boolean> acc = (EntityDataAccessor<Boolean>)f.get(null);
      e.getEntityData().set(acc, true);
   }
}
