package golem.rec;

import com.mojang.blaze3d.platform.InputConstants;
import com.mojang.blaze3d.platform.Window;
import golem.rec.Tape.Buf;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import io.netty.channel.ChannelFutureListener;
import io.netty.channel.ChannelHandlerContext;
import java.lang.reflect.Field;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.IdentityHashMap;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import net.minecraft.SharedConstants;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.Options;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.client.input.MouseButtonInfo;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.network.Connection;
import net.minecraft.network.PacketListener;
import net.minecraft.network.PacketProcessor;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.protocol.BundlePacket;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.network.protocol.handshake.HandshakeProtocols;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.EntityHitResult;
import net.minecraft.world.phys.HitResult;
import net.minecraft.world.phys.Vec3;

/**
 * Hook bodies called from the instrumented vanilla methods (see {@link Agent}). They only observe:
 * nothing here changes game state, sends packets or alters timing (beyond the nanoseconds it takes
 * to append to the tape). The one exception is {@link Driver}, which injects scripted input through
 * the GLFW-callback-level handlers, and is only active when -Dgolem.script is set.
 */
public final class Hooks {
    private Hooks() {}

    static final Tape TAPE;
    static final Driver DRIVER;
    static Thread mainThread;
    static long tick;
    static long frame;
    static boolean metaWritten;

    static {
        Tape t = null;
        String path = System.getProperty("golem.tape");
        if (path != null) {
            try {
                t = new Tape(path);
            } catch (Exception e) {
                System.err.println("[golem-rec] cannot open tape " + path + ": " + e);
                Runtime.getRuntime().halt(98);
            }
        }
        TAPE = t;
        Driver d = null;
        String script = System.getProperty("golem.script");
        if (script != null) {
            try {
                d = new Driver(Path.of(script));
            } catch (Exception e) {
                System.err.println("[golem-rec] cannot load script " + script + ": " + e);
                e.printStackTrace();
                Runtime.getRuntime().halt(98);
            }
        }
        DRIVER = d;
        if (TAPE != null) Runtime.getRuntime().addShutdownHook(new Thread(TAPE::close, "golem-tape-close"));
    }

    static void fail(String where, Throwable t) {
        System.err.println("[golem-rec] hook " + where + " failed: " + t);
        t.printStackTrace();
        note("hook-error " + where + ": " + t);
    }

    static void note(String text) {
        if (TAPE == null) return;
        TAPE.write(Tape.NOTE, Tape.buf().str(text));
        TAPE.flush();
    }

    static Object priv(Object o, Class<?> c, String name) {
        try {
            Field f = FIELDS.computeIfAbsent(c.getName() + "#" + name, k -> {
                try {
                    Field x = c.getDeclaredField(name);
                    x.setAccessible(true);
                    return x;
                } catch (ReflectiveOperationException e) {
                    throw new RuntimeException(e);
                }
            });
            return f.get(o);
        } catch (IllegalAccessException e) {
            throw new RuntimeException(e);
        }
    }

    private static final Map<String, Field> FIELDS = new ConcurrentHashMap<>();

    // ------------------------------------------------------------------ frames and ticks

    public static void frameStart(Object mc, boolean advanceGameTime) {
        if (TAPE == null) return;
        try {
            if (mainThread == null) mainThread = Thread.currentThread();
            if (!metaWritten) writeMeta((Minecraft) mc);
            TAPE.write(Tape.FRAME_START, Tape.buf().varint(frame++).bool(advanceGameTime));
        } catch (Throwable t) {
            fail("frameStart", t);
        }
    }

    public static void tickStart(Object mc) {
        try {
            if (DRIVER != null) DRIVER.beforeTick((Minecraft) mc);
            if (TAPE != null) TAPE.write(Tape.TICK_START, Tape.buf().varint(tick));
        } catch (Throwable t) {
            fail("tickStart", t);
        }
    }

    public static void tickEnd(Object mcObj) {
        try {
            Minecraft mc = (Minecraft) mcObj;
            if (TAPE != null) {
                TAPE.write(Tape.TICK_END, Tape.buf().varint(tick));
                writeState(mc);
                TAPE.flush();
            }
            tick++;
            if (DRIVER != null) DRIVER.afterTick(mc);
        } catch (Throwable t) {
            fail("tickEnd", t);
        }
    }

