package egolden;

import golden.Rig;
import java.io.BufferedReader;
import java.io.FileReader;
import java.io.PrintStream;
import java.util.ArrayList;
import java.util.List;
import net.minecraft.core.BlockPos;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.game.ServerboundMoveVehiclePacket;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.level.block.Blocks;

/**
 * Replays the riding segment of a tape (keys per tick, mouse turns between ticks, extracted by a
 * script) through a real Boat with a real riding LocalPlayer in the golden rig, and prints the
 * yaw bits of every MovePlayer.Rot / MoveVehicle packet the real code sends, next to the tape's.
 *
 *   heavy crates/client/golden/run.sh 26.2 GenRideCheck <segment file> [order]
 *
 * order: "tick-turn" (default: Minecraft frame order as golem has it: tick, then the frame's
 * turns) or variants used to test hypotheses.
 */
public final class GenRideCheck {
   public static void main(final String[] args) throws Exception {
      PrintStream out = System.out;
      String segment = args[1];
      Rig rig = new Rig();
      Rig.set(rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "scoreboard", new net.minecraft.world.scores.Scoreboard());
      List<String[]> lines = new ArrayList<>();
      try (BufferedReader r = new BufferedReader(new FileReader(segment))) {
         for (String l; (l = r.readLine()) != null; ) {
            if (!l.isBlank()) {
               lines.add(l.trim().split("\\s+"));
            }
         }
      }
      String[] start = lines.get(0);
      boolean course = start.length >= 7 && !start[6].equals("None");
      // args: <out> <segment> <variant> <frames> <vehicle id> [entity type field, default OAK_BOAT] [world: pond | lava]
      String typeField = args.length > 5 ? args[5] : "OAK_BOAT";
      String world = args.length > 6 ? args[6] : "pond";
      EntityType<?> boatType = entityType(typeField);
      Entity boat = boatType.create(rig.level, EntitySpawnReason.LOAD);
      if (course) {
         // The lab's "course" world around the pond (lab/worlds/course.cmds) and the tape's ids and
         // boat position, so the tape's own inbound packets (absolute positions) can be replayed.
         rig.loadChunks(-48, -16, 32, 48);
         for (int x = -40; x <= 24; x++) {
            for (int z = -8; z <= 40; z++) {
               rig.setBlock(x, -64, z, Blocks.BEDROCK.defaultBlockState());
               rig.setBlock(x, -63, z, Blocks.DIRT.defaultBlockState());
               rig.setBlock(x, -62, z, Blocks.DIRT.defaultBlockState());
               rig.setBlock(x, -61, z, Blocks.GRASS_BLOCK.defaultBlockState());
            }
         }
         if (world.equals("lava")) {
            // strider-ride.jsonl: fill -4 -61 3 4 -61 30 minecraft:lava on the flat world
            for (int x = -4; x <= 4; x++) {
               for (int z = 3; z <= 30; z++) {
                  rig.setBlock(x, -61, z, Blocks.LAVA.defaultBlockState());
               }
            }
         } else {
            for (int x = -12; x <= -5; x++) {
               for (int y = -63; y <= -61; y++) {
                  for (int z = 3; z <= 20; z++) {
                     rig.setBlock(x, y, z, Blocks.WATER.defaultBlockState());
                  }
               }
            }
            for (int z = 2; z <= 21; z++) {
               rig.setBlock(-13, -61, z, Blocks.STONE.defaultBlockState());
            }
         }
         // the player with the tape's entity id
         rig.level.removeEntity(rig.player.getId(), Entity.RemovalReason.DISCARDED);
         rig.newPlayer(net.minecraft.world.entity.player.Input.EMPTY, false);
         rig.level.removeEntity(rig.player.getId(), Entity.RemovalReason.DISCARDED);
         Rig.set(rig.player, Entity.class, "removalReason", null);
         rig.player.setId(Integer.parseInt(start[5]));
         rig.level.addEntity(rig.player);
         if (world.equals("lava")) {
            rig.player.getInventory().setItem(0, new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.WARPED_FUNGUS_ON_A_STICK));
         }
         boat.setId(Integer.parseInt(args[4]));
         byte[] pos = java.util.HexFormat.of().parseHex(start[6]);
         java.nio.ByteBuffer bb = java.nio.ByteBuffer.wrap(pos);
         double bx = bb.getDouble(), by = bb.getDouble(), bz = bb.getDouble();
         boat.snapTo(bx, by, bz, 0.0F, 0.0F);
         rig.player.snapTo(bx, by + 0.5, bz, 0.0F, 0.0F);
         if (boat instanceof net.minecraft.world.entity.LivingEntity living) {
            living.setItemSlot(net.minecraft.world.entity.EquipmentSlot.SADDLE, new net.minecraft.world.item.ItemStack(net.minecraft.world.item.Items.SADDLE));
         }
         Rig.set(rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "removedPlayerVehicleId", java.util.OptionalInt.empty());
      } else {
         rig.loadChunks(-112, -112, 112, 112);
         for (int x = -100; x <= 100; x++) {
            for (int z = -100; z <= 100; z++) {
               rig.setBlock(x, 60, z, Blocks.STONE.defaultBlockState());
               rig.setBlock(x, 61, z, Blocks.WATER.defaultBlockState());
               rig.setBlock(x, 62, z, Blocks.WATER.defaultBlockState());
            }
         }
         boat.setId(50);
         boat.snapTo(0.5, 62.5, 0.5, 0.0F, 0.0F);
         rig.player.snapTo(0.5, 63.0, 0.5, 0.0F, 0.0F);
      }
      rig.level.addEntity(boat);
      net.minecraft.network.ProtocolInfo<?> protocol = net.minecraft.network.protocol.game.GameProtocols.CLIENTBOUND_TEMPLATE
         .bind(net.minecraft.network.RegistryFriendlyByteBuf.decorator(Rig.REGISTRIES));

