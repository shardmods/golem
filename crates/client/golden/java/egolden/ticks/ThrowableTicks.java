package egolden.ticks;

import net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket;
import net.minecraft.network.protocol.game.ClientboundTeleportEntityPacket;
import net.minecraft.world.entity.PositionMoveRotation;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.Relative;
import net.minecraft.world.level.block.BubbleColumnBlock;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * ThrowableProjectile (Snowball, ThrownEgg, ThrownEnderpearl, ThrownExperienceBottle, the
 * potions) and LlamaSpit on the client: gravity, air or water drag, the hit detection of the
 * move vector (blocks, the local player), and the server's motion and teleport packets.
 * The client does nothing else with a hit: the server discards the projectile.
 */
public final class ThrowableTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      String[] throwables = {"SNOWBALL", "EGG", "ENDER_PEARL", "EXPERIENCE_BOTTLE", "SPLASH_POTION", "LINGERING_POTION"};
      for (String type : throwables) {
         // flies through the air, then lands on the floor and moves on into it
         c.begin(type + "-air", 70);
         c.fill(-8, 63, -8, 8, 63, 8, Blocks.STONE.defaultBlockState());
         c.spawn(0, proj(c, type, -6.5, 70.0, -6.5, 0.2, 0.25, 0.1), 0);
         c.run();
         // a horizontal throw into a wall of stone
         c.begin(type + "-wall", 40);
         c.fill(-8, 63, -8, 8, 63, 8, Blocks.STONE.defaultBlockState());
         c.fill(3, 64, -6, 3, 68, 6, Blocks.STONE.defaultBlockState());
         c.spawn(0, proj(c, type, -6.5, 66.5, 0.5, 0.35, 0.05, 0.02), 0);
         c.run();
         // into a pool: the water drags it (inertia 0.8) and it floats
         c.begin(type + "-water", 60);
         c.fill(-6, 60, -6, 6, 60, 6, Blocks.STONE.defaultBlockState());
         c.fill(-3, 61, -3, 3, 63, 3, Blocks.WATER.defaultBlockState());
         c.spawn(0, proj(c, type, -1.5, 66.0, 0.5, 0.15, -0.1, 0.0), 0);
         c.run();
         // at the local player (on its stone, standing at -24.5, 100, -24.5): the entity hit
         c.begin(type + "-player", 25);
         c.spawn(0, proj(c, type, -24.5, 100.9, -29.5, 0.0, 0.0, 0.45), 0);
         c.run();
      }

      // a snowball hit by a server motion packet and then a teleport in mid-flight
      c.begin("snowball-motion-teleport", 40);
      c.fill(-8, 63, -8, 8, 63, 8, Blocks.STONE.defaultBlockState());
      Entity s = proj(c, "SNOWBALL", -6.5, 72.0, -6.5, 0.2, 0.0, 0.1);
      c.spawn(0, s, 0);
      c.frame(10, new ClientboundSetEntityMotionPacket(s.getId(), new Vec3(-0.3, 0.1, 0.25)));
      c.frame(22, new ClientboundTeleportEntityPacket(s.getId(),
         new PositionMoveRotation(new Vec3(1.5, 74.0, -2.5), Vec3.ZERO, 0.0F, 0.0F), java.util.Set.<Relative>of(), false));
      c.run();

      // LlamaSpit: no gravity on the first tick (super.tick() before the move), its move is
      // scaled by 0.99 and gravity applied after; discarded when its box is all solid or it is in water
      c.begin("llama-spit-air", 60);
      c.fill(-8, 63, -8, 8, 63, 8, Blocks.STONE.defaultBlockState());
      c.spawn(0, proj(c, "LLAMA_SPIT", -6.5, 70.0, -6.5, 0.3, 0.2, 0.1), 0);
      c.run();
      c.begin("llama-spit-wall", 40);
      c.fill(-8, 63, -8, 8, 63, 8, Blocks.STONE.defaultBlockState());
      c.fill(3, 64, -6, 3, 68, 6, Blocks.STONE.defaultBlockState());
      c.spawn(0, proj(c, "LLAMA_SPIT", -6.5, 66.5, 0.5, 0.4, 0.05, 0.02), 0);
      c.run();
      c.begin("llama-spit-water", 40);
      c.fill(-6, 60, -6, 6, 60, 6, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 3, 63, 3, Blocks.WATER.defaultBlockState());
      c.spawn(0, proj(c, "LLAMA_SPIT", -1.5, 66.0, 0.5, 0.15, -0.1, 0.0), 0);
      c.run();
      c.begin("llama-spit-player", 25);
      c.spawn(0, proj(c, "LLAMA_SPIT", -24.5, 100.9, -29.5, 0.0, 0.0, 0.45), 0);
      c.run();
      // the box is inside a stone wall from the start: discarded at once
      c.begin("llama-spit-buried", 3);
      c.fill(-2, 63, -2, 2, 66, 2, Blocks.STONE.defaultBlockState());
      c.spawn(0, proj(c, "LLAMA_SPIT", 0.5, 64.5, 0.5, 0.0, 0.0, 0.0), 0);
      c.run();
      // bubble columns: the Projectile rule (unclamped adds) and the ender pearl's (Entity's clamps)
      for (String type : new String[]{"SNOWBALL", "ENDER_PEARL"}) {
         c.begin(type + "-bubble-down-fall", 40);
         column(c, true);
         c.spawn(0, proj(c, type, 0.5, 72.0, 0.5, 0.0, -0.2, 0.0), 0);
         c.run();
         c.begin(type + "-bubble-up-rise", 15);
         column(c, false);
         c.spawn(0, proj(c, type, 0.5, 64.2, 0.5, 0.0, 0.25, 0.0), 0);
         c.run();
         c.begin(type + "-bubble-down-fast", 25);
         column(c, true);
         c.spawn(0, proj(c, type, 0.5, 72.0, 0.5, 0.0, -1.5, 0.0), 0);
         c.run();
         c.begin(type + "-bubble-up-fast", 25);
         column(c, false);
         c.spawn(0, proj(c, type, 0.5, 64.2, 0.5, 0.0, 1.7, 0.0), 0);
         c.run();
         c.begin(type + "-bubble-first-inside", 30);
         column(c, true);
         c.spawn(0, proj(c, type, 0.5, 65.0, 0.5, 0.0, 0.0, 0.0), 0);
         c.run();
         c.begin(type + "-bubble-first-above", 30);
         column(c, false);
         c.spawn(0, proj(c, type, 0.5, 66.9, 0.5, 0.0, 0.0, 0.0), 0);
         c.run();
      }

      // owner: the local player (entity id 1, in the level) threw it. Not in its vehicle group.
      // Starts beside it: the owner is left behind at once, so it hits the player.
      int owner = c.rig().player.getId();
      c.begin("owner-left-hit", 25);
      c.spawn(0, proj(c, "SNOWBALL", -24.5, 100.9, -29.5, 0.0, 0.0, 0.45), owner);
      c.run();
      // starts inside the owner's reach: passes through it while it has not left the owner behind,
      // then leaves the owner's range (one block around its box) and nothing more is hit
      c.begin("owner-in-path", 45);
      c.spawn(0, proj(c, "SNOWBALL", -24.5, 101.2, -25.5, 0.0, 0.03, 0.1), owner);
      c.run();
      c.begin("owner-in-path-back", 40);
      c.spawn(0, proj(c, "SNOWBALL", -24.5, 101.2, -23.5, 0.0, 0.03, -0.1), owner);
      c.run();
      c.begin("owner-in-path-pearl", 45);
      c.spawn(0, proj(c, "ENDER_PEARL", -24.5, 101.2, -25.5, 0.0, 0.03, 0.1), owner);
      c.run();
      c.begin("llama-spit-owner-in-path", 45);
      c.spawn(0, proj(c, "LLAMA_SPIT", -24.5, 101.2, -25.5, 0.0, 0.06, 0.1), owner);
      c.run();
      // lava is not water: no 0.8 inertia in it, the snowball passes the lava and lands in the water
      c.begin("lava-snowball", 40);
      c.fill(-6, 60, -6, 6, 60, 6, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 3, 63, 3, Blocks.LAVA.defaultBlockState());
      c.block(4, 61, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, 3));
      c.spawn(0, proj(c, "SNOWBALL", -1.5, 66.0, 0.5, 0.15, -0.1, 0.0), 0);
      c.run();
   }

   /**
    * Bubble columns at (0, 64..66, 0) on a base (soul sand: drag down, magma: drag up, as the states
    * the base gives them); air above, so the top block is "above" and the lower ones "inside".
    */
   static void column(final Cases c, final boolean dragDown) {
      c.block(0, 63, 0, (dragDown ? Blocks.SOUL_SAND : Blocks.MAGMA_BLOCK).defaultBlockState());
      for (int y = 64; y <= 66; y++) {
         c.block(0, y, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(BubbleColumnBlock.DRAG_DOWN, dragDown));
      }
   }

   /** A projectile of the class's type field, at the position with the delta movement it is thrown with. */
   static Entity proj(final Cases c, final String typeField, final double x, final double y, final double z, final double dx, final double dy, final double dz) throws Exception {
      Entity e = c.create(typeField);
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(new Vec3(dx, dy, dz));
      return e;
   }
}