    static void writeMeta(Minecraft mc) {
        metaWritten = true;
        List<String[]> kv = new ArrayList<>();
        var v = SharedConstants.getCurrentVersion();
        kv.add(new String[]{"tape.format", "1"});
        kv.add(new String[]{"recorder", "golem-rec javaagent (no mod loader; client brand is vanilla)"});
        kv.add(new String[]{"game.version", v.name()});
        kv.add(new String[]{"game.id", v.id()});
        kv.add(new String[]{"input.keyAux", Compat.keyAuxName()});
        kv.add(new String[]{"game.protocol", Integer.toString(v.protocolVersion())});
        kv.add(new String[]{"player.name", mc.getUser().getName()});
        kv.add(new String[]{"player.uuid", mc.getUser().getProfileId().toString()});
        Window w = mc.getWindow();
        kv.add(new String[]{"window.screenWidth", Integer.toString(w.getScreenWidth())});
        kv.add(new String[]{"window.screenHeight", Integer.toString(w.getScreenHeight())});
        kv.add(new String[]{"window.framebufferWidth", Integer.toString(w.getWidth())});
        kv.add(new String[]{"window.framebufferHeight", Integer.toString(w.getHeight())});
        kv.add(new String[]{"window.guiScale", Integer.toString(w.getGuiScale())});
        kv.add(new String[]{"window.guiScaledWidth", Integer.toString(w.getGuiScaledWidth())});
        kv.add(new String[]{"window.guiScaledHeight", Integer.toString(w.getGuiScaledHeight())});
        kv.add(new String[]{"window.focused", Boolean.toString(w.isFocused())});
        kv.add(new String[]{"time.wallMillis", Long.toString(System.currentTimeMillis())});
        kv.add(new String[]{"time.nanoTime", Long.toString(System.nanoTime())});
        kv.add(new String[]{"java.version", System.getProperty("java.version")});
        kv.add(new String[]{"os", System.getProperty("os.name") + " " + System.getProperty("os.arch")});
        Options o = mc.options;
        kv.add(new String[]{"opt.sensitivity", Double.toString(o.sensitivity().get())});
        kv.add(new String[]{"opt.invertMouseX", o.invertMouseX().get().toString()});
        kv.add(new String[]{"opt.invertMouseY", o.invertMouseY().get().toString()});
        kv.add(new String[]{"opt.mouseWheelSensitivity", Double.toString(o.mouseWheelSensitivity().get())});
        kv.add(new String[]{"opt.discreteMouseScroll", o.discreteMouseScroll().get().toString()});
        kv.add(new String[]{"opt.toggleCrouch", o.toggleCrouch().get().toString()});
        kv.add(new String[]{"opt.toggleSprint", o.toggleSprint().get().toString()});
        kv.add(new String[]{"opt.toggleAttack", o.toggleAttack().get().toString()});
        kv.add(new String[]{"opt.toggleUse", o.toggleUse().get().toString()});
        kv.add(new String[]{"opt.sprintWindow", o.sprintWindow().get().toString()});
        kv.add(new String[]{"opt.autoJump", o.autoJump().get().toString()});
        kv.add(new String[]{"opt.renderDistance", o.renderDistance().get().toString()});
        kv.add(new String[]{"opt.simulationDistance", o.simulationDistance().get().toString()});
        kv.add(new String[]{"opt.smoothCamera", Boolean.toString(o.smoothCamera)});
        kv.add(new String[]{"opt.operatorItemsTab", o.operatorItemsTab().get().toString()});
        kv.add(new String[]{"opt.clientInformation", o.buildPlayerInformation().toString()});
        for (KeyMapping k : o.keyMappings) kv.add(new String[]{"bind." + k.getName(), k.saveString()});
        try {
            Path opts = mc.gameDirectory.toPath().resolve("options.txt");
            if (Files.exists(opts)) kv.add(new String[]{"options.txt", Files.readString(opts)});
        } catch (Exception e) {
            // not essential
        }
        for (String p : new String[]{"golem.script", "golem.label", "golem.world", "golem.seed"})
            if (System.getProperty(p) != null) kv.add(new String[]{p, System.getProperty(p)});
        if (DRIVER != null) kv.add(new String[]{"script.text", DRIVER.source});
        Buf b = Tape.buf().varint(kv.size());
        for (String[] e : kv) b.str(e[0]).str(e[1]);
        TAPE.write(Tape.META, b);
    }

    static long mix(long h, long v) {
        h ^= v;
        h *= 0x100000001b3L;
        return h;
    }