      float yaw = Float.intBitsToFloat(Integer.parseUnsignedInt(start[1], 16));
      float pitch = Float.intBitsToFloat(Integer.parseUnsignedInt(start[2], 16));
      float boatYaw = Float.intBitsToFloat(Integer.parseUnsignedInt(start[3], 16));
      boat.setYRot(boatYaw);
      boat.yRotO = boatYaw;
      rig.player.startRiding(boat, true, false);
      rig.player.setYRot(yaw);
      rig.player.yRotO = yaw;
      rig.player.setXRot(pitch);
      rig.player.xRotO = pitch;
      rig.player.setYHeadRot(yaw);
      // LocalPlayer.rideTick of the first riding tick handed the boat its input
      int startFlags = Integer.parseInt(start[4]);
      if (boat instanceof net.minecraft.world.entity.vehicle.boat.AbstractBoat b) {
         b.setInput((startFlags & 4) != 0, (startFlags & 8) != 0, (startFlags & 1) != 0, (startFlags & 2) != 0);
      }

      double ss = 0.5 * 0.6F + 0.2F;
      double sens = ss * ss * ss * 8.0;
      int mismatches = 0;
      boolean frames = args.length > 3 && args[3].equals("frames");
      boolean turnedThisFrame = true;
      for (int i = 1; i < lines.size(); i++) {
         String[] l = lines.get(i);
         if (l[0].equals("in")) {
            // a clientbound play frame from the tape, decoded and handled by the real listener
            io.netty.buffer.ByteBuf buf = io.netty.buffer.Unpooled.wrappedBuffer(java.util.HexFormat.of().parseHex(l[1]));
            @SuppressWarnings("unchecked")
            Packet<net.minecraft.network.protocol.game.ClientGamePacketListener> p =
               (Packet<net.minecraft.network.protocol.game.ClientGamePacketListener>)((net.minecraft.network.codec.StreamCodec<io.netty.buffer.ByteBuf, ?>)protocol.codec()).decode(buf);
            p.handle(rig.listener);
            if (System.getProperty("golden.trace") != null) {
               out.printf("  in %s -> boat pos=%s d=%s interp=%s target=%s%n", p.type(), boat.position(), boat.getDeltaMovement(), boat.isInterpolating(),
                  boat.isInterpolating() ? interpolationTarget(boat) : null);
            }
            continue;
         }
         if (l[0].equals("frame")) {
            // MouseHandler.handleAccumulatedMovement calls turnPlayer every frame (mouse grabbed,
            // window active), also with nothing accumulated: turn(0, 0)
            if (frames && !turnedThisFrame) {
               rig.player.turn(0.0, 0.0);
            }
            turnedThisFrame = false;
            continue;
         }
         if (l[0].equals("turn")) {
            turnedThisFrame = true;
            double dx = Double.parseDouble(l[1]);
            double dy = Double.parseDouble(l[2]);
            String variant = args.length > 2 ? args[2] : "sens";
            switch (variant) {
               case "exact" -> rig.player.turn(dx, dy);
               case "half" -> {
                  rig.player.turn(dx * 0.5 * sens, dy * 0.5 * sens);
                  rig.player.turn(dx * 0.5 * sens, dy * 0.5 * sens);
               }
               default -> rig.player.turn(dx * sens, dy * sens);
            }
            continue;
         }
         int flags = Integer.parseInt(l[2]);
         rig.keys((flags & 1) != 0, (flags & 2) != 0, (flags & 4) != 0, (flags & 8) != 0, (flags & 16) != 0, (flags & 32) != 0, (flags & 64) != 0);
         rig.connection.sent.clear();
         if (System.getProperty("golden.trace") != null) {
            out.printf("  before tick %s: boat pos=%s d=%s interp=%s%n", l[1], boat.position(), boat.getDeltaMovement(), boat.isInterpolating());
         }
         rig.level.tickNonPassenger(boat);
         try {
            rig.player.getClass().getMethod("sendChanges").invoke(rig.player);
         } catch (NoSuchMethodException e) {
         }
         String rot = "-";
         String veh = "-";
         for (Packet<?> p : rig.connection.sent) {
            if (p instanceof ServerboundMovePlayerPacket mp && mp.hasRotation()) {
               rot = String.format("%08x", Float.floatToRawIntBits(mp.getYRot(0.0F)));
            } else if (p instanceof ServerboundMoveVehiclePacket mv) {
               veh = vehicleHex(mv);
            }
         }
         boolean ok = rot.equals(l[3]) && veh.equals(l[4]);
         if (!ok) {
            mismatches++;
         }
         out.printf("tick %s rot %s want %s | veh %s want %s %s%n", l[1], rot, l[3], veh, l[4], ok ? "" : "  <-- MISMATCH");
      }
      out.println("mismatches " + mismatches);
   }

   /** The interpolation target: InterpolationHandler.position() (<= 26.2) or target() (26.3). */
   static Object interpolationTarget(final Entity e) {
      Object h = e.getInterpolation();
      for (String m : new String[]{"position", "target"}) {
         try {
            return h.getClass().getMethod(m).invoke(h);
         } catch (ReflectiveOperationException ignored) {
         }
      }
      return null;
   }

   /** x, y, z (f64 bits) and yRot (f32 bits) of a ServerboundMoveVehiclePacket, as hex. */
   static String vehicleHex(final ServerboundMoveVehiclePacket p) throws Exception {
      net.minecraft.world.phys.Vec3 v;
      try {
         v = (net.minecraft.world.phys.Vec3)p.getClass().getMethod("position").invoke(p);
      } catch (NoSuchMethodException e) {
         Object m = p.getClass().getMethod("movingTo").invoke(p);
         v = (net.minecraft.world.phys.Vec3)m.getClass().getMethod("position").invoke(m);
      }
      return String.format("%016x%016x%016x%08x", Double.doubleToRawLongBits(v.x), Double.doubleToRawLongBits(v.y), Double.doubleToRawLongBits(v.z),
         Float.floatToRawIntBits(vehicleYRot(p)));
   }

   /** ServerboundMoveVehiclePacket.yRot() (26.1.2 / 26.2) or movingTo().yRot() (26.3). */
   static float vehicleYRot(final ServerboundMoveVehiclePacket p) throws Exception {
      try {
         return (Float)p.getClass().getMethod("yRot").invoke(p);
      } catch (NoSuchMethodException e) {
         Object m = p.getClass().getMethod("movingTo").invoke(p);
         return (Float)m.getClass().getMethod("yRot").invoke(m);
      }
   }

   static EntityType<?> entityType(final String field) throws Exception {
      for (String cls : new String[]{"net.minecraft.world.entity.EntityTypes", "net.minecraft.world.entity.EntityType"}) {
         try {
            return (EntityType<?>)Class.forName(cls).getField(field).get(null);
         } catch (ClassNotFoundException | NoSuchFieldException e) {
         }
      }
      throw new IllegalStateException("no entity type " + field);
   }
}
