package igolden;

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.shorts.ShortOpenHashSet;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.FileOutputStream;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import java.util.zip.GZIPOutputStream;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.SectionPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundForgetLevelChunkPacket;
import net.minecraft.network.protocol.game.ClientboundLevelChunkWithLightPacket;
import net.minecraft.network.protocol.game.ClientboundLightUpdatePacket;
import net.minecraft.network.protocol.game.ClientboundSectionBlocksUpdatePacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.client.multiplayer.ClientChunkCache;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.resources.Identifier;
import net.minecraft.world.Difficulty;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.LightLayer;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.chunk.LevelChunkSection;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.dimension.DimensionType;
import net.minecraft.world.level.lighting.LevelLightEngine;

/**
 * Light golden: the REAL client light engine fed the way a vanilla server feeds it.
 *
 * A second level stands in for the server: it holds the same blocks and its own LevelLightEngine,
 * which computes light the server way (initializeLightSources, updateSectionStatus,
 * propagateLightSources, runLightUpdates) and builds the real packets
 * (ClientboundLevelChunkWithLightPacket / ClientboundLightUpdatePacket from the engine,
 * ClientboundBlockUpdatePacket, ClientboundSectionBlocksUpdatePacket, ClientboundForgetLevelChunkPacket).
 * Each packet is encoded with the clientbound play codec, decoded again and handled by the rig's
 * ClientPacketListener on the rig's ClientLevel (forget: ClientChunkCache.drop + queueLightRemoval,
 * as handleForgetLevelChunk without the debug subscriber). Frames run ClientLevel.update()
 * (pollLightUpdates + runLightUpdates). After each step the client's getBrightness(BLOCK / SKY) of
 * every position in a 64x64x64 volume is compared with the previous step and the differences are
 * written.
 *
 * Output (gzip, big endian): "GOLEMLIGHT1" then records: 'P' u32 len, frame (packet id + body);
 * 'F' (a frame: ClientLevel.update()); 'C' u32 count, count x (varint index delta from the
 * previous change or -1, u8 block << 4 | sky)
 * (the volume's changes since the last 'C'; the volume starts all 0; index = ((y - Y0) * 64 +
 * (z - Z0)) * 64 + (x - X0)); 'E' end.
 */
public final class GenLight {
   static final int X0 = -32;
   static final int Y0 = 44;
   static final int Z0 = -32;
   static final int N = 64;
   static IRig rig;
   static ClientLevel client;
   static ClientLevel server;
   static LevelLightEngine serverLight;
   static ProtocolInfo<ClientGamePacketListener> proto;
   static DataOutputStream out;
   static final byte[] prev = new byte[N * N * N];
   static final Map<Long, LevelChunk> serverChunks = new HashMap<>();
   static Random rnd;
   static int packets;
   static int checks;
   static long changes;

   /** ClientChunkCache without the renderer hook (onLightUpdate → levelExtractor). */
   static final class QuietChunkCache extends ClientChunkCache {
      QuietChunkCache(final ClientLevel level, final int radius) {
         super(level, radius);
      }

      @Override
      public void onLightUpdate(final LightLayer layer, final SectionPos pos) {
      }
   }

