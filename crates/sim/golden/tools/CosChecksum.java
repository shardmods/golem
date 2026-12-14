/**
 * Checksum of Math.cos (the HotSpot intrinsic) and StrictMath.cos over 100M pseudo-random float
 * arguments in [-1.6, 1.6] rad (elytra pitch domain). golem-math's tests hard-code the output
 * (crates/math/tests/cos_checksum.rs).
 */
public final class CosChecksum {
   public static void main(final String[] a) {
      long state = 0x9E3779B97F4A7C15L;
      long accMath = 0L, accStrict = 0L;
      long diff = 0L;
      for (int i = 0; i < 100_000_000; i++) {
         state = state * 6364136223846793005L + 1442695040888963407L;
         int v = (int)(state >>> 40) - (1 << 23);
         float f = v * (1.6F / 8388608.0F);
         long m = Double.doubleToRawLongBits(Math.cos(f));
         long s = Double.doubleToRawLongBits(StrictMath.cos(f));
         accMath = accMath * 31L + m;
         accStrict = accStrict * 31L + s;
         if (m != s) {
            diff++;
         }
      }
      System.out.println("os.arch=" + System.getProperty("os.arch") + " java=" + System.getProperty("java.version"));
      System.out.println("Math.cos checksum:       0x" + Long.toHexString(accMath));
      System.out.println("StrictMath.cos checksum: 0x" + Long.toHexString(accStrict));
      System.out.println("differing arguments: " + diff);
   }
}
