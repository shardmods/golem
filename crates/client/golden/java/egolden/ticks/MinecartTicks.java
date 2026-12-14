package egolden.ticks;

import java.lang.reflect.Constructor;
import java.util.Set;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundMoveEntityPacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityMotionPacket;
import net.minecraft.network.protocol.game.ClientboundTeleportEntityPacket;
import net.minecraft.world.entity.PositionMoveRotation;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.Relative;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;
import net.minecraft.world.phys.Vec3;

/**
 * Minecarts on the client while no one controls them: AbstractMinecart.tick() with
 * OldMinecartBehavior's client branch (interpolation of the server's teleports, or the position
 * re-applied and the rotations wrapped), updateFluidInteraction, and the lava branch. The rails
 * and the motion itself are server side, so the rail cases only show that the client leaves them
 * alone. Every subclass goes through the same tick; their own client ticks (fuse, furnace
 * particles, spawner ticker) touch no position.
 */
public final class MinecartTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      // on a rail line, moving; the server teleports it along the track and sets its motion
      c.begin("rails", 40);
      c.fill(-4, 63, -4, 10, 63, 4, Blocks.STONE.defaultBlockState());
      for (int x = 0; x <= 8; x++) {
         c.block(x, 64, 0, Blocks.RAIL.defaultBlockState());
      }
      Entity r = cart(c, "MINECART", 0.5, 64.0625, 0.5, new Vec3(0.25, 0.0, 0.0), 0.0F);
      c.spawn(0, r, 0);
      c.frame(12, new ClientboundTeleportEntityPacket(r.getId(), new PositionMoveRotation(new Vec3(4.5, 64.0625, 0.5), new Vec3(0.2, 0.0, 0.0), 0.0F, 0.0F),
         Set.<Relative>of(), true));
      c.frame(25, new ClientboundSetEntityMotionPacket(r.getId(), new Vec3(0.3, 0.0, 0.0)));
      c.run();
      // off the rails, sliding and turning; a teleport that turns it past the 360 wrap
      c.begin("no-rails", 50);
      c.fill(-4, 63, -4, 4, 63, 4, Blocks.STONE.defaultBlockState());
      Entity s = cart(c, "MINECART", -2.5, 64.0625, 0.5, new Vec3(0.3, 0.0, 0.1), 0.0F);
      c.spawn(0, s, 0);
      c.frame(10, new ClientboundTeleportEntityPacket(s.getId(), new PositionMoveRotation(new Vec3(-1.5, 64.0625, 0.5), new Vec3(0.3, 0.0, 0.1), 45.0F, -10.0F),
         Set.<Relative>of(), true));
      c.frame(20, new ClientboundSetEntityMotionPacket(s.getId(), Vec3.ZERO));
      c.frame(30, new ClientboundTeleportEntityPacket(s.getId(), new PositionMoveRotation(new Vec3(1.5, 64.0625, 1.5), new Vec3(0.0, 0.0, 0.0), 400.0F, 30.0F),
         Set.<Relative>of(), false));
      c.run();
      // every subclass at rest, then given motion by the server
      c.begin("types", 30);
      c.fill(-4, 63, -4, 4, 63, 12, Blocks.STONE.defaultBlockState());
      String[] fields = {"MINECART", "CHEST_MINECART", "FURNACE_MINECART", "HOPPER_MINECART", "TNT_MINECART", "SPAWNER_MINECART", "COMMAND_BLOCK_MINECART"};
      for (int i = 0; i < fields.length; i++) {
         Entity t = cart(c, fields[i], -3.5 + i, 64.0625, i * 1.5 - 4.0, Vec3.ZERO, 90.0F * i);
         c.spawn(0, t, 0);
         c.frame(8 + i, new ClientboundSetEntityMotionPacket(t.getId(), new Vec3(0.1 * i, 0.0, -0.05)));
      }
      c.run();
      // in a water current: the flow pushes the cart while it is in the water
      c.begin("water", 40);
      c.fill(-4, 60, -4, 6, 60, 4, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 0, 62, 3, Blocks.WATER.defaultBlockState());
      for (int x = 1; x <= 6; x++) {
         c.block(x, 61, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, x)));
      }
      c.spawn(0, cart(c, "MINECART", -1.5, 61.2, 0.5, Vec3.ZERO, 0.0F), 0);
      c.spawn(0, cart(c, "TNT_MINECART", 3.5, 61.2, 0.5, new Vec3(0.02, 0.0, 0.0), 0.0F), 0);
      c.run();
      // in lava: no fire on the client side, the lava current still moves it
      c.begin("lava", 30);
      c.fill(-2, 60, -2, 2, 60, 2, Blocks.STONE.defaultBlockState());
      c.fill(-1, 61, -1, 1, 61, 1, Blocks.LAVA.defaultBlockState());
      c.spawn(0, cart(c, "MINECART", 0.5, 61.2, 0.5, new Vec3(0.05, 0.0, 0.0), 0.0F), 0);
      c.run();
      // a move packet after a teleport whose delta is not the last motion: the interpolation that
      // the move starts resets the delta to the last motion (onInterpolationStart)
      c.begin("move-after-teleport", 20);
      c.fill(-4, 63, -4, 10, 63, 4, Blocks.STONE.defaultBlockState());
      Entity m = cart(c, "MINECART", -2.5, 64.0625, 0.5, new Vec3(0.3, 0.0, 0.1), 0.0F);
      c.spawn(0, m, 0);
      c.frame(5, new ClientboundSetEntityMotionPacket(m.getId(), Vec3.ZERO));
      c.frame(8, new ClientboundTeleportEntityPacket(m.getId(), new PositionMoveRotation(new Vec3(-1.5, 64.0625, 0.5), new Vec3(0.5, 0.0, 0.0), 0.0F, 0.0F),
         Set.<Relative>of(), true));
      c.frame(12, movePos(m.getId(), (short)2048, (short)0, (short)0, true));
      c.run();
      // spawned moving, then moved by the server with no motion packet: the interpolation start takes
      // the spawn motion (AbstractMinecart.recreateFromPacket -> behavior.lerpMotion)
      c.begin("spawn-target", 20);
      c.fill(-4, 63, -4, 10, 63, 4, Blocks.STONE.defaultBlockState());
      Entity st = cart(c, "MINECART", -2.5, 64.0625, 0.5, new Vec3(0.2, 0.0, 0.0), 0.0F);
      c.spawn(0, st, 0);
      c.frame(6, movePos(st.getId(), (short)1024, (short)0, (short)0, true));
      c.run();
      // in a water current: the server's motion is reset by a move packet while the flow pushes the cart
      c.begin("water-move", 30);
      c.fill(-4, 60, -4, 6, 60, 4, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 0, 62, 3, Blocks.WATER.defaultBlockState());
      for (int x = 1; x <= 6; x++) {
         c.block(x, 61, 0, Blocks.WATER.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, x)));
      }
      Entity w1 = cart(c, "MINECART", 3.5, 61.2, 0.5, Vec3.ZERO, 0.0F);
      c.spawn(0, w1, 0);
      c.frame(3, new ClientboundSetEntityMotionPacket(w1.getId(), new Vec3(0.05, 0.0, 0.0)));
      c.frame(15, movePos(w1.getId(), (short)1024, (short)0, (short)0, true));
      Entity w2 = cart(c, "MINECART", -1.5, 61.2, 0.5, Vec3.ZERO, 0.0F);
      c.spawn(0, w2, 0);
      c.frame(10, movePos(w2.getId(), (short)-1024, (short)0, (short)0, false));
      c.run();
   }

   /**
    * ClientboundMoveEntityPacket.Pos with a relative move: the short-delta constructor up to 26.2,
    * a VecDelta.Linear from 26.3 on (both chosen by reflection, the one source for all versions).
    */
   @SuppressWarnings({"unchecked", "rawtypes"})
   static Packet<ClientGamePacketListener> movePos(final int id, final short dx, final short dy, final short dz, final boolean onGround) throws Exception {
      for (Constructor<?> k : ClientboundMoveEntityPacket.Pos.class.getConstructors()) {
         if (k.getParameterCount() == 5) {
            return (Packet) k.newInstance(id, dx, dy, dz, onGround);
         }
         if (k.getParameterCount() == 3) {
            Class<?> linear = Class.forName("net.minecraft.network.protocol.game.VecDelta$Linear");
            Object delta = linear.getConstructor(short.class, short.class, short.class).newInstance(dx, dy, dz);
            return (Packet) k.newInstance(id, delta, onGround);
         }
      }
      throw new IllegalStateException("no ClientboundMoveEntityPacket.Pos constructor");
   }

   static Entity cart(final Cases c, final String field, final double x, final double y, final double z, final Vec3 delta, final float yRot) throws Exception {
      Entity e = c.create(field);
      e.snapTo(x, y, z, yRot, 0.0F);
      e.setDeltaMovement(delta);
      return e;
   }
}