    /** Stable across runs: FNV-1a over the stack's network encoding (ItemStack.OPTIONAL_STREAM_CODEC). */
    static long stackHash(long h, ItemStack st, net.minecraft.core.RegistryAccess access) {
        if (st.isEmpty()) return mix(h, 0);
        ByteBuf buf = Unpooled.buffer(32);
        try {
            ItemStack.OPTIONAL_STREAM_CODEC.encode(new net.minecraft.network.RegistryFriendlyByteBuf(buf, access), st);
            int n = buf.readableBytes();
            for (int i = 0; i < n; i++) h = mix(h, buf.getByte(i) & 0xff);
            return mix(h, 0x100 + n);
        } catch (Throwable t) {
            return mix(h, 0xbad);
        } finally {
            buf.release();
        }
    }

    static long menuHash(AbstractContainerMenu menu, net.minecraft.core.RegistryAccess access) {
        long h = 0xcbf29ce484222325L;
        for (Slot s : menu.slots) h = stackHash(h, s.getItem(), access);
        return h;
    }

    static void writeState(Minecraft mc) {
        LocalPlayer p = mc.player;
        Buf b = Tape.buf().varint(tick);
        if (p == null) {
            TAPE.write(Tape.STATE, b.u8(0));
            return;
        }
        b.u8(1);
        b.f64(p.getX()).f64(p.getY()).f64(p.getZ());
        Vec3 d = p.getDeltaMovement();
        b.f64(d.x).f64(d.y).f64(d.z);
        b.f32(p.getYRot()).f32(p.getXRot());
        Screen screen = Compat.screen(mc);
        long f = 0;
        f |= p.onGround() ? 1 : 0;
        f |= p.horizontalCollision ? 1 << 1 : 0;
        f |= p.verticalCollision ? 1 << 2 : 0;
        f |= p.isSprinting() ? 1 << 3 : 0;
        f |= p.isShiftKeyDown() ? 1 << 4 : 0;
        f |= p.isCrouching() ? 1 << 5 : 0;
        f |= p.isSwimming() ? 1 << 6 : 0;
        f |= p.isFallFlying() ? 1 << 7 : 0;
        f |= p.isUsingItem() ? 1 << 8 : 0;
        f |= p.isInWater() ? 1 << 9 : 0;
        f |= p.isInLava() ? 1 << 10 : 0;
        f |= p.onClimbable() ? 1 << 11 : 0;
        f |= p.getAbilities().flying ? 1 << 12 : 0;
        f |= p.isPassenger() ? 1 << 13 : 0;
        f |= p.minorHorizontalCollision ? 1 << 14 : 0;
        f |= p.isDeadOrDying() ? 1 << 15 : 0;
        f |= mc.mouseHandler.isMouseGrabbed() ? 1 << 16 : 0;
        f |= screen != null ? 1 << 17 : 0;
        f |= mc.isWindowActive() ? 1 << 18 : 0;
        b.varint(f);
        b.u8(p.getPose().ordinal());
        b.u8(mc.gameMode == null ? 0 : mc.gameMode.getPlayerMode().getId() + 1);
        var in = p.input.keyPresses;
        b.u8((in.forward() ? 1 : 0) | (in.backward() ? 2 : 0) | (in.left() ? 4 : 0) | (in.right() ? 8 : 0)
                | (in.jump() ? 16 : 0) | (in.shift() ? 32 : 0) | (in.sprint() ? 64 : 0));
        b.varint(p.getInventory().getSelectedSlot());
        b.f32(p.getHealth()).varint(p.getFoodData().getFoodLevel()).f32(p.getFoodData().getSaturationLevel());
        b.f64(p.fallDistance);
        Entity vehicle = p.getVehicle();
        b.zigzag(vehicle == null ? -1 : vehicle.getId());
        HitResult hit = mc.hitResult;
        if (hit == null) {
            b.u8(0);
        } else if (hit instanceof BlockHitResult bh && hit.getType() == HitResult.Type.BLOCK) {
            BlockPos pos = bh.getBlockPos();
            b.u8(2).zigzag(pos.getX()).zigzag(pos.getY()).zigzag(pos.getZ()).u8(bh.getDirection().ordinal()).bool(bh.isInside());
            vec(b, hit.getLocation());
        } else if (hit instanceof EntityHitResult eh) {
            b.u8(3).varint(eh.getEntity().getId());
            vec(b, hit.getLocation());
        } else {
            b.u8(1);
            vec(b, hit.getLocation());
        }
        AbstractContainerMenu menu = p.containerMenu;
        b.zigzag(menu.containerId).varint(menu.getStateId());
        var access = p.registryAccess();
        b.i64(menuHash(p.inventoryMenu, access));
        b.i64(menu == p.inventoryMenu ? 0 : menuHash(menu, access));
        ItemStack carried = menu.getCarried();
        b.i32((int) stackHash(0xcbf29ce484222325L, carried, access)).varint(carried.getCount());
        b.zigzag(p.getId());
        b.varint(p.experienceLevel).f32(p.experienceProgress);
        TAPE.write(Tape.STATE, b);
    }

