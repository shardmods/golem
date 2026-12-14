package egolden.ticks;

import net.minecraft.network.protocol.game.ClientboundEntityPositionSyncPacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.projectile.hurtingprojectile.WitherSkull;
import net.minecraft.world.level.block.BubbleColumnBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * The hurting projectiles on the client: AbstractHurtingProjectile.tick (inertia, the hit scan
 * along the move vector against blocks and entities, rotation, setPos to the hit point, block
 * effects, baseTick), the wind charge box, and ShulkerBullet.tick (no hit scan, no inertia, no
 * noPhysics block effects). Every projectile has its own track (z), so none meets another.
 */
public final class HurtingProjectileTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // in the air: every class on its own track (no owner: the add packet's data is 0)
      c.begin("air", 60);
      c.fill(-3, 63, -3, 30, 63, 40, Blocks.STONE.defaultBlockState());
      c.spawn(0, projectile(c, "FIREBALL", 0.5, 80.0, 0.5, new Vec3(0.3, 0.02, 0.0)), 0);
      c.spawn(0, projectile(c, "SMALL_FIREBALL", 0.5, 80.0, 4.5, new Vec3(0.25, -0.05, 0.0)), 0);
      c.spawn(0, projectile(c, "DRAGON_FIREBALL", 0.5, 80.0, 8.5, new Vec3(0.2, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "WITHER_SKULL", 0.5, 80.0, 12.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.spawn(0, dangerousSkull(c, 0.5, 80.0, 16.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 80.0, 20.5, new Vec3(0.4, 0.1, 0.0)), 0);
      c.spawn(0, projectile(c, "BREEZE_WIND_CHARGE", 0.5, 80.0, 24.5, new Vec3(0.4, 0.0, 0.05)), 0);
      c.spawn(0, projectile(c, "SHULKER_BULLET", 0.5, 80.0, 28.5, new Vec3(0.15, 0.0, 0.0)), 0);
      c.run();

      // into still water and through a current: the inertia in water (0.8, wind charges 1.0)
      c.begin("water", 60);
      c.fill(-3, 60, -3, 30, 60, 40, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 30, 66, 40, Blocks.WATER.defaultBlockState());
      for (int x = 14; x <= 24; x++) {
         c.block(x, 66, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, x - 13)));
      }
      c.spawn(0, projectile(c, "FIREBALL", 0.5, 70.0, 0.5, new Vec3(0.3, -0.3, 0.0)), 0);
      c.spawn(0, projectile(c, "SMALL_FIREBALL", 0.5, 70.0, 4.5, new Vec3(0.2, -0.2, 0.0)), 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 70.0, 8.5, new Vec3(0.3, -0.3, 0.0)), 0);
      c.spawn(0, projectile(c, "WITHER_SKULL", 0.5, 70.0, 12.5, new Vec3(0.3, -0.3, 0.0)), 0);
      c.spawn(0, dangerousSkull(c, 0.5, 70.0, 16.5, new Vec3(0.3, -0.3, 0.0)), 0);
      c.spawn(0, projectile(c, "BREEZE_WIND_CHARGE", 0.5, 66.5, 20.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "SHULKER_BULLET", 0.5, 66.5, 24.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.run();

      // into a stone wall: the client keeps flying on the far side of the hit point (only the
      // server removes a projectile); the shulker bullet passes through (noPhysics)
      c.begin("wall", 60);
      c.fill(-3, 63, -3, 30, 63, 40, Blocks.STONE.defaultBlockState());
      c.fill(8, 64, -3, 8, 75, 40, Blocks.STONE.defaultBlockState());
      c.spawn(0, projectile(c, "FIREBALL", 0.5, 65.0, 0.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "SMALL_FIREBALL", 0.5, 65.0, 4.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "DRAGON_FIREBALL", 0.5, 65.0, 8.5, new Vec3(0.5, 0.05, 0.0)), 0);
      c.spawn(0, projectile(c, "WITHER_SKULL", 0.5, 65.0, 12.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 65.0, 16.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "BREEZE_WIND_CHARGE", 0.5, 65.0, 20.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.spawn(0, projectile(c, "SHULKER_BULLET", 0.5, 65.0, 24.5, new Vec3(0.5, 0.0, 0.0)), 0);
      c.run();

      // a server motion packet and a position sync mid-flight
      c.begin("server", 60);
      c.fill(-3, 63, -3, 40, 63, 40, Blocks.STONE.defaultBlockState());
      Entity fire = projectile(c, "FIREBALL", 0.5, 80.0, 0.5, new Vec3(0.2, 0.0, 0.0));
      Entity wind = projectile(c, "WIND_CHARGE", 0.5, 80.0, 6.5, new Vec3(0.2, 0.0, 0.0));
      Entity shulker = projectile(c, "SHULKER_BULLET", 0.5, 80.0, 12.5, new Vec3(0.1, 0.0, 0.0));
      c.spawn(0, fire, 0);
      c.spawn(0, wind, 0);
      c.spawn(0, shulker, 0);
      c.frame(20, new ClientboundSetEntityMotionPacket(fire.getId(), new Vec3(-0.2, 0.1, 0.3)));
      c.frame(20, new ClientboundSetEntityMotionPacket(wind.getId(), new Vec3(0.0, -0.4, 0.0)));
      c.frame(30, new ClientboundSetEntityMotionPacket(shulker.getId(), new Vec3(0.0, 0.2, -0.1)));
      // the server puts the fireball 6 blocks further on, stopped in the air
      fire.snapTo(6.5, 80.0, 0.5, 0.0F, 0.0F);
      fire.setDeltaMovement(Vec3.ZERO);
      c.frame(40, ClientboundEntityPositionSyncPacket.of(fire));
      c.run();

      // a boat in the way: the hit point on its box, the client flies on
      c.begin("boat", 40);
      c.fill(-3, 63, -3, 30, 63, 40, Blocks.STONE.defaultBlockState());
      Entity boat = create(c, "OAK_BOAT", 12.5, 64.0, 0.5);
      c.spawn(0, boat, 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 64.3, 0.5, new Vec3(0.4, 0.0, 0.0)), 0);
      Entity boat2 = create(c, "OAK_BOAT", 12.5, 64.0, 8.5);
      c.spawn(0, boat2, 0);
      c.spawn(0, projectile(c, "FIREBALL", 0.5, 64.5, 8.5, new Vec3(0.4, 0.0, 0.0)), 0);
      c.run();

      // bubble columns: a rising shulker bullet and fireball inside an up column (Projectile's
      // unclamped +0.06); a fireball and a shulker bullet falling onto a down column (above, then
      // inside, -0.03)
      c.begin("bubbles", 50);
      c.fill(-3, 63, -3, 30, 63, 40, Blocks.STONE.defaultBlockState());
      for (int y = 64; y <= 74; y++) {
         c.block(4, y, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, false));
         c.block(4, y, 8, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, false));
      }
      for (int y = 64; y <= 66; y++) {
         c.block(12, y, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, true));
         c.block(12, y, 8, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, true));
      }
      c.spawn(0, projectile(c, "SHULKER_BULLET", 4.5, 64.0, 0.5, new Vec3(0.0, 0.05, 0.0)), 0);
      c.spawn(0, projectile(c, "FIREBALL", 4.5, 64.0, 8.5, new Vec3(0.0, 0.05, 0.0)), 0);
      c.spawn(0, projectile(c, "FIREBALL", 12.5, 72.0, 0.5, new Vec3(0.0, -0.2, 0.0)), 0);
      c.spawn(0, projectile(c, "SHULKER_BULLET", 12.5, 72.0, 8.5, new Vec3(0.0, -0.2, 0.0)), 0);
      c.run();

      // the owner is a boat in the flight path: the projectile passes through it until it has
      // left the owner's collision range (Projectile.canHitEntity's owner exception); the control
      // boat without an owner stops the same projectile
      c.begin("owner", 45);
      c.fill(-3, 63, -3, 30, 63, 40, Blocks.STONE.defaultBlockState());
      Entity owner = create(c, "MINECART", 2.5, 64.0, 0.5);
      c.spawn(0, owner, 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 64.3, 0.5, new Vec3(0.3, 0.0, 0.0)), owner.getId());
      Entity owner2 = create(c, "MINECART", 2.5, 64.0, 4.5);
      c.spawn(0, owner2, 0);
      c.spawn(0, projectile(c, "FIREBALL", 0.5, 64.5, 4.5, new Vec3(0.3, 0.0, 0.0)), owner2.getId());
      Entity control = create(c, "MINECART", 12.5, 64.0, 8.5);
      c.spawn(0, control, 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 0.5, 64.3, 8.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.run();

      // falling onto slime: the client does not bounce a hurting projectile (no move(); 26.3's
      // SERVER_AND_CLIENT move simulation only matters inside move())
      c.begin("slime", 40);
      c.fill(20, 63, 0, 26, 63, 18, Blocks.SLIME_BLOCK.defaultBlockState());
      c.spawn(0, projectile(c, "FIREBALL", 22.5, 70.0, 0.5, new Vec3(0.0, -0.4, 0.0)), 0);
      c.spawn(0, projectile(c, "WIND_CHARGE", 22.5, 70.0, 8.5, new Vec3(0.0, -0.4, 0.0)), 0);
      c.spawn(0, projectile(c, "SHULKER_BULLET", 22.5, 70.0, 16.5, new Vec3(0.0, -0.4, 0.0)), 0);
      c.run();
   }

   static Entity create(final Cases c, final String field, final double x, final double y, final double z) throws Exception {
      Entity e = c.create(field);
      e.snapTo(x, y, z, 0.0F, 0.0F);
      return e;
   }

   static Entity projectile(final Cases c, final String field, final double x, final double y, final double z, final Vec3 delta) throws Exception {
      Entity e = create(c, field, x, y, z);
      e.setDeltaMovement(delta);
      return e;
   }

   static Entity dangerousSkull(final Cases c, final double x, final double y, final double z, final Vec3 delta) throws Exception {
      Entity e = projectile(c, "WITHER_SKULL", x, y, z, delta);
      ((WitherSkull)e).setDangerous(true);
      return e;
   }
}
