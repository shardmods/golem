package igolden;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.FileOutputStream;
import java.io.OutputStream;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.zip.Deflater;
import java.util.zip.DeflaterOutputStream;
import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

/**
 * Interaction goldens: for a (blocks around a target, held items, hit, player state) case, runs the
 * REAL client code — {@code Minecraft.startUseItem()} or {@code Minecraft.startAttack()} followed by
 * {@code continueAttack(true)} calls — on the rig and records every packet sent (encoded with the
 * play protocol codec), the InteractionResults {@code MultiPlayerGameMode} returned, the block
 * states that changed around the target, the hands afterwards and the item-use / destroy state.
 *
 * Output: crates/client/data/interact_&lt;ver&gt;.bin (format: crates/client/golden/INTERACT_GOLDEN.md),
 * replayed without Java by `cargo test -p golem-client interact::golden`.
 *
 * -Dgolden.sets=use,items,place,env,attack,bedata   which case sets to generate (default: all)
 * -Dgolden.only=SlabBlock                    only cases whose target block / held item class matches
 * -Dgolden.statesPerBlock=24                 cap on sampled states per block
 */
public final class GenInteract {
   static final int TX = 8, TY = 70, TZ = 8;
   static final int R = 3;
   static IRig rig;
   static Minecraft mc;
   static ClientLevel level;
   static LocalPlayer player;
   static IRig.RecGameMode gm;
   static ProtocolInfo<?> proto;
   static ProtocolInfo<?> clientbound;
   static Method startUseItem, startAttack, continueAttack;
   static Object prediction;
   static BlockState AIR;
   static int errors = 0;
   static int traced = 0;
   static final Map<String, Integer> errorKinds = new TreeMap<>();
   static final List<int[]> dirty = new ArrayList<>();

   /** One case: everything needed to set the rig up. */
   static final class Case {
      int kind; // 0 use, 1 attack
      int mode; // GameType id
      boolean shift;
      boolean onGround = true;
      int continueTicks;
      double x, y, z;
      float yRot, xRot;
      Item main, off;
      int mainCount = 1, offCount = 1;
      final List<int[]> blocks = new ArrayList<>(); // dx, dy, dz, state id
      boolean miss;
      int hx, hy, hz;
      Direction face = Direction.UP;
      boolean inside;
      double lx, ly, lz;

      // block entity data the server sends for a block of `blocks` (dx, dy, dz, SNBT)
      final List<Object[]> data = new ArrayList<>();
      // what the client loaded (set by reset): dx, dy, dz, CompoundTag
      final List<Object[]> loaded = new ArrayList<>();

      // ---- entity cases (kind 2 use on an entity, 3 attack an entity) ----
      // the entities (the first is the target), built the way a server sends them (EntityCases)
      final List<EntityCases.Ent> ents = new ArrayList<>();
      // the clientbound frames the client handled for them (set by reset)
      final List<byte[]> entFrames = new ArrayList<>();
      int targetId = -1;
      // where on the target's north face the hit lands (fractions of its height / width)
      double hitFrac = 0.5, hitFracX = 0.5;
      // the held stacks carry a custom name ("Golem")
      boolean mainNamed, offNamed;
      String label = "";

      Case block(final int dx, final int dy, final int dz, final BlockState s) {
         this.blocks.add(new int[]{dx, dy, dz, Block.getId(s)});
         return this;
      }

      Case data(final int dx, final int dy, final int dz, final String snbt) {
         this.data.add(new Object[]{dx, dy, dz, snbt});
         return this;
      }
   }

