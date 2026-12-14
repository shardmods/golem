package egolden;

import egolden.ticks.Cases;
import egolden.ticks.Scenarios;
import golden.Rig;
import java.io.File;
import java.io.PrintWriter;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.block.Blocks;

/**
 * Entity tick goldens: for each scenario class named on the command line (egolden.ticks.NAME,
 * implementing Scenarios), writes OUT_DIR/NAME.txt (format in egolden.ticks.Cases), checked by
 * crates/client/src/entities/golden.rs.
 *
 *   GOLDEN_OUT=crates/client/data/ticks/26.2 heavy crates/client/golden/run.sh 26.2 GenEntityTicks FallingBlockTicks ItemEntityTicks
 */
public final class GenEntityTicks {
   public static void main(final String[] args) throws Exception {
      File dir = new File(args[0]);
      dir.mkdirs();
      Rig rig = new Rig();
      Rig.set(rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "scoreboard", new net.minecraft.world.scores.Scoreboard());
      Rig.set(rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "removedPlayerVehicleId", java.util.OptionalInt.empty());
      rig.loadChunks(Cases.CHUNK_MIN * 16, Cases.CHUNK_MIN * 16, Cases.CHUNK_MAX * 16 + 15, Cases.CHUNK_MAX * 16 + 15);
      // ClientLevel.onChunkLoaded -> entityStorage.startTicking: entities in these chunks tick
      for (int cx = Cases.CHUNK_MIN; cx <= Cases.CHUNK_MAX; cx++) {
         for (int cz = Cases.CHUNK_MIN; cz <= Cases.CHUNK_MAX; cz++) {
            rig.level.onChunkLoaded(new ChunkPos(cx, cz));
         }
      }
      rig.setBlock((int)Math.floor(Cases.PX), (int)Cases.PY - 1, (int)Math.floor(Cases.PZ), Blocks.STONE.defaultBlockState());
      rig.player.snapTo(Cases.PX, Cases.PY, Cases.PZ, 0.0F, 0.0F);
      for (int i = 1; i < args.length; i++) {
         Scenarios s = (Scenarios)Class.forName("egolden.ticks." + args[i]).getDeclaredConstructor().newInstance();
         try (PrintWriter out = new PrintWriter(new File(dir, args[i] + ".txt"))) {
            Cases c = newCases(rig, out);
            s.cases(c);
         }
      }
   }

   private static Cases newCases(final Rig rig, final PrintWriter out) throws Exception {
      var ctor = Cases.class.getDeclaredConstructor(Rig.class, PrintWriter.class);
      ctor.setAccessible(true);
      return ctor.newInstance(rig, out);
   }
}
