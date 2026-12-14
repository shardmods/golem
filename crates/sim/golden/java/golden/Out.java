package golden;

import java.io.BufferedOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;

/** Little-endian binary writer for golden vector files. */
public final class Out implements AutoCloseable {
   private final OutputStream out;
   public long count;

   public Out(final Path path) throws IOException {
      Files.createDirectories(path.getParent());
      this.out = new BufferedOutputStream(new FileOutputStream(path.toFile()), 1 << 16);
   }

   /** gzip-compressed file when {@code gzip}. */
   public Out(final Path path, final boolean gzip) throws IOException {
      Files.createDirectories(path.getParent());
      OutputStream o = new FileOutputStream(path.toFile());
      this.out = gzip ? new BufferedOutputStream(new java.util.zip.GZIPOutputStream(o, 1 << 16), 1 << 16) : new BufferedOutputStream(o, 1 << 16);
   }

   /** In-memory (or any other) stream. */
   public Out(final OutputStream out) {
      this.out = out;
   }

   public void u8(final int v) {
      try {
         this.out.write(v & 0xFF);
      } catch (IOException e) {
         throw new RuntimeException(e);
      }
   }

   public void bool(final boolean v) {
      this.u8(v ? 1 : 0);
   }

   public void i32(final int v) {
      this.u8(v);
      this.u8(v >>> 8);
      this.u8(v >>> 16);
      this.u8(v >>> 24);
   }

   public void i64(final long v) {
      this.i32((int)v);
      this.i32((int)(v >>> 32));
   }

   public void f32(final float v) {
      this.i32(Float.floatToRawIntBits(v));
   }

   public void f64(final double v) {
      this.i64(Double.doubleToRawLongBits(v));
   }

   public void str(final String s) {
      byte[] b = s.getBytes(java.nio.charset.StandardCharsets.UTF_8);
      this.i32(b.length);
      for (byte x : b) {
         this.u8(x);
      }
   }

   @Override
   public void close() throws IOException {
      this.out.close();
   }
}
