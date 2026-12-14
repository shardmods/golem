/** Analysis tool: how does HotSpot's Math.cos intrinsic compare to StrictMath (fdlibm) on the
 *  domain LivingEntity.updateFallFlyingMovement uses (float radians promoted to double)? */
public final class CosCheck {
   public static void main(final String[] a) {
      float lim = 1.5708F * 1.01F;
      long n = 0, diff = 0;
      int shown = 0;
      for (float x = 0.0F; x <= lim; x = Math.nextUp(x)) {
         double m = Math.cos(x);
         double s = StrictMath.cos(x);
         n++;
         if (Double.doubleToRawLongBits(m) != Double.doubleToRawLongBits(s)) {
            diff++;
            if (shown++ < 5) {
               System.out.println(Float.floatToRawIntBits(x) + " " + m + " " + s);
            }
         }
         double mn = Math.cos(-x);
         if (Double.doubleToRawLongBits(mn) != Double.doubleToRawLongBits(m)) {
            System.out.println("asymmetric at " + x);
         }
      }
      System.out.println("floats=" + n + " Math.cos!=StrictMath.cos: " + diff);
      // xRot degrees domain: float degrees * DEG_TO_RAD (float mul)
      long n2 = 0, d2 = 0;
      for (float deg = 0.0F; deg <= 90.0F; deg = Math.nextUp(deg)) {
         float r = deg * (float)(Math.PI / 180.0);
         n2++;
         if (Double.doubleToRawLongBits(Math.cos(r)) != Double.doubleToRawLongBits(StrictMath.cos(r))) {
            d2++;
         }
      }
      System.out.println("degrees floats=" + n2 + " diffs: " + d2);
   }
}
