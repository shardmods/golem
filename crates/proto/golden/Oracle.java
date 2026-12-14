import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.BufferedReader;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.lang.reflect.Modifier;
import java.lang.reflect.Proxy;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.*;
import java.util.stream.Stream;
import net.minecraft.SharedConstants;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.configuration.ConfigurationProtocols;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.network.protocol.handshake.HandshakeProtocols;
import net.minecraft.network.protocol.login.LoginProtocols;
import net.minecraft.network.protocol.status.StatusProtocols;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.PackRepository;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagLoader;

/**
 * Golden oracle: feeds candidate frames through the real game's protocol codecs.
 *
 * Input lines:  <state> <c2s|s2c> <label> <hex>
 * Output lines: <state> <flow> <label> <packet id name> <status> <hex re-encoded by the game> | <field dump>
 * status: ok | noncanonical (decoded fine, game encodes different bytes) | error:<message>
 *
 * It also writes <out>.constructed: packets built with the game's own constructors from
 * raw doubles (the lossy encoders: LpVec3 in interact, the float hit offset in use_item_on):
 *   interact <entityId> <hand> <x bits> <y bits> <z bits> <secondary> <hex>
 *   use_item_on <hand> <bx> <by> <bz> <direction> <x bits> <y bits> <z bits> <inside> <border> <sequence> <hex>
 *
 * Usage: java Oracle <candidates> <out> [--registries <out file>]
 */
public class Oracle {
   static RegistryAccess.Frozen registries;