    static void vec(Buf b, Vec3 v) {
        b.f64(v.x).f64(v.y).f64(v.z);
    }

    // ------------------------------------------------------------------ packets

    static int stateId(String id) {
        return switch (id) {
            case "handshake" -> 0;
            case "status" -> 1;
            case "login" -> 2;
            case "configuration" -> 3;
            case "play" -> 4;
            default -> 255;
        };
    }

    static final Map<Object, Integer> CONN_IDS = java.util.Collections.synchronizedMap(new IdentityHashMap<>());
    static final Map<Object, ProtocolInfo<?>> OUTBOUND = java.util.Collections.synchronizedMap(new IdentityHashMap<>());
    /** Decoded inbound packet -> its raw frame (varint id + body). */
    static final Map<Object, byte[]> FRAMES = java.util.Collections.synchronizedMap(new IdentityHashMap<>());
    /** Outbound packet -> the (seq, bytes) recorded at send time, for cross-checking against the real encoder. */
    static final Map<Object, ArrayDeque<Object[]>> SENT = new IdentityHashMap<>();
    static volatile byte[] delimiterFrame;
    static long outSeq;
    static long lastEncodedSeq = -1;

    static int connId(Object conn) {
        return CONN_IDS.computeIfAbsent(conn, k -> CONN_IDS.size());
    }

    static boolean offThread() {
        return Thread.currentThread() != mainThread;
    }

    /** What the netty thread is handling right now (packets whose handler runs off the main thread). */
    static final class Pending {
        Packet<?> packet;
        PacketListener listener;
        Object conn;
        boolean deferred;
    }

    static final ThreadLocal<Pending> PENDING = ThreadLocal.withInitial(Pending::new);
    static final ThreadLocal<byte[]> DECODING = new ThreadLocal<>();

    public static void decodeEnter(Object decoder, ChannelHandlerContext ctx, ByteBuf in, List<Object> out) {
        if (TAPE == null) return;
        try {
            byte[] frame = new byte[in.readableBytes()];
            in.getBytes(in.readerIndex(), frame);
            DECODING.set(frame);
        } catch (Throwable t) {
            fail("decodeEnter", t);
        }
    }

    public static void decodeExit(Object decoder, ChannelHandlerContext ctx, ByteBuf in, List<Object> out) {
        if (TAPE == null) return;
        try {
            byte[] frame = DECODING.get();
            DECODING.remove();
            if (frame == null || out.isEmpty()) return;
            Object packet = out.get(out.size() - 1);
            FRAMES.put(packet, frame);
            if (delimiterFrame == null && packet.getClass().getSimpleName().equals("ClientboundBundleDelimiterPacket")) delimiterFrame = frame;
        } catch (Throwable t) {
            fail("decodeExit", t);
        }
    }

    static void packetIn(Object conn, PacketListener listener, Packet<?> packet, int flags) {
        byte[] frame = FRAMES.remove(packet);
        if (frame == null) {
            note("packet-in without frame: " + packet.getClass().getName());
            return;
        }
        packetInRaw(conn, listener, frame, flags);
    }

    static void packetInRaw(Object conn, PacketListener listener, byte[] frame, int flags) {
        if (offThread()) flags |= 1;
        if (conn == null) conn = connOf(listener);
        Buf b = Tape.buf().varint(conn == null ? 0 : connId(conn)).u8(stateId(listener.protocol().id())).u8(flags);
        b.raw(frame, 0, frame.length);
        TAPE.write(Tape.PACKET_IN, b);
    }

    static void flushPending() {
        Pending p = PENDING.get();
        if (p.packet != null && !p.deferred) {
            Packet<?> packet = p.packet;
            p.packet = null;
            packetIn(p.conn, p.listener, packet, 0);
        }
        p.packet = null;
    }