   public static void main(final String[] args) throws Exception {
      rig = new IRig();
      mc = rig.mc;
      level = rig.level;
      player = rig.player;
      gm = (IRig.RecGameMode)rig.gameMode;
      AIR = Blocks.AIR.defaultBlockState();
      rig.loadChunks(-16, -16, 31, 31);
      java.lang.reflect.InvocationHandler h = (p, m, a) -> m.getReturnType() == boolean.class ? (Object)Boolean.TRUE : null;
      Object ctx = java.lang.reflect.Proxy.newProxyInstance(GenInteract.class.getClassLoader(), new Class<?>[]{GameProtocols.Context.class}, h);
      proto = (ProtocolInfo<?>)GameProtocols.SERVERBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(IRig.REGISTRIES), (GameProtocols.Context)ctx);
      clientbound = (ProtocolInfo<?>)GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(IRig.REGISTRIES));
      startUseItem = Minecraft.class.getDeclaredMethod("startUseItem");
      startAttack = Minecraft.class.getDeclaredMethod("startAttack");
      continueAttack = Minecraft.class.getDeclaredMethod("continueAttack", boolean.class);
      startUseItem.setAccessible(true);
      startAttack.setAccessible(true);
      continueAttack.setAccessible(true);
      prediction = IRig.get(level, ClientLevel.class, "blockStatePredictionHandler");

      String sets = System.getProperty("golden.sets", "use,items,place,env,attack,bedata,entities");
      List<Case> cases = new ArrayList<>();
      for (String s : sets.split(",")) {
         int before = cases.size();
         switch (s) {
            case "use" -> Cases.use(cases);
            case "items" -> Cases.items(cases);
            case "place" -> Cases.place(cases);
            case "env" -> Cases.env(cases);
            case "attack" -> Cases.attack(cases);
            case "bedata" -> Cases.bedata(cases);
            case "entities" -> EntityCases.entities(cases);
            default -> throw new IllegalArgumentException(s);
         }
         System.err.println("set " + s + ": " + (cases.size() - before) + " cases");
      }

      ByteArrayOutputStream body = new ByteArrayOutputStream();
      DataOutputStream out = new DataOutputStream(body);
      int written = 0;
      ByteArrayOutputStream one = new ByteArrayOutputStream();
      for (Case c : cases) {
         one.reset();
         DataOutputStream o = new DataOutputStream(one);
         try {
            run(c, o);
         } catch (Throwable t) {
            Throwable root = t;
            while (root.getCause() != null) {
               root = root.getCause();
            }
            errors++;
            StackTraceElement[] st = root.getStackTrace();
            if (Integer.getInteger("golden.trace", 0) > traced) {
               traced++;
               root.printStackTrace();
            }
            String where = st.length > 0 ? st[0].getClassName().replaceAll(".*\\.", "") + "." + st[0].getMethodName() : "?";
            errorKinds.merge(root.getClass().getSimpleName() + " at " + where + " [" + describe(c) + "]", 1, Integer::sum);
            continue;
         }
         o.flush();
         out.write(one.toByteArray());
         written++;
      }
      out.flush();
      try (OutputStream f = new FileOutputStream(args[0])) {
         DataOutputStream head = new DataOutputStream(f);
         head.writeBytes("GOLEMINT3");
         head.writeUTF(System.getProperty("golden.ver", "?"));
         head.writeInt(written);
         head.flush();
         DeflaterOutputStream z = new DeflaterOutputStream(f, new Deflater(9));
         z.write(body.toByteArray());
         z.finish();
      }
      System.err.println("wrote " + written + " cases (" + body.size() + " bytes raw), " + errors + " cases threw and were left out");
      // Cases that throw are things the rig cannot host (client screens, renderer); listed by cause.
      Map<String, Integer> byCause = new TreeMap<>();
      for (Map.Entry<String, Integer> e : errorKinds.entrySet()) {
         byCause.merge(e.getKey().replaceAll(" \\[.*", ""), e.getValue(), Integer::sum);
      }
      for (Map.Entry<String, Integer> e : byCause.entrySet()) {
         System.err.println("  threw " + e.getValue() + "x " + e.getKey());
      }
      if (System.getProperty("golden.errors") != null) {
         errorKinds.forEach((k, v) -> System.err.println("    " + v + "x " + k));
      }
      System.exit(0);
   }

   /** One clientbound play frame (packet id + body), as the server's codec writes it. */
   @SuppressWarnings({"unchecked", "rawtypes"})
   static byte[] encodeClientbound(final Packet<?> p) {
      ByteBuf buf = Unpooled.buffer();
      ((ProtocolInfo)clientbound).codec().encode(buf, p);
      byte[] bytes = new byte[buf.readableBytes()];
      buf.readBytes(bytes);
      return bytes;
   }

   static ItemStack held(final Item item, final int count, final boolean named) {
      ItemStack s = new ItemStack(item, count);
      if (named) {
         s.set(net.minecraft.core.component.DataComponents.CUSTOM_NAME, net.minecraft.network.chat.Component.literal("Golem"));
      }
      return s;
   }

   static String describe(final Case c) {
      if (c.kind >= 2) {
         return (c.kind == 2 ? "use " : "attack ") + c.label + " with " + (c.main == null ? "-" : BuiltInRegistries.ITEM.getKey(c.main).getPath());
      }
      String target = "-";
      for (int[] b : c.blocks) {
         if (b[0] == c.hx && b[1] == c.hy && b[2] == c.hz) {
            target = BuiltInRegistries.BLOCK.getKey(Block.stateById(b[3]).getBlock()).getPath();
         }
      }
      return (c.kind == 0 ? "use " : "attack ") + target + " with " + (c.main == null ? "-" : BuiltInRegistries.ITEM.getKey(c.main).getPath());
   }

   static void setRaw(final int x, final int y, final int z, final BlockState s) {
      LevelChunk chunk = rig.chunk(x >> 4, z >> 4);
      // flags 0: no neighbour updates; creates/removes the block entity like a chunk load would
      chunk.setBlockState(new BlockPos(x, y, z), s, 0);
   }

   static void reset(final Case c) throws Exception {
      // world
      for (int[] d : dirty) {
         setRaw(d[0], d[1], d[2], AIR);
      }
      dirty.clear();
      for (int[] b : c.blocks) {
         setRaw(TX + b[0], TY + b[1], TZ + b[2], Block.stateById(b[3]));
      }
      // block entity data from the server: what a vanilla server sends for that data (getUpdateTag;
      // block entities that send nothing keep the raw tag, as any server may send it), loaded the way
      // ClientPacketListener.handleBlockEntityData does
      c.loaded.clear();
      for (Object[] d : c.data) {
         BlockPos pos = new BlockPos(TX + (Integer)d[0], TY + (Integer)d[1], TZ + (Integer)d[2]);
         net.minecraft.world.level.block.entity.BlockEntity be = level.getBlockEntity(pos);
         if (be == null) {
            throw new IllegalStateException("no block entity for data at " + pos);
         }
         net.minecraft.nbt.CompoundTag raw = net.minecraft.nbt.TagParser.parseCompoundFully((String)d[3]);
         be.loadWithComponents(net.minecraft.world.level.storage.TagValueInput.create(net.minecraft.util.ProblemReporter.DISCARDING, IRig.REGISTRIES, raw));
         net.minecraft.nbt.CompoundTag sent = be.getUpdateTag(IRig.REGISTRIES);
         if (sent.isEmpty()) {
            sent = raw;
         }
         be.loadWithComponents(net.minecraft.world.level.storage.TagValueInput.create(net.minecraft.util.ProblemReporter.DISCARDING, IRig.REGISTRIES, sent));
         c.loaded.add(new Object[]{d[0], d[1], d[2], sent});
      }
      // entities (sets the player position and the hit location of entity cases)
      EntityCases.reset(c);
      // prediction handler
      IRig.set(prediction, prediction.getClass(), "currentSequenceNr", 0);
      IRig.set(prediction, prediction.getClass(), "isPredicting", false);
      IRig.set(prediction, prediction.getClass(), "lastTeleportSequence", -1);
      ((it.unimi.dsi.fastutil.longs.Long2ObjectOpenHashMap<?>)IRig.get(prediction, prediction.getClass(), "serverVerifiedStates")).clear();
      // game mode
      GameType mode = GameType.byId(c.mode);
      if (rig.playerInfo.getGameMode() != mode) {
         player.onGameModeChanged(mode);
      }
      IRig.call(rig.playerInfo, net.minecraft.client.multiplayer.PlayerInfo.class, "setGameMode", new Class<?>[]{GameType.class}, mode);
      gm.setLocalMode(mode);
      IRig.set(gm, MultiPlayerGameMode.class, "destroyBlockPos", new BlockPos(-1, -1, -1));
      IRig.set(gm, MultiPlayerGameMode.class, "destroyingItem", ItemStack.EMPTY);
      IRig.set(gm, MultiPlayerGameMode.class, "destroyProgress", 0.0F);
      IRig.set(gm, MultiPlayerGameMode.class, "destroyTicks", 0.0F);
      IRig.set(gm, MultiPlayerGameMode.class, "destroyDelay", 0);
      IRig.set(gm, MultiPlayerGameMode.class, "isDestroying", false);
      IRig.set(gm, MultiPlayerGameMode.class, "carriedIndex", 0);
      IRig.RecGameMode.results.clear();
      // player
      player.stopUsingItem();
      player.snapTo(c.x, c.y, c.z, c.yRot, c.xRot);
      player.setDeltaMovement(Vec3.ZERO);
      player.setOnGround(c.onGround);
      player.setSprinting(false);
      player.input.keyPresses = new Input(false, false, false, false, false, c.shift, false);
      player.getInventory().clearContent();
      player.getInventory().setSelectedSlot(0);
      if (c.main != null) {
         player.getInventory().setItem(0, held(c.main, c.mainCount, c.mainNamed));
      }
      if (c.off != null) {
         player.getInventory().setItem(40, held(c.off, c.offCount, c.offNamed));
      }
      IRig.set(player, LocalPlayer.class, "attackStrengthTicker", 100);
      ((Map<?, ?>)IRig.get(player.getCooldowns(), net.minecraft.world.item.ItemCooldowns.class, "cooldowns")).clear();
      // Minecraft
      IRig.set(mc, Minecraft.class, "rightClickDelay", 0);
      IRig.set(mc, Minecraft.class, "missTime", 0);
      Vec3 loc = new Vec3(c.lx, c.ly, c.lz);
      BlockPos hp = new BlockPos(TX + c.hx, TY + c.hy, TZ + c.hz);
      mc.hitResult = c.kind >= 2 ? EntityCases.hit(c) : c.miss ? BlockHitResult.miss(loc, c.face, hp) : new BlockHitResult(loc, c.face, hp, c.inside);
      rig.connection.sent.clear();
   }

   static int[][] snapshot() {
      int n = 2 * R + 1;
      int[][] snap = new int[n * n * n][];
      int i = 0;
      BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
      for (int dy = -R; dy <= R; dy++) {
         for (int dz = -R; dz <= R; dz++) {
            for (int dx = -R; dx <= R; dx++) {
               p.set(TX + dx, TY + dy, TZ + dz);
               snap[i++] = new int[]{dx, dy, dz, Block.getId(level.getBlockState(p))};
            }
         }
      }
      return snap;
   }

   static void writeStack(final DataOutputStream o, final ItemStack s) throws Exception {
      if (s.isEmpty()) {
         o.writeInt(-1);
         o.writeByte(0);
      } else {
         o.writeInt(BuiltInRegistries.ITEM.getId(s.getItem()));
         o.writeByte(s.getCount());
      }
   }

   @SuppressWarnings({"unchecked", "rawtypes"})
   static void run(final Case c, final DataOutputStream o) throws Exception {
      reset(c);
      int[][] before = snapshot();
      try {
         if (c.kind == 0 || c.kind == 2) {
            startUseItem.invoke(mc);
         } else {
            startAttack.invoke(mc);
            for (int i = 0; i < c.continueTicks; i++) {
               continueAttack.invoke(mc, true);
            }
         }
      } finally {
         // whatever happened, the region has to be cleaned before the next case
         int[][] now = snapshot();
         for (int[] b : now) {
            if (b[3] != 0) {
               dirty.add(new int[]{TX + b[0], TY + b[1], TZ + b[2]});
            }
         }
      }
      int[][] after = snapshot();
      // ---- setup ----
      o.writeByte(c.kind);
      o.writeByte(c.mode);
      o.writeByte((c.shift ? 1 : 0) | (c.onGround ? 2 : 0) | (c.miss ? 4 : 0) | (c.inside ? 8 : 0));
      o.writeByte(c.continueTicks);
      o.writeDouble(c.x);
      o.writeDouble(c.y);
      o.writeDouble(c.z);
      o.writeFloat(c.yRot);
      o.writeFloat(c.xRot);
      o.writeInt(c.main == null ? -1 : BuiltInRegistries.ITEM.getId(c.main));
      o.writeByte(c.mainCount);
      o.writeInt(c.off == null ? -1 : BuiltInRegistries.ITEM.getId(c.off));
      o.writeByte(c.offCount);
      o.writeByte(c.blocks.size());
      for (int[] b : c.blocks) {
         o.writeByte(b[0]);
         o.writeByte(b[1]);
         o.writeByte(b[2]);
         o.writeShort(b[3]);
      }
      o.writeByte(c.loaded.size());
      for (Object[] d : c.loaded) {
         o.writeByte((Integer)d[0]);
         o.writeByte((Integer)d[1]);
         o.writeByte((Integer)d[2]);
         ByteArrayOutputStream nbt = new ByteArrayOutputStream();
         net.minecraft.nbt.NbtIo.writeAnyTag((net.minecraft.nbt.Tag)d[3], new DataOutputStream(nbt));
         o.writeShort(nbt.size());
         o.write(nbt.toByteArray());
      }
      // v3: held stack names, the entities' frames and the target entity
      o.writeByte((c.mainNamed ? 1 : 0) | (c.offNamed ? 2 : 0));
      o.writeByte(c.entFrames.size());
      for (byte[] f : c.entFrames) {
         o.writeShort(f.length);
         o.write(f);
      }
      o.writeInt(c.targetId);
      o.writeByte(c.hx);
      o.writeByte(c.hy);
      o.writeByte(c.hz);
      o.writeByte(c.face.ordinal());
      o.writeDouble(c.lx);
      o.writeDouble(c.ly);
      o.writeDouble(c.lz);
      // ---- result ----
      List<Packet<?>> sent = rig.connection.sent;
      o.writeByte(sent.size());
      for (Packet<?> p : sent) {
         ByteBuf buf = Unpooled.buffer();
         ((ProtocolInfo)proto).codec().encode(buf, p);
         byte[] bytes = new byte[buf.readableBytes()];
         buf.readBytes(bytes);
         o.writeShort(bytes.length);
         o.write(bytes);
      }
      o.writeByte(IRig.RecGameMode.results.size());
      for (String r : IRig.RecGameMode.results) {
         o.writeUTF(r);
      }
      int changes = 0;
      for (int i = 0; i < before.length; i++) {
         if (before[i][3] != after[i][3]) {
            changes++;
         }
      }
      o.writeByte(changes);
      for (int i = 0; i < before.length; i++) {
         if (before[i][3] != after[i][3]) {
            o.writeByte(after[i][0]);
            o.writeByte(after[i][1]);
            o.writeByte(after[i][2]);
            o.writeShort(after[i][3]);
         }
      }
      writeStack(o, player.getItemInHand(InteractionHand.MAIN_HAND));
      writeStack(o, player.getItemInHand(InteractionHand.OFF_HAND));
      boolean destroying = (Boolean)IRig.get(gm, MultiPlayerGameMode.class, "isDestroying");
      o.writeByte((player.isUsingItem() ? 1 : 0) | (player.isUsingItem() && player.getUsedItemHand() == InteractionHand.OFF_HAND ? 2 : 0) | (destroying ? 4 : 0) | (player.isSprinting() ? 8 : 0));
      o.writeInt(player.getUseItemRemainingTicks());
      o.writeInt((Integer)IRig.get(mc, Minecraft.class, "rightClickDelay"));
      o.writeInt((Integer)IRig.get(mc, Minecraft.class, "missTime"));
      o.writeInt((Integer)IRig.get(gm, MultiPlayerGameMode.class, "destroyDelay"));
      o.writeFloat((Float)IRig.get(gm, MultiPlayerGameMode.class, "destroyProgress"));
   }

   /** Player placement and hit geometry shared by the case sets. */
   static void aim(final Case c, final int hx, final int hy, final int hz, final Direction face, final double u, final double v, final float yRot, final float xRot) {
      c.hx = hx;
      c.hy = hy;
      c.hz = hz;
      c.face = face;
      double bx = TX + hx, by = TY + hy, bz = TZ + hz;
      // the hit location on the face: (u, v) are the two in-face coordinates
      switch (face.getAxis()) {
         case Y -> {
            c.lx = bx + u;
            c.lz = bz + v;
            c.ly = by + (face == Direction.UP ? 1.0 : 0.0);
         }
         case X -> {
            c.lz = bz + u;
            c.ly = by + v;
            c.lx = bx + (face == Direction.EAST ? 1.0 : 0.0);
         }
         default -> {
            c.lx = bx + u;
            c.ly = by + v;
            c.lz = bz + (face == Direction.SOUTH ? 1.0 : 0.0);
         }
      }
      // the player stands 2.5 blocks out from the clicked face, clear of every position a block can be placed at
      c.x = bx + 0.5 + face.getStepX() * 2.5;
      c.z = bz + 0.5 + face.getStepZ() * 2.5;
      c.y = face == Direction.UP ? by + 1.0 : face == Direction.DOWN ? by - 3.0 : by - 1.0;
      if (face.getAxis() == Direction.Axis.Y) {
         c.x += 2.5;
      }
      c.yRot = yRot;
      c.xRot = xRot;
   }
}