   public static void main(String[] args) throws Exception {
      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();
      registries = loadRegistries();
      Map<String, ProtocolInfo<?>> protocols = new HashMap<>();
      protocols.put("handshake c2s", HandshakeProtocols.SERVERBOUND);
      protocols.put("status c2s", StatusProtocols.SERVERBOUND);
      protocols.put("status s2c", StatusProtocols.CLIENTBOUND);
      protocols.put("login c2s", LoginProtocols.SERVERBOUND);
      protocols.put("login s2c", LoginProtocols.CLIENTBOUND);
      protocols.put("configuration c2s", ConfigurationProtocols.SERVERBOUND);
      protocols.put("configuration s2c", ConfigurationProtocols.CLIENTBOUND);
      Object ctx = Proxy.newProxyInstance(Oracle.class.getClassLoader(), new Class<?>[]{GameProtocols.Context.class}, (p, m, a) -> Boolean.TRUE);
      protocols.put("play c2s", GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registries), (GameProtocols.Context)ctx));
      protocols.put("play s2c", GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(registries)));

      if (args.length >= 4 && args[2].equals("--registries")) {
         dumpRegistries(Path.of(args[3]));
      }
      constructed(protocols.get("play c2s"), Path.of(args[1] + ".constructed"));
      int ok = 0, bad = 0, noncanon = 0;
      try (BufferedReader in = Files.newBufferedReader(Path.of(args[0])); PrintWriter out = new PrintWriter(Files.newBufferedWriter(Path.of(args[1])))) {
         String line;
         while ((line = in.readLine()) != null) {
            if (line.isBlank() || line.startsWith("#")) continue;
            String[] p = line.split(" ");
            String state = p[0], flow = p[1], label = p[2], hex = p.length > 3 ? p[3] : "";
            ProtocolInfo<?> info = protocols.get(state + " " + flow);
            String name = "?", status, outHex = "", dump = "";
            try {
               ByteBuf buf = Unpooled.wrappedBuffer(HexFormat.of().parseHex(hex));
               Packet<?> packet = (Packet<?>)info.codec().decode(buf);
               name = packet.type().id().toString();
               if (buf.readableBytes() != 0) throw new IllegalStateException(buf.readableBytes() + " trailing bytes");
               ByteBuf o = Unpooled.buffer();
               encode(info, o, packet);
               byte[] ob = new byte[o.readableBytes()];
               o.readBytes(ob);
               outHex = HexFormat.of().formatHex(ob);
               status = outHex.equals(hex) ? "ok" : "noncanonical";
               try {
                  dump = dump(packet, 0);
               } catch (Throwable t) {
                  dump = "<dump failed: " + t + ">";
               }
               if (status.equals("ok")) ok++; else noncanon++;
            } catch (Throwable t) {
               Throwable c = t;
               while (c.getCause() != null && c.getCause() != c) c = c.getCause();
               status = "error:" + (t + " / " + c).replace(' ', '_').replace('\n', '_');
               bad++;
            }
            out.println(state + " " + flow + " " + label + " " + name + " " + status + " " + outHex + " | " + dump.replace('\n', ' '));
         }
      }
      System.out.println("oracle: ok=" + ok + " noncanonical=" + noncanon + " error=" + bad);
      System.out.flush();
      System.exit(0);
   }

   static String hexOf(ProtocolInfo<?> info, Packet<?> packet) {
      ByteBuf o = Unpooled.buffer();
      encode(info, o, packet);
      byte[] ob = new byte[o.readableBytes()];
      o.readBytes(ob);
      return HexFormat.of().formatHex(ob);
   }

   static String bits(double d) {
      return Long.toHexString(Double.doubleToRawLongBits(d));
   }

   static void constructed(ProtocolInfo<?> play, Path out) throws Exception {
      Random rnd = new Random(20261110L);
      double[] scales = {1.0e-6, 3.0e-5, 1.0e-3, 0.3, 0.99, 1.0, 1.01, 2.0, 3.0, 3.99, 4.0, 4.01, 7.5, 64.0, 1000.0, 1.0e6, 3.0e9, 1.7e10, 5.0e10};
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(out))) {
         for (int i = 0; i < 600; i++) {
            double s = scales[i % scales.length];
            double x = (rnd.nextDouble() * 2 - 1) * s, y = (rnd.nextDouble() * 2 - 1) * s, z = (rnd.nextDouble() * 2 - 1) * s;
            if (i % 7 == 0) x = 0.0;
            if (i % 11 == 0) y = Math.rint(y);
            if (i % 13 == 0) z = s;
            if (i == 5) x = Double.NaN;
            if (i == 6) { x = 0; y = 0; z = 0; }
            int id = rnd.nextInt(100000);
            net.minecraft.world.InteractionHand hand = i % 2 == 0 ? net.minecraft.world.InteractionHand.MAIN_HAND : net.minecraft.world.InteractionHand.OFF_HAND;
            boolean sec = i % 3 == 0;
            Packet<?> p = new net.minecraft.network.protocol.game.ServerboundInteractPacket(id, hand, new net.minecraft.world.phys.Vec3(x, y, z), sec);
            w.println("interact " + id + " " + hand.ordinal() + " " + bits(x) + " " + bits(y) + " " + bits(z) + " " + sec + " " + hexOf(play, p));
         }
         net.minecraft.core.Direction[] dirs = net.minecraft.core.Direction.values();
         for (int i = 0; i < 300; i++) {
            int range = i % 3 == 0 ? 30000000 : (i % 3 == 1 ? 1000 : 16);
            int bx = rnd.nextInt(2 * range) - range, by = rnd.nextInt(384) - 64, bz = rnd.nextInt(2 * range) - range;
            double x = bx + rnd.nextDouble(), y = by + rnd.nextDouble(), z = bz + rnd.nextDouble();
            if (i % 5 == 0) x = bx + 1.0;
            if (i % 9 == 0) y = by;
            if (i % 17 == 0) z = bz + rnd.nextDouble() * 3 - 1;
            net.minecraft.core.Direction dir = dirs[i % dirs.length];
            boolean inside = i % 4 == 0, border = i % 10 == 0;
            net.minecraft.world.InteractionHand hand = i % 2 == 0 ? net.minecraft.world.InteractionHand.MAIN_HAND : net.minecraft.world.InteractionHand.OFF_HAND;
            net.minecraft.world.phys.BlockHitResult hit = new net.minecraft.world.phys.BlockHitResult(
               new net.minecraft.world.phys.Vec3(x, y, z), dir, new net.minecraft.core.BlockPos(bx, by, bz), inside, border
            );
            Packet<?> p = new net.minecraft.network.protocol.game.ServerboundUseItemOnPacket(hand, hit, i);
            w.println("use_item_on " + hand.ordinal() + " " + bx + " " + by + " " + bz + " " + dir.ordinal() + " " + bits(x) + " " + bits(y) + " " + bits(z) + " " + inside + " " + border + " " + i + " " + hexOf(play, p));
         }
      }
   }

   @SuppressWarnings({"unchecked", "rawtypes"})
   static void encode(ProtocolInfo info, ByteBuf o, Packet packet) {
      info.codec().encode(o, packet);
   }

   static Object staticField(Class<?> c, String... names) throws Exception {
      for (String n : names) {
         try {
            Field f = c.getDeclaredField(n);
            f.setAccessible(true);
            return f.get(null);
         } catch (NoSuchFieldException e) {
         }
      }
      throw new NoSuchFieldException(Arrays.toString(names));
   }

   /** Loads the vanilla datapack exactly like a dedicated server does (this also binds item components). */
   static RegistryAccess.Frozen loadRegistries() throws Exception {
      PackRepository packs = ServerPacksSource.createVanillaTrustedRepository();
      net.minecraft.server.WorldLoader.PackConfig packConfig = new net.minecraft.server.WorldLoader.PackConfig(
         packs, net.minecraft.world.level.WorldDataConfiguration.DEFAULT, false, true
      );
      net.minecraft.server.WorldLoader.InitConfig init = new net.minecraft.server.WorldLoader.InitConfig(
         packConfig, net.minecraft.commands.Commands.CommandSelection.DEDICATED, net.minecraft.server.permissions.PermissionSet.ALL_PERMISSIONS
      );
      LayeredRegistryAccess<RegistryLayer> layers = net.minecraft.util.Util.<LayeredRegistryAccess<RegistryLayer>>blockUntilDone(
            executor -> net.minecraft.server.WorldLoader.<Object, LayeredRegistryAccess<RegistryLayer>>load(
               init,
               context -> new net.minecraft.server.WorldLoader.DataLoadOutput<Object>(null, context.datapackDimensions()),
               (resources, managers, l, cookie) -> l,
               net.minecraft.util.Util.backgroundExecutor(),
               executor
            )
         )
         .get();
      return layers.compositeAccess();
   }

   /** Registry sizes and entry names in id order (so the Rust side can pick valid ids). */
   static void dumpRegistries(Path out) throws Exception {
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(out))) {
         registries.registries().forEach(e -> {
            Registry<?> r = e.value();
            StringBuilder sb = new StringBuilder(e.key().identifier().toString()).append(' ').append(r.size());
            if (r.size() <= 400) {
               for (int i = 0; i < r.size(); i++) sb.append(' ').append(keyAt(r, i));
            }
            w.println(sb);
         });
      }
   }

   @SuppressWarnings("unchecked")
   static <T> net.minecraft.resources.Identifier keyOf(Registry<T> r, Object o) {
      return r.getKey((T)o);
   }

   static <T> net.minecraft.resources.Identifier keyAt(Registry<T> r, int i) {
      return r.getKey(r.byId(i));
   }

   // ───────────── reflective field dump ─────────────

   static boolean recurse(Class<?> c) {
      if (c.isRecord()) return true;
      String n = c.getName();
      return n.startsWith("net.minecraft.network.protocol.") || n.startsWith("net.minecraft.network.chat.LastSeen") || n.startsWith("net.minecraft.network.chat.MessageSignature")
         || n.startsWith("net.minecraft.network.syncher.SynchedEntityData") || n.startsWith("net.minecraft.world.waypoints.") || n.startsWith("net.minecraft.advancements.")
         || n.startsWith("net.minecraft.world.item.trading.") || n.startsWith("net.minecraft.stats.RecipeBookSettings") || n.startsWith("net.minecraft.world.phys.")
         || n.startsWith("net.minecraft.network.chat.FilterMask");
   }

   static String dump(Object o, int depth) throws Exception {
      if (o == null) return "null";
      if (depth > 8) return "…";
      if (o instanceof String s) return '"' + s + '"';
      if (o instanceof Number || o instanceof Boolean || o instanceof Character || o instanceof UUID || o instanceof Enum<?>) return o.toString();
      if (o instanceof byte[] b) return "0x" + HexFormat.of().formatHex(b);
      if (o instanceof int[] a) return Arrays.toString(a);
      if (o instanceof long[] a) return Arrays.toString(a);
      if (o instanceof short[] a) return Arrays.toString(a);
      if (o instanceof Object[] a) {
         List<String> l = new ArrayList<>();
         for (Object x : a) l.add(dump(x, depth + 1));
         return l.toString();
      }
      if (o instanceof Optional<?> opt) return opt.isPresent() ? "Some(" + dump(opt.get(), depth + 1) + ")" : "None";
      if (o instanceof OptionalInt opt) return opt.isPresent() ? "Some(" + opt.getAsInt() + ")" : "None";
      if (o instanceof BitSet bs) return "bits" + Arrays.toString(bs.toLongArray());
      if (o instanceof java.time.Instant i) return Long.toString(i.toEpochMilli());
      if (o instanceof java.security.PublicKey k) return "0x" + HexFormat.of().formatHex(k.getEncoded());
      if (o instanceof Collection<?> c) {
         List<String> l = new ArrayList<>();
         for (Object x : c) l.add(dump(x, depth + 1));
         return l.toString();
      }
      if (o instanceof Map<?, ?> m) {
         List<String> l = new ArrayList<>();
         for (Map.Entry<?, ?> e : m.entrySet()) l.add(dump(e.getKey(), depth + 1) + "=>" + dump(e.getValue(), depth + 1));
         return "{" + String.join(", ", l) + "}";
      }
      if (o instanceof Holder<?> h) {
         Optional<?> key = h.unwrapKey();
         return key.isPresent() ? "holder:" + ((net.minecraft.resources.ResourceKey<?>)key.get()).identifier() : "direct:" + dump(h.value(), depth + 1);
      }
      if (o instanceof com.mojang.datafixers.util.Either<?, ?> e) {
         return e.left().isPresent() ? "Left(" + dump(e.left().get(), depth + 1) + ")" : "Right(" + dump(e.right().get(), depth + 1) + ")";
      }
      if (o instanceof com.mojang.datafixers.util.Pair<?, ?> p) return "(" + dump(p.getFirst(), depth + 1) + ", " + dump(p.getSecond(), depth + 1) + ")";
      if (o instanceof net.minecraft.core.BlockPos p) return "(" + p.getX() + "," + p.getY() + "," + p.getZ() + ")";
      if (o instanceof net.minecraft.world.phys.Vec3 p) return "(" + p.x + "," + p.y + "," + p.z + ")";
      Class<?> c = o.getClass();
      if (!recurse(c)) return String.valueOf(o);
      StringBuilder sb = new StringBuilder(c.getSimpleName()).append('{');
      boolean first = true;
      for (Class<?> k = c; k != null && k != Object.class && k != Record.class; k = k.getSuperclass()) {
         for (Field f : k.getDeclaredFields()) {
            if (Modifier.isStatic(f.getModifiers())) continue;
            f.setAccessible(true);
            if (!first) sb.append(", ");
            first = false;
            sb.append(f.getName()).append('=').append(dump(f.get(o), depth + 1));
         }
      }
      return sb.append('}').toString();
   }
}
