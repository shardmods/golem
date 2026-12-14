package egolden;

import golden.Rig;
import net.minecraft.network.protocol.Packet;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Blocks;

/**
 * fuzz-rich-06 ticks 544..547 through the real ClientPacketListener and ClientLevel.tickEntities:
 * a horse is hit (DATA_ID_FLAGS standing), the local player is teleported onto it and mounts it
 * the tick after. Prints per tick the horse's standAnim / standAnimO and the rider's position.
 *
 *   GOLDEN_OUT=/dev/null heavy crates/client/golden/run.sh 26.2 GenHorseStand
 */
public final class GenHorseStand {
   static final String[][] TICKS = {
      // after tick 544
      {"191b22090900", "651bb9e8b2dcfffd", "631b090341880000120022ff", "651bb9e8b2dcfffd"},
      // after tick 545
      {"48034004000000000000c04d93ffffcccccd4023000000000000000000000000000000000000000000000000000000000000000000000000000000000018",
         "6b1b0108", "631b120002ff"},
      {}, {},
   };

   public static void main(final String[] args) throws Exception {
      Rig rig = new Rig();
      Rig.set(rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "scoreboard", new net.minecraft.world.scores.Scoreboard());
      rig.loadChunks(-16, -16, 16, 16);
      for (int cx = -1; cx <= 1; cx++) {
         for (int cz = -1; cz <= 1; cz++) {
            rig.level.onChunkLoaded(new ChunkPos(cx, cz));
         }
      }
      for (int x = -6; x <= 12; x++) {
         for (int z = -6; z <= 12; z++) {
            rig.setBlock(x, -61, z, Blocks.STONE.defaultBlockState());
         }
      }
      // the rig added the player under its own id: re-add it as entity 8 (the tape's player id)
      rig.level.removeEntity(rig.player.getId(), Entity.RemovalReason.DISCARDED);
      Rig.set(rig.player, Entity.class, "removalReason", null);
      rig.player.setId(8);
      rig.level.addEntity(rig.player);
      rig.player.snapTo(2.8129, -60.0, 6.7617, 7.95F, 7.8F);
      Entity horse = GenRideCheck.entityType("HORSE").create(rig.level, EntitySpawnReason.LOAD);
      horse.setId(27);
      horse.snapTo(2.5, -60.0, 9.5, 0.0F, 0.0F);
      rig.level.addEntity(horse);
      Class<?> ah = Class.forName("net.minecraft.world.entity.animal.equine.AbstractHorse");
      net.minecraft.network.ProtocolInfo<?> protocol = net.minecraft.network.protocol.game.GameProtocols.CLIENTBOUND_TEMPLATE
         .bind(net.minecraft.network.RegistryFriendlyByteBuf.decorator(Rig.REGISTRIES));
      for (int t = 0; t < TICKS.length; t++) {
         for (String hex : TICKS[t]) {
            io.netty.buffer.ByteBuf buf = io.netty.buffer.Unpooled.wrappedBuffer(java.util.HexFormat.of().parseHex(hex));
            @SuppressWarnings("unchecked")
            Packet<net.minecraft.network.protocol.game.ClientGamePacketListener> p =
               (Packet<net.minecraft.network.protocol.game.ClientGamePacketListener>)((net.minecraft.network.codec.StreamCodec<io.netty.buffer.ByteBuf, ?>)protocol.codec()).decode(buf);
            try {
               p.handle(rig.listener);
            } catch (Throwable e) {
               // set_passengers for the local player ends with the "mount.onboard" overlay, which
               // needs the key name (LWJGL): the riding itself happened before it
               System.out.printf("  (%s after handling: %s)%n", p.type(), e.getClass().getSimpleName());
            }
            System.out.printf("  in %s -> player %s passenger=%s%n", p.type(), rig.player.position(), rig.player.isPassenger());
         }
         rig.level.tickEntities();
         System.out.printf("tick %d standing=%s standAnim=%s standAnimO=%s passenger=%s player=%s horse=%s%n", 545 + t,
            ((net.minecraft.world.entity.animal.equine.AbstractHorse)horse).isStanding(), Rig.get(horse, ah, "standAnim"), Rig.get(horse, ah, "standAnimO"),
            rig.player.isPassenger(), rig.player.position(), horse.position());
      }
   }
}
