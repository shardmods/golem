package golem.rec;

import java.io.BufferedOutputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

/** Append-only tape writer. Format: recorder/TAPE.md. */
final class Tape {
    static final int META = 0, FRAME_START = 1, TICK_START = 2, TICK_END = 3, PACKET_IN = 4, PACKET_OUT = 5,
            INPUT = 6, STATE = 7, GUI = 8, NOTE = 9, END = 10, MARK = 11;
    static final byte[] MAGIC = "GOLEMTP1".getBytes(StandardCharsets.US_ASCII);

    /** Growable little-endian buffer with LEB128 varints. */
    static final class Buf {
        byte[] a = new byte[256];
        int n;

        Buf reset() {
            n = 0;
            return this;
        }

        void need(int k) {
            if (n + k > a.length) a = java.util.Arrays.copyOf(a, Math.max(a.length * 2, n + k));
        }

        Buf u8(int v) {
            need(1);
            a[n++] = (byte) v;
            return this;
        }

        Buf bool(boolean v) {
            return u8(v ? 1 : 0);
        }

        Buf varint(long v) {
            need(10);
            while ((v & ~0x7FL) != 0) {
                a[n++] = (byte) ((v & 0x7F) | 0x80);
                v >>>= 7;
            }
            a[n++] = (byte) v;
            return this;
        }

        Buf zigzag(long v) {
            return varint((v << 1) ^ (v >> 63));
        }

        Buf i32(int v) {
            need(4);
            for (int i = 0; i < 4; i++) a[n++] = (byte) (v >>> (8 * i));
            return this;
        }

        Buf i64(long v) {
            need(8);
            for (int i = 0; i < 8; i++) a[n++] = (byte) (v >>> (8 * i));
            return this;
        }

        Buf f64(double v) {
            return i64(Double.doubleToRawLongBits(v));
        }

        Buf f32(float v) {
            return i32(Float.floatToRawIntBits(v));
        }

        Buf str(String s) {
            byte[] b = (s == null ? "" : s).getBytes(StandardCharsets.UTF_8);
            varint(b.length);
            return raw(b, 0, b.length);
        }

        Buf raw(byte[] b, int off, int len) {
            need(len);
            System.arraycopy(b, off, a, n, len);
            n += len;
            return this;
        }
    }

    private static final ThreadLocal<Buf> BUFS = ThreadLocal.withInitial(Buf::new);

    static Buf buf() {
        return BUFS.get().reset();
    }

    private final OutputStream out;
    private final Buf head = new Buf();
    private long last;
    private boolean closed;
    long records;

    Tape(String path) throws IOException {
        out = new BufferedOutputStream(new FileOutputStream(path), 1 << 16);
        out.write(MAGIC);
        last = System.nanoTime();
    }

    /** Writes one record. The timestamp is taken under the lock, so file order == time order. */
    synchronized void write(int tag, Buf body) {
        if (closed) return;
        long now = System.nanoTime();
        long dt = Math.max(0, now - last);
        last = now;
        head.reset().varint(dt);
        int len = head.n + body.n;
        try {
            Buf h = head;
            int dtLen = h.n;
            byte[] dtBytes = java.util.Arrays.copyOf(h.a, dtLen);
            h.reset().varint(tag).varint(len);
            out.write(h.a, 0, h.n);
            out.write(dtBytes, 0, dtLen);
            out.write(body.a, 0, body.n);
            records++;
        } catch (IOException e) {
            closed = true;
            System.err.println("[golem-rec] tape write failed: " + e);
        }
    }

    synchronized void flush() {
        try {
            out.flush();
        } catch (IOException e) {
            // nothing useful to do
        }
    }

    synchronized void close() {
        if (closed) return;
        flush();
        closed = true;
        try {
            out.close();
        } catch (IOException e) {
            // ignore
        }
    }
}
