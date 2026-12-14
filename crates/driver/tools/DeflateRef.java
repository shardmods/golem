import java.io.*;
import java.util.zip.Deflater;

/**
 * Reference for the compression byte-identity check: deflates each sample exactly as vanilla's
 * {@code net.minecraft.network.CompressionEncoder} does (one reused {@code new Deflater()},
 * setInput / finish / deflate into an 8192 byte buffer until finished / reset).
 *
 *   java DeflateRef.java samples.bin out.bin
 *
 * samples.bin: u32 count, then count x (u32 length, bytes), big-endian.
 * out.bin:     the same layout with the deflated bytes.
 */
public class DeflateRef {
    public static void main(String[] args) throws IOException {
        try (DataInputStream in = new DataInputStream(new BufferedInputStream(new FileInputStream(args[0])));
             DataOutputStream out = new DataOutputStream(new BufferedOutputStream(new FileOutputStream(args[1])))) {
            int n = in.readInt();
            out.writeInt(n);
            byte[] encodeBuf = new byte[8192];
            Deflater deflater = new Deflater();
            for (int i = 0; i < n; i++) {
                byte[] input = new byte[in.readInt()];
                in.readFully(input);
                ByteArrayOutputStream packet = new ByteArrayOutputStream();
                deflater.setInput(input, 0, input.length);
                deflater.finish();
                while (!deflater.finished()) {
                    int written = deflater.deflate(encodeBuf);
                    packet.write(encodeBuf, 0, written);
                }
                deflater.reset();
                out.writeInt(packet.size());
                packet.writeTo(out);
            }
        }
        System.err.println("java " + System.getProperty("java.version") + " " + System.getProperty("java.vendor") + " " + System.getProperty("os.name"));
    }
}