    /** Netty thread: a packet is about to be dispatched to its handler. */
    public static void readEnter(Object conn, ChannelHandlerContext ctx, Packet<?> packet) {
        if (TAPE == null) return;
        try {
            Connection c = (Connection) conn;
            if (c.getReceiving() != PacketFlow.CLIENTBOUND) return;
            flushPending();
            PacketListener l = c.getPacketListener();
            if (l == null || !ctx.channel().isOpen() || !l.shouldHandleMessage(packet)) {
                FRAMES.remove(packet);
                return;
            }
            Pending p = PENDING.get();
            p.packet = packet;
            p.listener = l;
            p.conn = conn;
            p.deferred = false;
        } catch (Throwable t) {
            fail("readEnter", t);
        }
    }

    /** Netty thread: the handler returned. If it never deferred to the main thread, it ran right here. */
    public static void readExit(Object conn, ChannelHandlerContext ctx, Packet<?> packet) {
        if (TAPE == null) return;
        try {
            flushPending();
        } catch (Throwable t) {
            fail("readExit", t);
        }
    }

    // Bundle currently being handled on the main thread.
    static Iterator<? extends Packet<?>> bundleIter;
    static PacketListener bundleListener;

    static Object connOf(PacketListener l) {
        for (Class<?> c = l.getClass(); c != null && c != Object.class; c = c.getSuperclass()) {
            try {
                c.getDeclaredField("connection");
            } catch (NoSuchFieldException e) {
                continue;
            }
            Object v = priv(l, c, "connection");
            if (v instanceof Connection) return v;
        }
        return null;
    }

    public static void ensure(Packet<?> packet, PacketListener listener, PacketProcessor processor) {
        if (TAPE == null) return;
        try {
            if (listener.flow() != PacketFlow.CLIENTBOUND) return;
            if (!processor.isSameThread()) {
                Pending p = PENDING.get();
                if (p.packet == packet) p.deferred = true;
                return;
            }
            Object conn = connOf(listener);
            if (bundleIter != null) {
                // a sub-packet of the bundle being handled: emit it (and any earlier ones whose handlers
                // never called ensureRunningOnSameThread) in bundle order
                while (bundleIter.hasNext()) {
                    Packet<?> sub = bundleIter.next();
                    packetIn(conn, listener, sub, 2);
                    if (sub == packet) return;
                }
                bundleIter = null;
            }
            if (packet instanceof BundlePacket<?> bundle) {
                FRAMES.remove(packet);
                byte[] delim = delimiterFrame;
                if (delim != null) packetInRaw(conn, listener, delim, 4);
                bundleIter = bundle.subPackets().iterator();
                bundleListener = listener;
                return;
            }
            packetIn(conn, listener, packet, 0);
        } catch (Throwable t) {
            fail("ensure", t);
        }
    }

    public static void bundleEnd(Object listener, net.minecraft.network.protocol.game.ClientboundBundlePacket bundle) {
        if (TAPE == null) return;
        try {
            if (offThread() || bundleIter == null) return;
            PacketListener l = (PacketListener) listener;
            Object conn = connOf(l);
            while (bundleIter.hasNext()) packetIn(conn, l, bundleIter.next(), 2);
            bundleIter = null;
            byte[] delim = delimiterFrame;
            if (delim != null) packetInRaw(conn, l, delim, 4);
        } catch (Throwable t) {
            fail("bundleEnd", t);
        }
    }

    public static void outboundProtocol(Object conn, ProtocolInfo<?> info) {
        if (TAPE == null) return;
        if (((Connection) conn).getReceiving() != PacketFlow.CLIENTBOUND) return;
        OUTBOUND.put(conn, info);
    }

    @SuppressWarnings({"unchecked", "rawtypes"})
    public static void sendPacket(Object conn, Packet<?> packet, ChannelFutureListener listener, boolean flush) {
        if (TAPE == null) return;
        try {
            if (((Connection) conn).getReceiving() != PacketFlow.CLIENTBOUND) return;
            flushPending();
            ProtocolInfo info = OUTBOUND.get(conn);
            if (info == null) info = HandshakeProtocols.SERVERBOUND;
            ByteBuf buf = Unpooled.buffer(64);
            byte[] bytes;
            try {
                info.codec().encode(buf, packet);
                bytes = new byte[buf.readableBytes()];
                buf.readBytes(bytes);
            } catch (Throwable t) {
                note("encode-at-send failed for " + packet.getClass().getName() + ": " + t);
                bytes = new byte[0];
            } finally {
                buf.release();
            }
            int flags = offThread() ? 1 : 0;
            synchronized (SENT) {
                long seq = outSeq++;
                Buf b = Tape.buf().varint(connId(conn)).u8(stateId(info.id().id())).u8(flags).varint(seq);
                b.raw(bytes, 0, bytes.length);
                TAPE.write(Tape.PACKET_OUT, b);
                SENT.computeIfAbsent(packet, k -> new ArrayDeque<>()).add(new Object[]{seq, bytes});
            }
        } catch (Throwable t) {
            fail("sendPacket", t);
        }
    }