   public static void main(final String[] args) throws Exception {
      rig = new IRig();
      client = rig.level;
      try {
         // 26.1.2: the chunk packet's queued light task tells the level renderer
         IRig.setOpt(rig.mc, net.minecraft.client.Minecraft.class, "levelRenderer", IRig.alloc(Class.forName("igolden.RigLevelRenderer")));
      } catch (ClassNotFoundException e) {
      }
      IRig.set(client, ClientLevel.class, "chunkSource", new QuietChunkCache(client, 8));
      client.getChunkSource().updateViewCenter(0, 0);
      Holder<DimensionType> dimension = IRig.REGISTRIES.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(BuiltinDimensionTypes.OVERWORLD);
      server = new IRig.RigLevel(rig.listener, new ClientLevel.ClientLevelData(Difficulty.NORMAL, false, false), dimension);
      IRig.set(server, ClientLevel.class, "chunkSource", new QuietChunkCache(server, 8));
      server.getChunkSource().updateViewCenter(0, 0);
      serverLight = server.getChunkSource().getLightEngine();
      proto = GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(IRig.REGISTRIES));
      rnd = new Random(Long.getLong("golden.seed", 20261110L));
      int steps = Integer.getInteger("golden.steps", 2000);
      out = new DataOutputStream(new BufferedOutputStream(new GZIPOutputStream(new FileOutputStream(args[0]), 1 << 16)));
      out.writeBytes("GOLEMLIGHT1");
      check();
      terrain();
      // the server's light: as ThreadedLevelLightEngine.initializeLight / lightChunk
      for (LevelChunk c : serverChunks.values()) {
         LevelChunkSection[] sections = c.getSections();
         for (int i = 0; i < sections.length; i++) {
            serverLight.updateSectionStatus(SectionPos.of(c.getPos(), server.getSectionYFromSectionIndex(i)), sections[i].hasOnlyAir());
         }
      }
      for (LevelChunk c : serverChunks.values()) {
         serverLight.propagateLightSources(c.getPos());
      }
      settleServer();
      List<ChunkPos> load = new ArrayList<>();
      for (int cx = -2; cx <= 1; cx++) {
         for (int cz = -2; cz <= 1; cz++) {
            load.add(new ChunkPos(cx, cz));
         }
      }
      java.util.Collections.shuffle(load, rnd);
      List<ChunkPos> unloaded = new ArrayList<>();
      // phase 1: chunks arrive a few per frame, sometimes with block updates before their light ran
      while (!load.isEmpty()) {
         int k = 1 + rnd.nextInt(4);
         for (int i = 0; i < k && !load.isEmpty(); i++) {
            sendChunk(load.remove(load.size() - 1));
         }
         if (rnd.nextInt(3) == 0) {
            setBlocks(randomPos(false), 1 + rnd.nextInt(3), 1, 1 + rnd.nextInt(3));
         }
         frameAndCheck();
      }
      // a section created by a block before its chunk's light arrived: a chunk whose section 6 has
      // no light data leaves, its light is removed, it comes back and gets a block in section 6
      // (above the column's top) before the light task ran: the client still reads the old
      // visible light (15) until the frame; then the block goes again
      // (first choice: every sky section from 6 up has no state, so section 6 is above the column's
      // top and the new layer is dark until the chunk's light is enabled again)
      scenario:
      for (int strict = 1; strict >= 0; strict--) {
      for (int cx = 1; cx >= -2; cx--) {
         for (int cz = -2; cz <= 1; cz++) {
            ChunkPos c = new ChunkPos(cx, cz);
            boolean empty = true;
            for (int sy = 6; sy <= (strict == 1 ? client.getMaxSectionY() + 1 : 6); sy++) {
               empty &= client.getChunkSource().getLightEngine().getDebugSectionType(LightLayer.SKY, SectionPos.of(cx, sy, cz)) == net.minecraft.world.level.lighting.LayerLightSectionStorage.SectionType.EMPTY;
            }
            if (!empty) {
               continue;
            }
            BlockPos p = new BlockPos(c.getMinBlockX() + 7, 100, c.getMinBlockZ() + 9);
            send(new ClientboundForgetLevelChunkPacket(c));
            frameAndCheck();
            sendChunk(c);
            setBlock(p, block("stone"));
            check();
            frameAndCheck();
            setBlock(p, Blocks.AIR.defaultBlockState());
            frameAndCheck();
            System.out.println("GenLight: fresh section scenario in chunk " + c + (strict == 1 ? " (above the top)" : ""));
            break scenario;
         }
      }
      }
      // a slit in the island along the east border of chunk (-2, 1): new sky sources in section 7
      // of (-2, 1) light (-1, 1) and, through propagateFromEmptySections, the column under it in
      // section 6; then the slit closes again
      fill(new BlockPos(-17, 128, 18), 1, 1, 10, Blocks.AIR.defaultBlockState());
      frameAndCheck();
      fill(new BlockPos(-17, 128, 18), 1, 1, 10, block("stone"));
      frameAndCheck();
      fill(new BlockPos(-17, 128, 21), 1, 1, 3, Blocks.AIR.defaultBlockState());
      frameAndCheck();
      // phase 2: block changes, light updates, chunk unloads and reloads
      for (int step = 0; step < steps; step++) {
         int actions = rnd.nextInt(5) == 0 ? 2 + rnd.nextInt(3) : 1;
         boolean noFrame = false;
         for (int a = 0; a < actions; a++) {
            int r = rnd.nextInt(100);
            if (r < 50) {
               BlockPos p = randomPos(rnd.nextInt(10) == 0);
               setBlock(p, randomState());
            } else if (r < 62) {
               setBlocks(randomPos(false), 1 + rnd.nextInt(10), 1 + rnd.nextInt(3), 1 + rnd.nextInt(10));
            } else if (r < 68) {
               BlockPos p = randomPos(false);
               fill(p, 1 + rnd.nextInt(8), 1 + rnd.nextInt(4), 1 + rnd.nextInt(8), Blocks.AIR.defaultBlockState());
            } else if (r < 76) {
               BlockPos p = randomPos(false);
               BlockState s = randomState();
               int h = 2 + rnd.nextInt(30);
               fill(new BlockPos(p.getX(), Math.max(46, p.getY() - h / 2), p.getZ()), 1, h, 1, s);
            } else if (r < 80) {
               // a light update for a few sections (what a server sends for its own light changes)
               ChunkPos c = new ChunkPos(-2 + rnd.nextInt(4), -2 + rnd.nextInt(4));
               if (!unloaded.contains(c)) {
                  settleServer();
                  java.util.BitSet sky = new java.util.BitSet();
                  java.util.BitSet blockMask = new java.util.BitSet();
                  int lo = 4 + rnd.nextInt(10);
                  sky.set(lo, lo + 1 + rnd.nextInt(3));
                  lo = 4 + rnd.nextInt(10);
                  blockMask.set(lo, lo + 1 + rnd.nextInt(3));
                  send(new ClientboundLightUpdatePacket(c, serverLight, sky, blockMask));
               }
            } else if (r < 82) {
               ChunkPos c = new ChunkPos(-2 + rnd.nextInt(4), -2 + rnd.nextInt(4));
               if (!unloaded.contains(c)) {
                  send(new ClientboundForgetLevelChunkPacket(c));
                  if (rnd.nextBoolean()) {
                     sendChunk(c);
                     noFrame |= blockBeforeLight(c);
                  } else {
                     unloaded.add(c);
                  }
               }
            } else if (r < 84) {
               if (!unloaded.isEmpty()) {
                  ChunkPos c = unloaded.remove(rnd.nextInt(unloaded.size()));
                  sendChunk(c);
                  noFrame |= blockBeforeLight(c);
               }
            } else if (r < 95) {
               // a roof over open sky, or its removal
               BlockPos p = randomPos(false);
               BlockState s = rnd.nextInt(3) == 0 ? Blocks.AIR.defaultBlockState() : randomState();
               fill(new BlockPos(p.getX(), 64 + rnd.nextInt(30), p.getZ()), 2 + rnd.nextInt(14), 1, 2 + rnd.nextInt(14), s);
            } else {
               // up at the floating island and the tower: light into sections without data
               BlockPos p = new BlockPos(-34 + rnd.nextInt(44), 128 + rnd.nextInt(16), 14 + rnd.nextInt(18));
               if (rnd.nextBoolean()) {
                  setBlock(p, randomState());
               } else {
                  fill(p, 1 + rnd.nextInt(6), 1, 1 + rnd.nextInt(6), rnd.nextBoolean() ? Blocks.AIR.defaultBlockState() : block("stone"));
               }
            }
         }
         if (!noFrame && rnd.nextInt(12) != 0) {
            frame();
            if (rnd.nextInt(20) == 0) {
               frame();
            }
         }
         check();
      }
      while (!unloaded.isEmpty()) {
         sendChunk(unloaded.remove(unloaded.size() - 1));
      }
      frameAndCheck();
      out.writeByte('E');
      out.close();
      System.out.println("GenLight: " + packets + " packets, " + checks + " checks, " + changes + " recorded light changes");
      System.exit(0);
   }

   // ---- world ----

   static LevelChunk serverChunk(final int cx, final int cz) {
      return serverChunks.computeIfAbsent(ChunkPos.pack(cx, cz), k -> {
         LevelChunk c = new LevelChunk(server, new ChunkPos(cx, cz));
         Object storage = IRig.get(server.getChunkSource(), ClientChunkCache.class, "storage");
         int index = (Integer)IRig.call(storage, storage.getClass(), "getIndex", new Class<?>[]{int.class, int.class}, cx, cz);
         IRig.call(storage, storage.getClass(), "replace", new Class<?>[]{int.class, LevelChunk.class}, index, c);
         return c;
      });
   }

   static void raw(final int x, final int y, final int z, final BlockState s) {
      LevelChunk c = serverChunk(x >> 4, z >> 4);
      c.getSection(c.getSectionIndex(y)).setBlockState(x & 15, y & 15, z & 15, s, false);
   }

   static BlockState block(final String name) {
      return BuiltInRegistries.BLOCK.getValue(Identifier.withDefaultNamespace(name)).defaultBlockState();
   }

   /** The server's world before any client sees it (the server has a ring of extra chunks). */
   static void terrain() {
      BlockState stone = block("stone");
      BlockState dirt = block("dirt");
      BlockState grass = block("grass_block");
      for (int cx = -3; cx <= 2; cx++) {
         for (int cz = -3; cz <= 2; cz++) {
            for (int x = cx * 16; x < cx * 16 + 16; x++) {
               for (int z = cz * 16; z < cz * 16 + 16; z++) {
                  for (int y = -64; y < 60; y++) {
                     raw(x, y, z, stone);
                  }
                  raw(x, 60, z, dirt);
                  raw(x, 61, z, dirt);
                  raw(x, 62, z, dirt);
                  raw(x, 63, z, grass);
               }
            }
         }
      }
      Random t = new Random(7L);
      BlockState log = block("oak_log");
      BlockState leaves = block("oak_leaves");
      for (int i = 0; i < 10; i++) {
         int x = -40 + t.nextInt(80);
         int z = -40 + t.nextInt(80);
         for (int dx = -2; dx <= 2; dx++) {
            for (int dz = -2; dz <= 2; dz++) {
               for (int dy = 66; dy <= 69; dy++) {
                  if (Math.abs(dx) + Math.abs(dz) + Math.abs(dy - 67) <= 4) {
                     raw(x + dx, dy, z + dz, leaves);
                  }
               }
            }
         }
         for (int y = 64; y <= 68; y++) {
            raw(x, y, z, log);
         }
      }
      // a cave with a lamp and lava, a pond, a house with glass and slabs, an overhang, a pillar
      for (int x = -12; x <= -3; x++) {
         for (int z = 4; z <= 12; z++) {
            for (int y = 50; y <= 58; y++) {
               raw(x, y, z, Blocks.AIR.defaultBlockState());
            }
         }
      }
      raw(-8, 51, 6, block("glowstone"));
      raw(-4, 50, 11, block("lava"));
      for (int x = 6; x <= 11; x++) {
         for (int z = -14; z <= -9; z++) {
            for (int y = 61; y <= 63; y++) {
               raw(x, y, z, block("water"));
            }
         }
      }
      BlockState bricks = block("stone_bricks");
      BlockState glass = block("glass");
      BlockState slab = block("oak_slab");
      for (int x = -20; x <= -12; x++) {
         for (int z = -20; z <= -13; z++) {
            boolean wall = x == -20 || x == -12 || z == -20 || z == -13;
            for (int y = 64; y <= 68; y++) {
               if (wall) {
                  raw(x, y, z, y == 66 && (x + z) % 3 == 0 ? glass : bricks);
               }
            }
            raw(x, 69, z, slab);
         }
      }
      raw(-16, 64, -16, block("torch"));
      raw(-14, 64, -18, block("lantern"));
      for (int x = 10; x <= 22; x++) {
         for (int z = 8; z <= 20; z++) {
            raw(x, 76, z, stone);
         }
      }
      for (int y = 64; y <= 118; y++) {
         raw(0, y, 0, stone);
         raw(30, y, -30, bricks);
      }
      // a floating island at y 128 over chunks (-2, 1) and (-1, 1) with sky shafts, and a tower in
      // (0, 1): (-2, 1) has no light data in section 6 (the quiet zone keeps it empty around),
      // (-1, 1) has (the tower's neighbour): sky light at the island's underside crosses into
      // (-1, 1) through SkyLightEngine.propagateFromEmptySections
      for (int x = -32; x <= -1; x++) {
         for (int z = 16; z <= 31; z++) {
            if (!(x == -18 && z == 24) && !(x == -28 && z == 19)) {
               raw(x, 128, z, stone);
            }
         }
      }
      raw(-24, 129, 24, block("glowstone"));
      for (int y = 64; y <= 140; y++) {
         raw(8, y, 24, stone);
      }
      for (int i = 0; i < 12; i++) {
         raw(-40 + t.nextInt(80), 64, -40 + t.nextInt(80), block(i % 3 == 0 ? "torch" : i % 3 == 1 ? "sea_lantern" : "redstone_torch"));
      }
      for (LevelChunk c : serverChunks.values()) {
         c.initializeLightSources();
      }
   }

   static final String[] PALETTE = {
      "stone", "glass", "glowstone", "torch", "wall_torch", "redstone_torch", "soul_torch", "lantern", "soul_lantern", "sea_lantern",
      "shroomlight", "jack_o_lantern", "oak_slab", "stone_slab", "smooth_stone_slab", "oak_stairs", "stone_brick_stairs", "oak_leaves",
      "water", "lava", "ice", "snow", "farmland", "dirt_path", "daylight_detector", "glass_pane", "iron_bars", "oak_fence", "cobweb",
      "honey_block", "slime_block", "beacon", "end_rod", "candle", "campfire", "magma_block", "crying_obsidian", "enchanting_table",
      "lectern", "stonecutter", "sculk_sensor", "oak_trapdoor", "end_portal_frame", "light", "tinted_glass", "mud", "soul_sand",
      "oak_log", "redstone_lamp", "furnace", "respawn_anchor", "sea_pickle", "brewing_stand", "grindstone", "bell", "chain",
      "cauldron", "lava_cauldron", "hopper", "anvil", "composter", "piston", "observer", "mangrove_roots", "bamboo", "scaffolding",
      "frosted_ice", "packed_ice", "blue_ice", "redstone_ore", "deepslate", "chest", "barrier", "dirt", "copper_bulb", "amethyst_cluster"
   };
   static List<List<BlockState>> palette;

   static BlockState randomState() {
      if (palette == null) {
         palette = new ArrayList<>();
         for (String name : PALETTE) {
            Identifier id = Identifier.withDefaultNamespace(name);
            if (BuiltInRegistries.BLOCK.containsKey(id)) {
               palette.add(BuiltInRegistries.BLOCK.getValue(id).getStateDefinition().getPossibleStates());
            }
         }
      }
      if (rnd.nextInt(4) == 0) {
         return Blocks.AIR.defaultBlockState();
      }
      List<BlockState> states = palette.get(rnd.nextInt(palette.size()));
      return states.get(rnd.nextInt(states.size()));
   }

   /**
    * Chunks (-2..-1, 0..1) between y 80 and 127 stay empty, so that section 6 of (-2, 1) keeps no
    * light data (see the island in terrain()).
    */
   static boolean quiet(final int x0, final int y0, final int z0, final int x1, final int y1, final int z1) {
      return x0 < 0 && z1 >= 0 && z0 < 32 && y1 >= 80 && y0 < 128;
   }

   static BlockPos randomPos(final boolean anywhere) {
      BlockPos p = anywhere
         ? new BlockPos(X0 + rnd.nextInt(N), Y0 + rnd.nextInt(N), Z0 + rnd.nextInt(N))
         : new BlockPos(-24 + rnd.nextInt(48), 56 + rnd.nextInt(40), -24 + rnd.nextInt(48));
      return quiet(p.getX(), p.getY(), p.getZ(), p.getX(), p.getY(), p.getZ()) ? p.atY(56 + rnd.nextInt(24)) : p;
   }

   // ---- packets ----

   @SuppressWarnings({"unchecked", "rawtypes"})
   static void send(final Packet<?> packet) throws Exception {
      ByteBuf buf = Unpooled.buffer();
      ((net.minecraft.network.codec.StreamCodec)proto.codec()).encode(buf, packet);
      byte[] frame = new byte[buf.readableBytes()];
      buf.readBytes(frame);
      out.writeByte('P');
      out.writeInt(frame.length);
      out.write(frame);
      packets++;
      Packet<ClientGamePacketListener> decoded = (Packet<ClientGamePacketListener>)proto.codec().decode(Unpooled.wrappedBuffer(frame));
      if (decoded instanceof ClientboundForgetLevelChunkPacket forget) {
         // handleForgetLevelChunk without the debug subscriber
         client.getChunkSource().drop(forget.pos());
         IRig.call(rig.listener, ClientPacketListener.class, "queueLightRemoval", new Class<?>[]{ClientboundForgetLevelChunkPacket.class}, forget);
      } else {
         decoded.handle(rig.listener);
      }
   }

   static void settleServer() {
      while (serverLight.hasLightWork()) {
         serverLight.runLightUpdates();
      }
   }

   static void sendChunk(final ChunkPos pos) throws Exception {
      settleServer();
      send(new ClientboundLevelChunkWithLightPacket(serverChunk(pos.x(), pos.z()), serverLight, null, null));
   }

   /**
    * Sometimes a block in an empty section of a chunk that just arrived, before its light task ran
    * (the step then ends without a frame: the client reads the old visible light).
    */
   static boolean blockBeforeLight(final ChunkPos c) throws Exception {
      if (rnd.nextBoolean()) {
         return false;
      }
      BlockPos p = new BlockPos(c.getMinBlockX() + rnd.nextInt(16), 80 + rnd.nextInt(28), c.getMinBlockZ() + rnd.nextInt(16));
      if (quiet(p.getX(), p.getY(), p.getZ(), p.getX(), p.getY(), p.getZ())) {
         return false;
      }
      setBlock(p, block(rnd.nextBoolean() ? "glowstone" : "stone"));
      return true;
   }

   static boolean clientHas(final BlockPos p) {
      return client.getChunkSource().getChunk(p.getX() >> 4, p.getZ() >> 4, false) != null;
   }

   /** One block: the server sets it (setBlock 19, its light engine sees the change) and sends a block update. */
   static void setBlock(final BlockPos p, final BlockState s) throws Exception {
      server.setBlock(p, s, 19);
      if (clientHas(p)) {
         send(new ClientboundBlockUpdatePacket(p, s));
      }
   }

   /** A box of random states, sent as section updates. */
   static void setBlocks(final BlockPos p, final int dx, final int dy, final int dz) throws Exception {
      if (quiet(p.getX(), p.getY(), p.getZ(), p.getX() + dx - 1, p.getY() + dy - 1, p.getZ() + dz - 1)) {
         return;
      }
      Map<Long, ShortOpenHashSet> sections = new LinkedHashMap<>();
      for (int x = p.getX(); x < p.getX() + dx; x++) {
         for (int y = p.getY(); y < p.getY() + dy; y++) {
            for (int z = p.getZ(); z < p.getZ() + dz; z++) {
               BlockPos q = new BlockPos(x, y, z);
               if (server.setBlock(q, randomState(), 19)) {
                  sections.computeIfAbsent(SectionPos.asLong(q), k -> new ShortOpenHashSet()).add(SectionPos.sectionRelativePos(q));
               }
            }
         }
      }
      sendSections(sections);
   }

   static void fill(final BlockPos p, final int dx, final int dy, final int dz, final BlockState s) throws Exception {
      if (quiet(p.getX(), p.getY(), p.getZ(), p.getX() + dx - 1, p.getY() + dy - 1, p.getZ() + dz - 1)) {
         return;
      }
      Map<Long, ShortOpenHashSet> sections = new LinkedHashMap<>();
      for (int x = p.getX(); x < p.getX() + dx; x++) {
         for (int y = p.getY(); y < p.getY() + dy; y++) {
            for (int z = p.getZ(); z < p.getZ() + dz; z++) {
               BlockPos q = new BlockPos(x, y, z);
               if (server.setBlock(q, s, 19)) {
                  sections.computeIfAbsent(SectionPos.asLong(q), k -> new ShortOpenHashSet()).add(SectionPos.sectionRelativePos(q));
               }
            }
         }
      }
      sendSections(sections);
   }

   static void sendSections(final Map<Long, ShortOpenHashSet> sections) throws Exception {
      for (Map.Entry<Long, ShortOpenHashSet> e : sections.entrySet()) {
         SectionPos sp = SectionPos.of(e.getKey());
         if (client.getChunkSource().getChunk(sp.x(), sp.z(), false) == null) {
            continue;
         }
         LevelChunk c = serverChunk(sp.x(), sp.z());
         LevelChunkSection section = c.getSection(c.getSectionIndexFromSectionY(sp.y()));
         if (e.getValue().size() == 1) {
            short rel = e.getValue().iterator().nextShort();
            BlockPos q = sp.relativeToBlockPos(rel);
            send(new ClientboundBlockUpdatePacket(q, server.getBlockState(q)));
         } else {
            send(new ClientboundSectionBlocksUpdatePacket(sp, e.getValue(), section));
         }
      }
   }

   // ---- frames and checks ----

   static void frame() throws Exception {
      client.update();
      out.writeByte('F');
   }

   static void frameAndCheck() throws Exception {
      frame();
      check();
   }

   static void check() throws Exception {
      BlockPos.MutableBlockPos p = new BlockPos.MutableBlockPos();
      ByteArrayOutputStream body = new ByteArrayOutputStream();
      DataOutputStream d = new DataOutputStream(body);
      int count = 0;
      int last = -1;
      for (int y = 0; y < N; y++) {
         for (int z = 0; z < N; z++) {
            for (int x = 0; x < N; x++) {
               p.set(X0 + x, Y0 + y, Z0 + z);
               int v = client.getBrightness(LightLayer.BLOCK, p) << 4 | client.getBrightness(LightLayer.SKY, p);
               int i = (y * N + z) * N + x;
               if ((prev[i] & 0xFF) != v) {
                  prev[i] = (byte)v;
                  // index delta from the previous change (the first from -1) as a varint
                  for (int delta = i - last; ; delta >>>= 7) {
                     if ((delta & ~0x7F) == 0) {
                        d.writeByte(delta);
                        break;
                     }
                     d.writeByte(delta & 0x7F | 0x80);
                  }
                  last = i;
                  d.writeByte(v);
                  count++;
               }
            }
         }
      }
      out.writeByte('C');
      out.writeInt(count);
      out.write(body.toByteArray());
      checks++;
      changes += count;
   }
}
