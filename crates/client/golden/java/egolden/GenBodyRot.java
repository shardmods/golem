package egolden;

import golden.Rig;
import java.io.PrintWriter;
import java.util.Random;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.ai.control.BodyRotationControl;

/**
 * Golden vectors for BodyRotationControl.clientTick(): random states of a real mob (a zombie)
 * and a real control, one tick each.
 *
 *   GOLDEN_OUT=crates/client/data/body_rot_26.2.txt heavy crates/client/golden/run.sh 26.2 GenBodyRot
 *
 * Line: yRot yBodyRot yHeadRot headStableTime lastStable xd zd passengerMob maxHead ->
 *       yBodyRot yHeadRot headStableTime lastStable (floats/doubles as hex bits).
 * The control is driven without a passenger (passengerMob = 0) and with getMaxHeadYRot() = 75.
 */
public final class GenBodyRot {
   public static void main(final String[] args) throws Exception {
      Rig rig = new Rig();
      Mob mob = (Mob)GenRideCheck.entityType("ZOMBIE").create(rig.level, EntitySpawnReason.LOAD);
      Random r = new Random(20261110L);
      try (PrintWriter out = new PrintWriter(args[0])) {
         for (int i = 0; i < 20000; i++) {
            float yRot = r.nextFloat() * 720.0F - 360.0F;
            float body = r.nextInt(4) == 0 ? yRot : r.nextFloat() * 720.0F - 360.0F;
            float head = r.nextInt(3) == 0 ? body + (r.nextFloat() * 60.0F - 30.0F) : r.nextFloat() * 720.0F - 360.0F;
            int stable = r.nextInt(25);
            float last = r.nextInt(2) == 0 ? head + (r.nextFloat() * 32.0F - 16.0F) : r.nextFloat() * 720.0F - 360.0F;
            double xd = r.nextInt(2) == 0 ? 0.0 : (r.nextDouble() - 0.5) * (r.nextInt(2) == 0 ? 0.002 : 0.5);
            double zd = r.nextInt(2) == 0 ? 0.0 : (r.nextDouble() - 0.5) * (r.nextInt(2) == 0 ? 0.002 : 0.5);
            mob.setOldPosAndRot(new net.minecraft.world.phys.Vec3(0.0, 64.0, 0.0), 0.0F, 0.0F);
            mob.setPos(xd, 64.0, zd);
            mob.setYRot(yRot);
            mob.yBodyRot = body;
            mob.yHeadRot = head;
            BodyRotationControl c = new BodyRotationControl(mob);
            Rig.set(c, BodyRotationControl.class, "headStableTime", stable);
            Rig.set(c, BodyRotationControl.class, "lastStableYHeadRot", last);
            c.clientTick();
            int stableAfter = (Integer)Rig.get(c, BodyRotationControl.class, "headStableTime");
            float lastAfter = (Float)Rig.get(c, BodyRotationControl.class, "lastStableYHeadRot");
            out.printf("%08x %08x %08x %d %08x %016x %016x 0 75 -> %08x %08x %d %08x%n",
               Float.floatToRawIntBits(yRot), Float.floatToRawIntBits(body), Float.floatToRawIntBits(head), stable, Float.floatToRawIntBits(last),
               Double.doubleToRawLongBits(mob.getX() - mob.xo), Double.doubleToRawLongBits(mob.getZ() - mob.zo),
               Float.floatToRawIntBits(mob.yBodyRot), Float.floatToRawIntBits(mob.yHeadRot), stableAfter, Float.floatToRawIntBits(lastAfter));
         }
      }
   }
}