    /** Netty thread: the real encoder produced the wire bytes. Cross-check them with what we recorded. */
    public static void encoded(Object encoder, ChannelHandlerContext ctx, Packet<?> packet, ByteBuf out) {
        if (TAPE == null) return;
        try {
            Object[] rec;
            synchronized (SENT) {
                ArrayDeque<Object[]> q = SENT.get(packet);
                if (q == null) return; // not a client connection we track
                rec = q.poll();
                if (q.isEmpty()) SENT.remove(packet);
            }
            if (rec == null) return;
            long seq = (Long) rec[0];
            byte[] expect = (byte[]) rec[1];
            byte[] actual = new byte[out.readableBytes()];
            out.getBytes(out.readerIndex(), actual);
            if (!java.util.Arrays.equals(expect, actual))
                note("encode-mismatch seq=" + seq + " " + packet.getClass().getName() + " recorded=" + hex(expect) + " wire=" + hex(actual));
            if (seq < lastEncodedSeq) note("wire-reorder seq=" + seq + " after=" + lastEncodedSeq + " " + packet.getClass().getName());
            else lastEncodedSeq = seq;
        } catch (Throwable t) {
            fail("encoded", t);
        }
    }

    static String hex(byte[] b) {
        StringBuilder s = new StringBuilder();
        for (int i = 0; i < Math.min(b.length, 64); i++) s.append(String.format("%02x", b[i]));
        if (b.length > 64) s.append("..(").append(b.length).append(")");
        return s.toString();
    }

    // ------------------------------------------------------------------ input

    static final int IN_KEY = 0, IN_CHAR = 1, IN_BUTTON = 2, IN_MOVE = 3, IN_SCROLL = 4, IN_TURN = 5, IN_FOCUS = 6,
            IN_CHAT = 7, IN_COMMAND = 8, IN_UNATTENDED_COMMAND = 9;

    public static void keyPress(Object handler, long window, int action, KeyEvent event) {
        if (TAPE == null) return;
        try {
            Minecraft mc = Minecraft.getInstance();
            if (window != mc.getWindow().handle()) return;
            List<String> names = new ArrayList<>();
            for (KeyMapping k : mc.options.keyMappings) if (k.matches(event)) names.add(k.getName());
            Buf b = Tape.buf().u8(IN_KEY).u8(action).zigzag(event.key()).zigzag(Compat.keyAux(event)).varint(event.modifiers())
                    .bool(Compat.screen(mc) != null).varint(names.size());
            for (String n : names) b.str(n);
            TAPE.write(Tape.INPUT, b);
        } catch (Throwable t) {
            fail("keyPress", t);
        }
    }

