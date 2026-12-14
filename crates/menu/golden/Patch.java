// Clears ACC_ABSTRACT on the given class files, so that Unsafe.allocateInstance accepts subclasses
// of Level/Player that deliberately leave most abstract methods unimplemented.
import java.nio.file.Files;
import java.nio.file.Path;

public class Patch {
   public static void main(final String[] args) throws Exception {
      for (String a : args) {
         Path p = Path.of(a);
         byte[] b = Files.readAllBytes(p);
         int count = ((b[8] & 0xff) << 8) | (b[9] & 0xff);
         int pos = 10;
         for (int i = 1; i < count; i++) {
            int tag = b[pos] & 0xff;
            switch (tag) {
               case 1 -> pos += 3 + (((b[pos + 1] & 0xff) << 8) | (b[pos + 2] & 0xff));
               case 3, 4, 9, 10, 11, 12, 17, 18 -> pos += 5;
               case 5, 6 -> {
                  pos += 9;
                  i++;
               }
               case 7, 8, 16, 19, 20 -> pos += 3;
               case 15 -> pos += 4;
               default -> throw new IllegalStateException("bad constant pool tag " + tag);
            }
         }
         int flags = ((b[pos] & 0xff) << 8) | (b[pos + 1] & 0xff);
         flags &= ~0x0400;
         b[pos] = (byte)(flags >> 8);
         b[pos + 1] = (byte)flags;
         Files.write(p, b);
      }
   }
}
