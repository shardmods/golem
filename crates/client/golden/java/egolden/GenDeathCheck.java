package egolden;

import golden.Rig;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.LiquidBlock;

/**
 * A dead local player in flowing lava, ticked 25 times by the real ClientLevel.tickEntities()
 * (args[1] = "level") or by tickNonPassenger regardless of removal ("direct"): prints deathTime,
 * isRemoved and the delta movement bits per tick.
 *
 *   GOLDEN_OUT=/dev/null heavy crates/client/golden/run.sh 26.2 GenDeathCheck level
 */
public final class GenDeathCheck {
   public static void main(final String[] args) throws Exception {
      boolean viaLevel = args.length < 2 || args[1].equals("level");
      Rig rig = new Rig();
      rig.loadChunks(-16, -16, 16, 16);
      for (int x = -6; x <= 6; x++) {
         for (int z = -6; z <= 6; z++) {
            rig.setBlock(x, 63, z, Blocks.STONE.defaultBlockState());
         }
      }
      // a lava source with flowing lava around it: a current that pushes toward +x
      rig.setBlock(0, 64, 0, Blocks.LAVA.defaultBlockState());
      for (int x = 1; x <= 4; x++) {
         rig.setBlock(x, 64, 0, Blocks.LAVA.defaultBlockState().setValue(LiquidBlock.LEVEL, Math.min(7, x * 2)));
      }
      rig.player.snapTo(2.5, 64.0, 0.5, 0.0F, 0.0F);
      rig.player.setHealth(0.0F);
      for (int t = 0; t < 25; t++) {
         if (viaLevel) {
            rig.level.tickEntities();
         } else {
            rig.level.tickNonPassenger(rig.player);
         }
         var d = rig.player.getDeltaMovement();
         System.out.printf("tick %d deathTime=%d removed=%s inLava=%s pos=%s d=(%016x %016x %016x) %s%n", t, rig.player.deathTime, rig.player.isRemoved(),
            rig.player.isInLava(), rig.player.position(), Double.doubleToRawLongBits(d.x), Double.doubleToRawLongBits(d.y), Double.doubleToRawLongBits(d.z), d);
      }
   }
}