    public static void charTyped(Object handler, long window, CharacterEvent event) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_CHAR).varint(event.codepoint()));
    }

    public static void mouseButton(Object handler, long window, MouseButtonInfo info, int action) {
        if (TAPE == null) return;
        try {
            Minecraft mc = Minecraft.getInstance();
            if (window != mc.getWindow().handle()) return;
            List<String> names = new ArrayList<>();
            MouseButtonEvent ev = new MouseButtonEvent(0, 0, info);
            for (KeyMapping k : mc.options.keyMappings) if (k.matchesMouse(ev)) names.add(k.getName());
            Buf b = Tape.buf().u8(IN_BUTTON).u8(action).varint(info.button()).varint(info.modifiers())
                    .f64(mc.mouseHandler.xpos()).f64(mc.mouseHandler.ypos()).bool(Compat.screen(mc) != null).varint(names.size());
            for (String n : names) b.str(n);
            // the clock onButton reads Util.getMillis() from (double clicks: 250 ms)
            b.i64(net.minecraft.util.Util.getNanos());
            TAPE.write(Tape.INPUT, b);
        } catch (Throwable t) {
            fail("mouseButton", t);
        }
    }

    public static void mouseMove(Object handler, long window, double x, double y) {
        if (TAPE == null) return;
        try {
            Minecraft mc = Minecraft.getInstance();
            if (window != mc.getWindow().handle()) return;
            boolean ignoreFirst = (Boolean) priv(handler, net.minecraft.client.MouseHandler.class, "ignoreFirstMove");
            int flags = (mc.mouseHandler.isMouseGrabbed() ? 1 : 0) | (ignoreFirst ? 2 : 0) | (mc.isWindowActive() ? 4 : 0);
            TAPE.write(Tape.INPUT, Tape.buf().u8(IN_MOVE).f64(x).f64(y).u8(flags));
        } catch (Throwable t) {
            fail("mouseMove", t);
        }
    }

    public static void mouseMoveRel(Object handler, long window, double x, double y, double xrel, double yrel) {
        if (TAPE == null) return;
        try {
            Minecraft mc = Minecraft.getInstance();
            if (window == 0 || window != mc.getWindow().handle()) return;
            boolean ignoreFirst = (Boolean) priv(handler, net.minecraft.client.MouseHandler.class, "ignoreFirstMove");
            int flags = (mc.mouseHandler.isMouseGrabbed() ? 1 : 0) | (ignoreFirst ? 2 : 0) | (mc.isWindowActive() ? 4 : 0);
            TAPE.write(Tape.INPUT, Tape.buf().u8(10).f64(x).f64(y).f64(xrel).f64(yrel).u8(flags));
        } catch (Throwable t) {
            fail("mouseMoveRel", t);
        }
    }

    public static void windowFocusSdl(Object window, boolean focused) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_FOCUS).bool(focused));
    }

    public static void mouseScroll(Object handler, long window, double dx, double dy) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_SCROLL).f64(dx).f64(dy));
    }

    /** The accumulated mouse delta vanilla is about to turn the player by (once per frame, when grabbed). */
    public static void turnPlayer(Object handler, double mousea) {
        if (TAPE == null) return;
        try {
            double dx = (Double) priv(handler, net.minecraft.client.MouseHandler.class, "accumulatedDX");
            double dy = (Double) priv(handler, net.minecraft.client.MouseHandler.class, "accumulatedDY");
            Minecraft mc = Minecraft.getInstance();
            boolean smooth = mc.options.smoothCamera;
            if (dx == 0.0 && dy == 0.0 && !smooth) return;
            boolean scoping = mc.options.getCameraType().isFirstPerson() && mc.player != null && mc.player.isScoping();
            TAPE.write(Tape.INPUT, Tape.buf().u8(IN_TURN).f64(dx).f64(dy).f64(mousea).u8((smooth ? 1 : 0) | (scoping ? 2 : 0)));
        } catch (Throwable t) {
            fail("turnPlayer", t);
        }
    }

    public static void windowFocus(Object window, long handle, boolean focused) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_FOCUS).bool(focused));
    }

    public static void sendChat(Object listener, String text) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_CHAT).str(text));
    }

    public static void sendCommand(Object listener, String command) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_COMMAND).str(command));
    }

    public static void sendUnattendedCommand(Object listener, String command, Screen after) {
        if (TAPE == null) return;
        TAPE.write(Tape.INPUT, Tape.buf().u8(IN_UNATTENDED_COMMAND).str(command));
    }

    // ------------------------------------------------------------------ gui

    /** 26.1.x has Minecraft.setScreen only; 26.2+ moved it to Gui.setScreen (Minecraft.setScreen delegates). */
    static final boolean GUI_HAS_SET_SCREEN = guiHasSetScreen();

    static boolean guiHasSetScreen() {
        try {
            Class.forName("net.minecraft.client.gui.Gui", false, Hooks.class.getClassLoader()).getDeclaredMethod("setScreen", Screen.class);
            return true;
        } catch (Throwable t) {
            return false;
        }
    }

    public static void setScreenMc(Object mc, Screen screen) {
        if (!GUI_HAS_SET_SCREEN) setScreen(mc, screen);
    }

    public static void setScreen(Object gui, Screen screen) {
        if (TAPE == null) return;
        try {
            int container = -1;
            if (screen instanceof AbstractContainerScreen<?> acs) container = acs.getMenu().containerId;
            String title = "";
            try {
                if (screen != null) title = screen.getTitle().getString();
            } catch (Throwable t) {
                // title is informational
            }
            TAPE.write(Tape.GUI, Tape.buf().u8(0).str(screen == null ? "" : screen.getClass().getName()).zigzag(container).str(title));
        } catch (Throwable t) {
            fail("setScreen", t);
        }
    }

    static void action(String name, long[] ints, String... strings) {
        if (TAPE == null) return;
        Buf b = Tape.buf().u8(1).str(name).varint(ints.length);
        for (long i : ints) b.zigzag(i);
        b.varint(strings.length);
        for (String s : strings) b.str(s);
        TAPE.write(Tape.GUI, b);
    }

    public static void containerInput(Object gm, int containerId, int slot, int button, net.minecraft.world.inventory.ContainerInput input,
                                      net.minecraft.world.entity.player.Player player) {
        action("containerInput", new long[]{containerId, slot, button, input.ordinal()}, input.name());
    }

    public static void inventoryButtonClick(Object gm, int containerId, int buttonId) {
        action("inventoryButtonClick", new long[]{containerId, buttonId});
    }

    public static void placeRecipe(Object gm, int containerId, net.minecraft.world.item.crafting.display.RecipeDisplayId recipe, boolean max) {
        action("placeRecipe", new long[]{containerId, recipe.index(), max ? 1 : 0});
    }

    public static void creativeItemAdd(Object gm, ItemStack stack, int slot) {
        action("creativeItemAdd", new long[]{slot, stack.getCount(), ItemStack.hashItemAndComponents(stack)}, stack.toString());
    }

    public static void creativeItemDrop(Object gm, ItemStack stack) {
        action("creativeItemDrop", new long[]{stack.getCount(), ItemStack.hashItemAndComponents(stack)}, stack.toString());
    }

    public static void pickItemFromBlock(Object gm, BlockPos pos, boolean includeData) {
        action("pickItemFromBlock", new long[]{pos.getX(), pos.getY(), pos.getZ(), includeData ? 1 : 0});
    }

    public static void pickItemFromEntity(Object gm, Entity entity, boolean includeData) {
        action("pickItemFromEntity", new long[]{entity.getId(), includeData ? 1 : 0});
    }

    public static void slotStateChanged(Object gm, int slot, int containerId, boolean state) {
        action("slotStateChanged", new long[]{slot, containerId, state ? 1 : 0});
    }

    public static void releaseUsingItem(Object gm, net.minecraft.world.entity.player.Player player) {
        action("releaseUsingItem", new long[]{});
    }

    public static void anvilName(Object screen, String name) {
        action("anvilName", new long[]{}, name);
    }

    public static void merchantSelect(Object screen) {
        try {
            action("merchantSelect", new long[]{(Integer) priv(screen, net.minecraft.client.gui.screens.inventory.MerchantScreen.class, "shopItem")});
        } catch (Throwable t) {
            action("merchantSelect", new long[]{});
        }
    }

    public static void signDone(Object screen) {
        try {
            String[] lines = (String[]) priv(screen, net.minecraft.client.gui.screens.inventory.AbstractSignEditScreen.class, "messages");
            action("signDone", new long[]{}, lines);
        } catch (Throwable t) {
            action("signDone", new long[]{});
        }
    }

    public static void bookSave(Object screen) {
        action("bookSave", new long[]{});
    }

    public static void bookSign(Object screen) {
        action("bookSign", new long[]{});
    }

    public static void respawn(Object player) {
        action("respawn", new long[]{});
    }

    /** PackConfirmScreen answered: DownloadedPackSource.allowServerPacks / rejectServerPacks. */
    public static void packPromptAllow() {
        action("packPrompt", new long[]{1});
    }

    public static void packPromptReject() {
        action("packPrompt", new long[]{0});
    }

    // ------------------------------------------------------------------ marks

    /** A named moment in the client that no packet or input shows. flags bit 0: not on the main thread. */
    static void mark(String name) {
        if (TAPE == null) return;
        TAPE.write(Tape.MARK, Tape.buf().str(name).u8(offThread() ? 1 : 0));
    }

    /** LevelLoadTracker.loadingPacketsReceived: the tracker starts waiting for the player's chunk section. */
    public static void loadingPacketsReceived() {
        mark("loadingPacketsReceived");
    }

    /** The Runnable from LevelLoadTracker.getPlayerCompiledSectionCallback ran: the renderer compiled that section. */
    public static void playerSectionCompiled() {
        mark("playerSectionCompiled");
    }

    /** Called by the driver when the script is finished (or failed). */
    static void end(String reason) {
        if (TAPE == null) return;
        TAPE.write(Tape.END, Tape.buf().str(reason));
        TAPE.flush();
    }
}
