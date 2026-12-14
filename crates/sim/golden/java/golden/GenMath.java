package golden;

import java.lang.reflect.Field;
import java.nio.file.Path;
import java.util.List;
import java.util.Optional;
import java.util.Random;
import net.minecraft.core.Direction;
import net.minecraft.util.Mth;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/** Golden vectors for golem-math: Mth, Vec3, AABB, Direction. Needs no Bootstrap. */
public final class GenMath {
   static Random rnd = new Random(0x601E4L);

   static final float[] FS = {
      0f, -0f, 1f, -1f, 0.5f, -0.5f, 90f, -90f, 180f, -180f, 179.99998f, 360f, -360f, 720f, 1e-5f, -1e-5f, 1e-7f, 3.4e38f, -3.4e38f,
      Float.MIN_VALUE, Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY, 0.6f, 0.91f, 0.98f, 0.1f, 0.2f, 16384f, 2.14748365E9f
   };
   static final double[] DS = {
      0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 90.0, -90.0, 180.0, -180.0, 360.0, -360.0, 1e-7, -1e-7, 1e-5, 1e300, -1e300, Double.MIN_VALUE,
      Double.NaN, Double.POSITIVE_INFINITY, Double.NEGATIVE_INFINITY, 0.3, 0.6, 1.8, 0.0625, 2147483647.0, 2147483648.0, -2147483649.0,
      9.3e18, -9.3e18, 0.9999999, 1.0000001, 3.0E7, 0.49999999999999994, 4503599627370497.0
   };

   static float f() {
      int k = rnd.nextInt(12);
      switch (k) {
         case 0:
            return FS[rnd.nextInt(FS.length)];
         case 1:
            return (rnd.nextFloat() - 0.5F) * 2.0F;
         case 2:
            return (rnd.nextFloat() - 0.5F) * 720.0F;
         case 3:
            return (rnd.nextFloat() - 0.5F) * 1.0E6F;
         case 4:
            return Float.intBitsToFloat(rnd.nextInt());
         case 5:
            return (float)(rnd.nextInt(2001) - 1000) / 8.0F;
         case 6:
            return (rnd.nextFloat() - 0.5F) * 1.0E-3F;
         case 7:
            return rnd.nextInt(41) - 20;
         case 8:
            return (rnd.nextFloat() - 0.5F) * 20.0F;
         case 9:
            return Math.nextUp((float)(rnd.nextInt(41) - 20));
         case 10:
            return Math.nextDown((float)(rnd.nextInt(41) - 20));
         default:
            return (rnd.nextFloat() - 0.5F) * 200.0F;
      }
   }

   static double d() {
      int k = rnd.nextInt(12);
      switch (k) {
         case 0:
            return DS[rnd.nextInt(DS.length)];
         case 1:
            return (rnd.nextDouble() - 0.5) * 2.0;
         case 2:
            return (rnd.nextDouble() - 0.5) * 720.0;
         case 3:
            return (rnd.nextDouble() - 0.5) * 6.0E7;
         case 4:
            return Double.longBitsToDouble(rnd.nextLong());
         case 5:
            return (rnd.nextInt(2001) - 1000) / 16.0;
         case 6:
            return (rnd.nextDouble() - 0.5) * 1.0E-6;
         case 7:
            return rnd.nextInt(41) - 20;
         case 8:
            return (rnd.nextDouble() - 0.5) * 20.0;
         case 9:
            return Math.nextUp((double)(rnd.nextInt(41) - 20));
         case 10:
            return Math.nextDown((double)(rnd.nextInt(41) - 20));
         default:
            return (rnd.nextDouble() - 0.5) * 200.0;
      }
   }

   /** "Reasonable" finite double in world-ish range. */
   static double w() {
      switch (rnd.nextInt(4)) {
         case 0:
            return (rnd.nextDouble() - 0.5) * 8.0;
         case 1:
            return (rnd.nextInt(129) - 64) / 16.0;
         case 2:
            return (rnd.nextDouble() - 0.5) * 1000.0;
         default:
            return (rnd.nextDouble() - 0.5) * 2.0;
      }
   }

   static Out o;

   static void head(final int id, final int nargs) {
      o.i32(id);
      o.i32(nargs);
      o.count++;
   }

   static void af(final float v) {
      o.i64(Float.floatToRawIntBits(v) & 0xFFFFFFFFL);
   }

   static void ad(final double v) {
      o.i64(Double.doubleToRawLongBits(v));
   }

   static void ai(final long v) {
      o.i64(v);
   }

   static void vec(final Vec3 v) {
      ad(v.x);
      ad(v.y);
      ad(v.z);
   }

   static void box(final AABB b) {
      ad(b.minX);
      ad(b.minY);
      ad(b.minZ);
      ad(b.maxX);
      ad(b.maxY);
      ad(b.maxZ);
   }

   static AABB rbox() {
      double x = w(), y = w(), z = w();
      return new AABB(x, y, z, x + rnd.nextDouble() * 3.0, y + rnd.nextDouble() * 3.0, z + rnd.nextDouble() * 3.0);
   }

   public static void main(final String[] args) throws Exception {
      Path mathData = Path.of(args[0]);
      // --- tables ---
      Field sinF = Mth.class.getDeclaredField("SIN");
      sinF.setAccessible(true);
      float[] sin = (float[])sinF.get(null);
      try (Out t = new Out(mathData.resolve("sin.bin"))) {
         for (float v : sin) {
            t.f32(v);
         }
      }

      Field asinF = Mth.class.getDeclaredField("ASIN_TAB");
      asinF.setAccessible(true);
      Field cosF = Mth.class.getDeclaredField("COS_TAB");
      cosF.setAccessible(true);
      try (Out t = new Out(mathData.resolve("atan2_tabs.bin"))) {
         for (double v : (double[])asinF.get(null)) {
            t.f64(v);
         }

         for (double v : (double[])cosF.get(null)) {
            t.f64(v);
         }
      }

      o = new Out(mathData.resolve("mth.bin"));
      int n = 250;

      for (int i = 0; i < n * 4; i++) {
         double a = i < 64 ? DS[i % DS.length] : (i % 3 == 0 ? (double)(f() * ((float)Math.PI / 180F)) : d());
         head(1, 1); ad(a); af(Mth.sin(a));
         head(2, 1); ad(a); af(Mth.cos(a));
      }

      for (int i = 0; i < n; i++) {
         float a = f(), b = f(), c = f();
         double x = d(), y = d(), z = d();
         head(3, 1); af(a); af(Mth.sqrt(a));
         head(4, 1); af(a); ai(Mth.floor(a));
         head(5, 1); ad(x); ai(Mth.floor(x));
         head(6, 1); af(a); ai(Mth.ceil(a));
         head(7, 1); ad(x); ai(Mth.ceil(x));
         head(8, 3); af(a); af(b); af(c); af(Mth.clamp(a, b, c));
         head(9, 3); ad(x); ad(y); ad(z); ad(Mth.clamp(x, y, z));
         head(10, 1); af(a); af(Mth.wrapDegrees(a));
         head(11, 1); ad(x); ad(Mth.wrapDegrees(x));
         head(12, 3); af(a); af(b); af(c); af(Mth.approach(a, b, c));
         head(13, 3); af(a); af(b); af(c); af(Mth.approachDegrees(a, b, c));
         head(14, 1); af(a); af(Mth.frac(a));
         head(15, 1); ad(x); ad(Mth.frac(x));
         try { double r16 = Mth.atan2(x, y); head(16, 2); ad(x); ad(y); ad(r16); } catch (ArrayIndexOutOfBoundsException e) { }
         double wx = w(), wy = w();
         head(16, 2); ad(wx); ad(wy); ad(Mth.atan2(wx, wy));
         head(17, 1); af(a); af(Mth.invSqrt(a));
         head(18, 1); ad(x); ad(Mth.invSqrt(x));
         head(19, 1); ad(x); ad(Mth.fastInvSqrt(x));
         head(20, 1); af(a); af(Mth.fastInvCubeRoot(a));
         head(21, 3); af(a); af(b); af(c); af(Mth.lerp(a, b, c));
         head(22, 3); ad(x); ad(y); ad(z); ad(Mth.lerp(x, y, z));
         head(23, 3); af(a); af(b); af(c); af(Mth.rotLerp(a, b, c));
         head(24, 2); af(a); af(b); af(Mth.length(a, b));
         int ix = rnd.nextInt(), iy = rnd.nextInt(), iz = rnd.nextInt();
         if (i % 2 == 0) {
            ix = rnd.nextInt(60000001) - 30000000;
            iy = rnd.nextInt(512) - 64;
            iz = rnd.nextInt(60000001) - 30000000;
         }
         head(25, 3); ai(ix); ai(iy); ai(iz); ai(Mth.getSeed(ix, iy, iz));
         head(26, 2); af(a); af(b); af(Mth.positiveModulo(a, b));
         head(27, 1); af(a); ai(Mth.packDegrees(a));
         byte pb = (byte)rnd.nextInt();
         head(28, 1); ai(pb); af(Mth.unpackDegrees(pb));
         head(29, 2); af(a); af(b); af(Mth.degreesDifference(a, b));
         head(30, 3); af(a); af(b); af(c); af(Mth.rotateIfNecessary(a, b, c));
         head(31, 2); ad(x); ad(y); ai(Mth.equal(x, y) ? 1 : 0);
         double near = x + (rnd.nextDouble() - 0.5) * 4.0E-5;
         head(31, 2); ad(x); ad(near); ai(Mth.equal(x, near) ? 1 : 0);
         head(32, 1); ad(x); ai(Mth.lfloor(x));
         
         head(34, 3); af(a); af(b); af(c); af(Mth.clampedLerp(a, b, c));
         head(35, 2); af(a); af(b); af(Mth.triangleWave(a, b));
         head(36, 1); ad(x); ai(Math.round(x));
         head(37, 2); ad(x); ad(y); ad(Math.min(x, y));
         head(38, 2); ad(x); ad(y); ad(Math.max(x, y));
         head(39, 3); ad(x); ad(y); ad(z); ad(Mth.inverseLerp(x, y, z));
         int q = rnd.nextInt(64) + 1;
         head(40, 2); ad(x); ai(q); ai(Mth.quantize(x, q));
         int li = rnd.nextInt(1 << 20) + 1;
         head(41, 1); ai(li); ai(Mth.log2(li));
         head(42, 1); ai(li); ai(Mth.ceillog2(li));
         head(43, 1); ai(ix); ai(Mth.smallestEncompassingPowerOfTwo(ix));
         head(44, 2); af(a); af(b); af(Math.min(a, b));
         head(45, 2); af(a); af(b); af(Math.max(a, b));
         head(46, 2); af(a); af(b); ai(Mth.equal(a, b) ? 1 : 0);
         head(47, 2); ai(ix); ai(q); ai(Math.floorMod(ix, q));
         head(48, 2); ai(ix); ai(q); ai(Math.floorDiv(ix, q));
         head(49, 1); ai(ix); ai(Mth.wrapDegrees(ix));
         // libm (informational on the Rust side)
         double ang = (rnd.nextDouble() - 0.5) * 8.0;
         double unit = rnd.nextDouble() * 2.0 - 1.0;
         float angF = f() * ((float)Math.PI / 180F);
         head(50, 1); ad(ang); ad(Math.cos(ang));
         head(50, 1); ad(angF); ad(Math.cos(angF));
         head(51, 1); ad(ang); ad(Math.sin(ang));
         head(52, 1); ad(unit); ad(Math.acos(unit));
         head(53, 1); ad(unit); ad(Math.asin(unit));
         head(54, 2); ad(wx); ad(wy); ad(Math.atan2(wx, wy));
         head(55, 1); ad(x); ad(Math.sqrt(x));
         head(56, 1); ad(ang * 0.25); ad(StrictMath.cos(ang * 0.25));
         head(56, 1); ad(angF); ad(StrictMath.cos(angF));
         // Math.cos through the HotSpot intrinsic, on the game's domain (a float pitch in radians)
         for (int qi = 0; qi < 12; qi++) {
            float deg = qi == 0 ? f() : (rnd.nextFloat() - 0.5F) * 180.0F;
            double rad = deg * ((float)Math.PI / 180F);
            if (Math.abs(rad) < 90000.0) {
               head(58, 1); ad(rad); ad(Math.cos(rad));
            }
            double any = qi < 6 ? (rnd.nextDouble() - 0.5) * 12.0 : (rnd.nextDouble() - 0.5) * 2000.0;
            head(58, 1); ad(any); ad(Math.cos(any));
         }
         head(58, 1); ad(x * 1.0E-80); ad(Math.cos(x * 1.0E-80));
         head(57, 1); ad(unit); ad(StrictMath.acos(unit));
         head(57, 1); ad(x); ad(StrictMath.acos(x));
      }

      // --- Vec3 / AABB / Direction ---
      for (int i = 0; i < n; i++) {
         Vec3 v = i % 5 == 0 ? new Vec3(d(), d(), d()) : new Vec3(w(), w(), w());
         Vec3 u = new Vec3(w(), w(), w());
         float a = f(), b = f();
         head(60, 3); vec(v); vec(v.normalize());
         head(61, 4); vec(u); af(a); vec(u.xRot(a));
         head(62, 4); vec(u); af(a); vec(u.yRot(a));
         head(63, 2); af(a); af(b); vec(Vec3.directionFromRotation(a, b));
         AABB bx = rbox();
         Vec3 from = new Vec3(w(), w(), w());
         Vec3 to = i % 3 == 0 ? bx.getCenter().add(rnd.nextDouble() - 0.5, rnd.nextDouble() - 0.5, rnd.nextDouble() - 0.5) : new Vec3(w(), w(), w());
         Optional<Vec3> hit = bx.clip(from, to);
         head(64, 12); box(bx); vec(from); vec(to); ai(hit.isPresent() ? 1 : 0); vec(hit.orElse(Vec3.ZERO));
         AABB by = i % 4 == 0 ? bx.move(bx.getXsize(), 0.0, 0.0) : rbox();
         head(65, 12); box(bx); box(by); ai(bx.intersects(by) ? 1 : 0);
         Vec3 travel = new Vec3(rnd.nextDouble() - 0.5, rnd.nextDouble() - 0.5, rnd.nextDouble() - 0.5).scale(rnd.nextInt(3));
         head(66, 15); box(bx); vec(travel); box(by); ai(bx.collidedAlongVector(travel, List.of(by)) ? 1 : 0);
         head(67, 3); vec(v); ai(Direction.getApproximateNearest(v.x, v.y, v.z).ordinal());
         head(68, 9); box(bx); vec(u); box(bx.expandTowards(u));
         head(69, 9); box(bx); vec(u); box(bx.contract(u.x, u.y, u.z));
         head(70, 9); box(bx); vec(u); box(bx.inflate(u.x, u.y, u.z));
         head(71, 6); box(bx); vec(bx.getCenter());
         double yr = d();
         head(72, 1); ad(yr); ai(Direction.fromYRot(yr).ordinal());
         head(73, 9); box(bx); vec(v); ad(bx.distanceToSqr(v));
         head(74, 12); box(bx); box(by); box(bx.intersect(by));
         head(75, 12); box(bx); box(by); box(bx.minmax(by));
         head(76, 6); vec(u); vec(v); ad(u.distanceToSqr(v));
         head(77, 6); vec(u); vec(v); vec(u.cross(v));
         head(78, 3); vec(u); ad(u.horizontalDistance());
         head(79, 3); vec(v); ai(Direction.axisStepOrder(v).get(1) == Direction.Axis.Z ? 1 : 0);
      }

      o.close();
      System.out.println("GenMath: " + o.count + " cases");
   }
}
