package igolden;

import com.mojang.authlib.GameProfile;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import net.minecraft.SharedConstants;
import net.minecraft.client.ClientRecipeBook;
import net.minecraft.client.Minecraft;
import net.minecraft.client.Options;
import net.minecraft.client.gui.Gui;
import net.minecraft.client.multiplayer.ClientChunkCache;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.ClientPacketListener;
import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.client.multiplayer.PlayerInfo;
import net.minecraft.client.multiplayer.chat.ChatAbilities;
import net.minecraft.client.player.KeyboardInput;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.client.renderer.GameRenderer;
import net.minecraft.client.sounds.SoundManager;
import net.minecraft.client.tutorial.Tutorial;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.Connection;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.PacketFlow;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.stats.StatsCounter;
import net.minecraft.tags.TagLoader;
import net.minecraft.world.Difficulty;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.level.ChunkPos;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.chunk.LevelChunk;
import net.minecraft.world.level.dimension.BuiltinDimensionTypes;
import net.minecraft.world.level.dimension.DimensionType;
import sun.misc.Unsafe;

/**
 * (Copied from crates/sim/golden/java/golden/Rig.java for the interaction goldens; the level
 * additionally swallows render/sound/level-event output and the game mode records results.)
 *
 * A headless stand-in for the client: the real {@link LocalPlayer} ticking in a real
 * {@link ClientLevel} with real chunks, with rendering/sound/network objects replaced by
 * uninitialised or stubbed instances. Outbound packets are captured from a fake Connection.
 */
public final class IRig {
   public static final Unsafe U;
   public static RegistryAccess.Frozen REGISTRIES;

   static {
      try {
         Field f = Unsafe.class.getDeclaredField("theUnsafe");
         f.setAccessible(true);
         U = (Unsafe)f.get(null);
      } catch (Exception e) {
         throw new RuntimeException(e);
      }
   }

   @SuppressWarnings("unchecked")
   public static <T> T alloc(final Class<T> c) {
      try {
         return (T)U.allocateInstance(c);
      } catch (InstantiationException e) {
         throw new RuntimeException(e);
      }
   }

   public static Field field(final Class<?> owner, final String name) {
      for (Class<?> c = owner; c != null; c = c.getSuperclass()) {
         try {
            Field f = c.getDeclaredField(name);
            f.setAccessible(true);
            return f;
         } catch (NoSuchFieldException e) {
         }
      }
      throw new RuntimeException("no field " + name + " in " + owner);
   }

   /** Sets a (possibly final) instance field. */
   @SuppressWarnings("removal")
   public static void set(final Object o, final Class<?> owner, final String name, final Object value) {
      Field f = field(owner, name);
      long off = U.objectFieldOffset(f);
      Class<?> t = f.getType();
      if (t == boolean.class) {
         U.putBoolean(o, off, (Boolean)value);
      } else if (t == int.class) {
         U.putInt(o, off, (Integer)value);
      } else if (t == float.class) {
         U.putFloat(o, off, (Float)value);
      } else if (t == double.class) {
         U.putDouble(o, off, (Double)value);
      } else if (t == long.class) {
         U.putLong(o, off, (Long)value);
      } else if (t == byte.class) {
         U.putByte(o, off, (Byte)value);
      } else if (t == short.class) {
         U.putShort(o, off, (Short)value);
      } else if (t.isPrimitive()) {
         throw new IllegalArgumentException("unsupported primitive field " + name);
      } else {
         U.putObject(o, off, value);
      }
   }

   /** Sets a field to a new default-constructed instance of the named class, when both exist in this version. */
   public static void setIfPresent(final Object o, final Class<?> owner, final String name, final String className) {
      try {
         Class<?> c = Class.forName(className);
         java.lang.reflect.Constructor<?> k = c.getDeclaredConstructor();
         k.setAccessible(true);
         set(o, owner, name, k.newInstance());
      } catch (ClassNotFoundException e) {
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** mc.packetProcessor = new PacketProcessor(currentThread), where the version has it. */
   static void setIfPresentThread(final Minecraft mc) {
      try {
         Class<?> c = Class.forName("net.minecraft.network.PacketProcessor");
         setOpt(mc, Minecraft.class, "packetProcessor", c.getConstructor(Thread.class).newInstance(Thread.currentThread()));
      } catch (ClassNotFoundException e) {
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** Sets a field if this version has it. */
   public static void setOpt(final Object o, final Class<?> owner, final String name, final Object value) {
      try {
         field(owner, name);
      } catch (RuntimeException e) {
         return;
      }
      set(o, owner, name, value);
   }

   /**
    * Calls the widest public constructor, filling each parameter from the given values by type (in
    * order for repeated types) and uninitialised instances / zero for anything not supplied.
    * Constructor signatures differ between game versions.
    */
   public static Object construct(final Class<?> type, final Object... values) {
      java.lang.reflect.Constructor<?> best = null;
      for (java.lang.reflect.Constructor<?> c : type.getDeclaredConstructors()) {
         if (best == null || c.getParameterCount() > best.getParameterCount()) {
            best = c;
         }
      }
      boolean[] used = new boolean[values.length];
      Class<?>[] params = best.getParameterTypes();
      Object[] args = new Object[params.length];
      for (int i = 0; i < params.length; i++) {
         Class<?> p = params[i];
         Class<?> boxed = p == int.class ? Integer.class : p == boolean.class ? Boolean.class : p == long.class ? Long.class : p == float.class ? Float.class : p == double.class ? Double.class : p;
         boolean found = false;
         for (int j = 0; j < values.length && !found; j++) {
            if (!used[j] && values[j] != null && boxed.isInstance(values[j])) {
               args[i] = values[j];
               used[j] = true;
               found = true;
            }
         }
         if (!found) {
            args[i] = p == int.class ? (Object)0 : p == boolean.class ? (Object)false : p == long.class ? (Object)0L : p == float.class ? (Object)0.0F : p == double.class ? (Object)0.0 : p.isInterface() || java.lang.reflect.Modifier.isAbstract(p.getModifiers()) ? null : alloc(p);
         }
      }
      try {
         best.setAccessible(true);
         return best.newInstance(args);
      } catch (java.lang.reflect.InvocationTargetException e) {
         throw new RuntimeException(e.getCause());
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   @SuppressWarnings("removal")
   public static void setStatic(final Class<?> owner, final String name, final Object value) {
      Field f = field(owner, name);
      U.putObject(U.staticFieldBase(f), U.staticFieldOffset(f), value);
   }

   public static Object get(final Object o, final Class<?> owner, final String name) {
      try {
         return field(owner, name).get(o);
      } catch (IllegalAccessException e) {
         throw new RuntimeException(e);
      }
   }

   public static Object call(final Object o, final Class<?> owner, final String name, final Class<?>[] types, final Object... args) {
      try {
         Method m = owner.getDeclaredMethod(name, types);
         m.setAccessible(true);
         return m.invoke(o, args);
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** Boots registries and binds vanilla tags (BlockTags, FluidTags, ...). */
   @SuppressWarnings("unchecked")
   public static synchronized void boot() {
      if (REGISTRIES != null) {
         return;
      }

      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();
      // The same steps as WorldLoader.load; the worldgen layer was renamed between versions.
      java.util.ArrayList<Object> packs = new java.util.ArrayList<>();
      Object vanilla = ServerPacksSource.createVanillaPackSource();
      try {
         // 26.3: VanillaPackResources is a holder; fullResources() is the PackResources
         vanilla = vanilla.getClass().getMethod("fullResources").invoke(vanilla);
      } catch (NoSuchMethodException e) {
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
      packs.add(vanilla);
      MultiPackResourceManager resources = (MultiPackResourceManager)construct(MultiPackResourceManager.class, PackType.SERVER_DATA, packs);
      LayeredRegistryAccess<RegistryLayer> layers = RegistryLayer.createRegistryAccess();
      List<Registry.PendingTags<?>> tags = TagLoader.loadTagsForExistingRegistries(resources, layers.getLayer(RegistryLayer.STATIC));
      RegistryLayer worldLayer;
      List<RegistryDataLoader.RegistryData<?>> worldRegistries;
      try {
         String name = java.util.Arrays.stream(RegistryLayer.values()).anyMatch(l -> l.name().equals("WORLDGEN")) ? "WORLDGEN" : "WORLD";
         worldLayer = RegistryLayer.valueOf(name);
         worldRegistries = (List<RegistryDataLoader.RegistryData<?>>)RegistryDataLoader.class.getField(name + "_REGISTRIES").get(null);
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
      RegistryAccess.Frozen loadContext = layers.getAccessForLoading(worldLayer);
      List<HolderLookup.RegistryLookup<?>> lookups = TagLoader.buildUpdatedLookups(loadContext, tags);
      RegistryAccess.Frozen worldgen = RegistryDataLoader.load(resources, lookups, worldRegistries, Runnable::run).join();
      tags.forEach(Registry.PendingTags::apply);
      LayeredRegistryAccess<RegistryLayer> withWorld = layers.replaceFrom(worldLayer, worldgen);
      REGISTRIES = withWorld.compositeAccess();
      bindItemComponents();
      RECIPES = loadRecipes(resources, withWorld, tags);
   }

   /** The vanilla RecipeManager (what a vanilla server synchronises: property sets, stonecutter recipes). */
   public static Object RECIPES;

   static Object loadRecipes(
      final MultiPackResourceManager resources, final LayeredRegistryAccess<RegistryLayer> layers, final List<Registry.PendingTags<?>> tags
   ) {
      try {
         Class<?> rmClass = net.minecraft.world.item.crafting.RecipeManager.class;
         Method prepare;
         try {
            prepare = rmClass.getDeclaredMethod("prepare", net.minecraft.server.packs.resources.ResourceManager.class, net.minecraft.util.profiling.ProfilerFiller.class);
         } catch (NoSuchMethodException e) {
            // 26.3: recipes are a reloadable registry (ReloadableServerResources.loadResources:
            // ReloadableServerRegistries.reload, then new RecipeManager(lookupWithUpdatedTags))
            Class<?> rsr = Class.forName("net.minecraft.server.ReloadableServerRegistries");
            Method reload = rsr.getMethod("reload", LayeredRegistryAccess.class, List.class, net.minecraft.server.packs.resources.ResourceManager.class, java.util.concurrent.Executor.class);
            Object result = ((java.util.concurrent.CompletableFuture<?>)reload.invoke(null, layers, tags, resources, (java.util.concurrent.Executor)Runnable::run)).join();
            Method lookup = result.getClass().getMethod("lookupWithUpdatedTags");
            lookup.setAccessible(true);
            Object provider = lookup.invoke(result);
            Object rm = rmClass.getConstructor(net.minecraft.core.HolderLookup.Provider.class).newInstance(provider);
            rmClass.getMethod("finalizeRecipeLoading", net.minecraft.world.flag.FeatureFlagSet.class).invoke(rm, FeatureFlags.DEFAULT_FLAGS);
            return rm;
         }
         Object rm = rmClass.getConstructor(net.minecraft.core.HolderLookup.Provider.class).newInstance(REGISTRIES);
         prepare.setAccessible(true);
         Object map = prepare.invoke(rm, resources, net.minecraft.util.profiling.InactiveProfiler.INSTANCE);
         Method apply = null;
         for (Method m : rmClass.getDeclaredMethods()) {
            if (m.getName().equals("apply") && m.getParameterCount() == 3 && !m.getParameterTypes()[0].equals(Object.class)) {
               apply = m;
            }
         }
         apply.setAccessible(true);
         apply.invoke(rm, map, resources, net.minecraft.util.profiling.InactiveProfiler.INSTANCE);
         rmClass.getMethod("finalizeRecipeLoading", net.minecraft.world.flag.FeatureFlagSet.class).invoke(rm, FeatureFlags.DEFAULT_FLAGS);
         return rm;
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** Binds default item components (BuiltInRegistries.DATA_COMPONENT_INITIALIZERS), where the version has them. */
   static void bindItemComponents() {
      try {
         Object initializers = net.minecraft.core.registries.BuiltInRegistries.class.getField("DATA_COMPONENT_INITIALIZERS").get(null);
         Method build = initializers.getClass().getMethod("build", HolderLookup.Provider.class);
         List<?> pending = (List<?>)build.invoke(initializers, REGISTRIES);
         for (Object p : pending) {
            Method apply = p.getClass().getMethod("apply");
            apply.setAccessible(true);
            apply.invoke(p);
         }
      } catch (NoSuchFieldException e) {
         // older versions bind components when the registries freeze
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   /** Records everything the player sends. */
   public static final class CapturingConnection extends Connection {
      public final List<Packet<?>> sent = new ArrayList<>();

      public CapturingConnection() {
         super(PacketFlow.CLIENTBOUND);
      }

      @Override
      public void send(final Packet<?> packet) {
         this.sent.add(packet);
      }
   }

   /** Item model lookups without a model manager (first-person hand animation state only). */
   public static final class NoItemModels extends net.minecraft.client.renderer.item.ItemModelResolver {
      private NoItemModels() {
         super(null);
      }

      public boolean shouldPlaySwapAnimation(final net.minecraft.world.item.ItemStack stack) {
         return true;
      }

      public float swapAnimationScale(final net.minecraft.world.item.ItemStack stack) {
         return 1.0F;
      }
   }

   public static final class NoSound extends SoundManager {
      private NoSound() {
         super(null);
      }

      @Override
      public net.minecraft.client.sounds.SoundEngine.PlayResult play(final net.minecraft.client.resources.sounds.SoundInstance instance) {
         return net.minecraft.client.sounds.SoundEngine.PlayResult.NOT_STARTED;
      }

      @Override
      public void playDelayed(final net.minecraft.client.resources.sounds.SoundInstance instance, final int delay) {
      }

      @Override
      public void queueTickingSound(final net.minecraft.client.resources.sounds.TickableSoundInstance instance) {
      }
   }

   /** ClientLevel without particle output (the particle engine does not exist here). */
   public static final class RigLevel extends ClientLevel {
      RigLevel(final ClientPacketListener listener, final ClientLevel.ClientLevelData data, final Holder<DimensionType> dimension) {
         super(listener, data, Level.OVERWORLD, dimension, 8, 8, null, false, 0L, 63);
      }

      @Override
      public void addParticle(final net.minecraft.core.particles.ParticleOptions particle, final double x, final double y, final double z, final double xd, final double yd, final double zd) {
      }

      // 26.1.2: ClientLevel forwards this to the (absent) level renderer
      public void onSectionBecomingNonEmpty(final long sectionNode) {
      }

      @Override
      public void onBlockEntityAdded(final net.minecraft.world.level.block.entity.BlockEntity blockEntity) {
         // ClientLevel registers a renderer here; there is no render dispatcher.
      }

      // ---- interaction goldens: no renderer, no level event handler ----
      @Override
      public void sendBlockUpdated(final BlockPos pos, final BlockState old, final BlockState current, final int updateFlags) {
      }

      @Override
      public void setBlocksDirty(final BlockPos pos, final BlockState oldState, final BlockState newState) {
      }

      @Override
      public void setSectionDirtyWithNeighbors(final int chunkX, final int chunkY, final int chunkZ) {
      }

      // ClientPacketListener.enableChunkLight (light goldens)
      @Override
      public void setSectionRangeDirty(final int minSectionX, final int minSectionY, final int minSectionZ, final int maxSectionX, final int maxSectionY, final int maxSectionZ) {
      }

      @Override
      public void destroyBlockProgress(final int id, final BlockPos pos, final int progress) {
      }

      @Override
      public void globalLevelEvent(final int type, final BlockPos pos, final int data) {
      }

      @Override
      public void levelEvent(final net.minecraft.world.entity.Entity source, final int type, final BlockPos pos, final int data) {
      }

      @Override
      public void addDestroyBlockEffect(final BlockPos pos, final BlockState blockState) {
      }

      // 26.1.2 / 26.2: addBreakingBlockEffect(pos, direction); 26.3: addBreakingBlockEffects(pos, direction, playSound)
      public void addBreakingBlockEffect(final BlockPos pos, final net.minecraft.core.Direction direction) {
      }

      public void addBreakingBlockEffects(final BlockPos pos, final net.minecraft.core.Direction direction, final boolean playSound) {
      }

      @Override
      public void playLocalSound(final double x, final double y, final double z, final net.minecraft.sounds.SoundEvent sound, final net.minecraft.sounds.SoundSource source, final float volume, final float pitch, final boolean distanceDelay) {
      }

      @Override
      public void playLocalSound(final net.minecraft.world.entity.Entity sourceEntity, final net.minecraft.sounds.SoundEvent sound, final net.minecraft.sounds.SoundSource source, final float volume, final float pitch) {
      }

      @Override
      public void playSeededSound(final net.minecraft.world.entity.Entity except, final double x, final double y, final double z, final Holder<net.minecraft.sounds.SoundEvent> sound, final net.minecraft.sounds.SoundSource source, final float volume, final float pitch, final long seed) {
      }

      @Override
      public void playSeededSound(final net.minecraft.world.entity.Entity except, final net.minecraft.world.entity.Entity sourceEntity, final Holder<net.minecraft.sounds.SoundEvent> sound, final net.minecraft.sounds.SoundSource source, final float volume, final float pitch, final long seed) {
      }

      @Override
      public void addParticle(
         final net.minecraft.core.particles.ParticleOptions particle, final boolean overrideLimiter, final boolean alwaysShow, final double x, final double y, final double z, final double xd, final double yd, final double zd
      ) {
      }

      @Override
      public void addAlwaysVisibleParticle(final net.minecraft.core.particles.ParticleOptions particle, final double x, final double y, final double z, final double xd, final double yd, final double zd) {
      }

      @Override
      public void addAlwaysVisibleParticle(
         final net.minecraft.core.particles.ParticleOptions particle, final boolean overrideLimiter, final double x, final double y, final double z, final double xd, final double yd, final double zd
      ) {
      }
   }

   /** MultiPlayerGameMode that remembers the InteractionResults it returned. */
   public static class RecGameMode extends MultiPlayerGameMode {
      // static: instances are allocated without running constructors
      public static final List<String> results = new ArrayList<>();

      private RecGameMode() {
         super(null, null);
      }

      static String name(final net.minecraft.world.InteractionResult r) {
         if (r instanceof net.minecraft.world.InteractionResult.Success s) {
            // 26.1.2 / 26.2: NONE, CLIENT, SERVER; 26.3: NONE, PREDICTED, SERVER_ONLY
            String base = switch (s.swingSource().name()) {
               case "CLIENT", "PREDICTED" -> "SUCCESS";
               case "SERVER", "SERVER_ONLY" -> "SUCCESS_SERVER";
               default -> "CONSUME";
            };
            return base;
         }
         return r instanceof net.minecraft.world.InteractionResult.Fail ? "FAIL" : r instanceof net.minecraft.world.InteractionResult.Pass ? "PASS" : "TRY_WITH_EMPTY_HAND";
      }

      @Override
      public net.minecraft.world.InteractionResult useItemOn(final LocalPlayer player, final net.minecraft.world.InteractionHand hand, final net.minecraft.world.phys.BlockHitResult blockHit) {
         net.minecraft.world.InteractionResult r = super.useItemOn(player, hand, blockHit);
         results.add("on:" + name(r));
         return r;
      }

      @Override
      public net.minecraft.world.InteractionResult interact(
         final net.minecraft.world.entity.player.Player player, final net.minecraft.world.entity.Entity entity, final net.minecraft.world.phys.EntityHitResult hit, final net.minecraft.world.InteractionHand hand
      ) {
         net.minecraft.world.InteractionResult r = super.interact(player, entity, hit, hand);
         results.add("ent:" + name(r));
         return r;
      }

      @Override
      public net.minecraft.world.InteractionResult useItem(final net.minecraft.world.entity.player.Player player, final net.minecraft.world.InteractionHand hand) {
         net.minecraft.world.InteractionResult r = super.useItem(player, hand);
         results.add("use:" + name(r));
         return r;
      }
   }

   public final Minecraft mc;
   public final Options options;
   public final CapturingConnection connection = new CapturingConnection();
   public final ClientPacketListener listener;
   public final ClientLevel level;
   public final MultiPlayerGameMode gameMode;
   public final PlayerInfo playerInfo;
   public LocalPlayer player;
   private final Object chunkStorage;
   private final Map<Long, LevelChunk> chunks = new HashMap<>();

   public IRig() throws Exception {
      boot();
      GameProfile profile = new GameProfile(new UUID(0x676F6C656D00L, 1L), "golem");
      Minecraft mc;
      try {
         mc = (Minecraft)alloc(Class.forName("igolden.RigMinecraft")); // 26.1.2: no Gui.setScreen
      } catch (ClassNotFoundException e) {
         mc = alloc(Minecraft.class);
      }
      this.mc = mc;
      setStatic(Minecraft.class, "instance", this.mc);

      // Options: only the option objects / key mappings the player code reads.
      this.options = alloc(Options.class);
      Options template = this.options;
      set(template, Options.class, "autoJump", net.minecraft.client.OptionInstance.createBoolean("options.autoJump", false));
      set(template, Options.class, "sprintWindow", new net.minecraft.client.OptionInstance<>(
         "options.sprintWindow", net.minecraft.client.OptionInstance.noTooltip(), (c, v) -> c, new net.minecraft.client.OptionInstance.IntRange(0, 10), 7, v -> {
         }));
      String[][] keys = {{"keyUp", "key.forward"}, {"keyLeft", "key.left"}, {"keyDown", "key.back"}, {"keyRight", "key.right"}, {"keyJump", "key.jump"}, {"keyShift", "key.sneak"}, {"keySprint", "key.sprint"}};
      int code = 1000;
      for (String[] k : keys) {
         set(template, Options.class, k[0], new net.minecraft.client.KeyMapping(k[1], code++, net.minecraft.client.KeyMapping.Category.MOVEMENT));
      }
      set(this.mc, Minecraft.class, "options", this.options);
      // Minecraft.userProperties() (screens such as BookEditScreen ask it): offline properties
      try {
         Object offline = Class.forName("com.mojang.authlib.minecraft.UserApiService").getField("OFFLINE_PROPERTIES").get(null);
         set(this.mc, Minecraft.class, "userPropertiesFuture", java.util.concurrent.CompletableFuture.completedFuture(offline));
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }

      setIfPresentThread(this.mc);
      Gui gui;
      try {
         gui = (Gui)alloc(Class.forName("igolden.RigGui"));
      } catch (ClassNotFoundException e) {
         gui = alloc(Gui.class); // 26.1.2: screens go through Minecraft.setScreen
      }
      setOpt(gui, Gui.class, "minecraft", this.mc);
      setOpt(this.mc, Minecraft.class, "gui", gui);
      // screens opened by item use (BookEditScreen) release the mouse: an ungrabbed handler
      setOpt(this.mc, Minecraft.class, "mouseHandler", alloc(net.minecraft.client.MouseHandler.class));
      set(this.mc, Minecraft.class, "tutorial", alloc(Tutorial.class));
      set(this.mc, Minecraft.class, "soundManager", alloc(NoSound.class));
      setOpt(this.mc, Minecraft.class, "itemModelResolver", alloc(NoItemModels.class));
      GameRenderer renderer = alloc(GameRenderer.class);
      net.minecraft.client.Camera camera = alloc(net.minecraft.client.Camera.class);
      setOpt(camera, net.minecraft.client.Camera.class, "position", net.minecraft.world.phys.Vec3.ZERO);
      setOpt(renderer, GameRenderer.class, "mainCamera", camera);
      set(this.mc, Minecraft.class, "gameRenderer", renderer);

      this.listener = alloc(ClientPacketListener.class);
      set(this.listener, ClientPacketListener.class, "registryAccess", REGISTRIES);
      set(this.listener, ClientPacketListener.class, "localGameProfile", profile);
      set(this.listener, ClientPacketListener.class, "enabledFeatures", FeatureFlags.DEFAULT_FLAGS);
      set(this.listener, ClientPacketListener.class, "clientLoaded", true);
      set(this.listener, ClientPacketListener.class, "connection", this.connection);
      set(this.listener, ClientPacketListener.class, "minecraft", this.mc);
      // ClientboundUpdateRecipesPacket from a vanilla server: the synced property sets
      try {
         Class<?> rmClass = RECIPES.getClass();
         Object sets = rmClass.getMethod("getSynchronizedItemProperties").invoke(RECIPES);
         Object stonecutter = rmClass.getMethod("getSynchronizedStonecutterRecipes").invoke(RECIPES);
         set(this.listener, ClientPacketListener.class, "recipes", construct(net.minecraft.client.multiplayer.ClientRecipeContainer.class, sets, stonecutter));
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
      setIfPresent(this.listener, ClientPacketListener.class, "clockManager", "net.minecraft.client.ClientClockManager");
      Map<UUID, PlayerInfo> infos = new HashMap<>();
      this.playerInfo = new PlayerInfo(profile, false);
      infos.put(profile.id(), this.playerInfo);
      set(this.listener, ClientPacketListener.class, "playerInfoMap", infos);

      Holder<DimensionType> dimension = REGISTRIES.lookupOrThrow(Registries.DIMENSION_TYPE).getOrThrow(BuiltinDimensionTypes.OVERWORLD);
      ClientLevel.ClientLevelData data = new ClientLevel.ClientLevelData(Difficulty.NORMAL, false, false);
      this.level = new RigLevel(this.listener, data, dimension);
      set(this.mc, Minecraft.class, "level", this.level);
      set(this.listener, ClientPacketListener.class, "level", this.level);

      this.gameMode = alloc(RecGameMode.class);
      try {
         // the class moved in 26.3; only the field's existence matters
         setOpt(renderer, GameRenderer.class, "itemInHandRenderer", alloc(Class.forName("net.minecraft.client.renderer.ItemInHandRenderer")));
      } catch (ClassNotFoundException e) {
      }
      set(this.gameMode, MultiPlayerGameMode.class, "minecraft", this.mc);
      set(this.gameMode, MultiPlayerGameMode.class, "connection", this.listener);
      set(this.gameMode, MultiPlayerGameMode.class, "localPlayerMode", GameType.SURVIVAL);
      set(this.mc, Minecraft.class, "gameMode", this.gameMode);

      ClientChunkCache cache = this.level.getChunkSource();
      cache.updateViewCenter(0, 0);
      this.chunkStorage = get(cache, ClientChunkCache.class, "storage");

      this.newPlayer(Input.EMPTY, false);
      this.setGameMode(GameType.SURVIVAL);
   }

   /** new LocalPlayer(...) the way MultiPlayerGameMode.createPlayer does, wired as camera entity. */
   public void newPlayer(final Input lastSentInput, final boolean wasSprinting) {
      this.player = (LocalPlayer)construct(
         LocalPlayer.class, this.mc, this.level, this.listener, new StatsCounter(), alloc(ClientRecipeBook.class), lastSentInput, wasSprinting, ChatAbilities.NO_RESTRICTIONS
      );
      this.player.input = new KeyboardInput(this.options);
      this.player.setId(1);
      set(this.mc, Minecraft.class, "player", this.player);
      this.level.addEntity(this.player);
      // Minecraft.getCameraEntity(): a field on Minecraft (26.1) or the main camera's entity (26.2+)
      setOpt(this.mc, Minecraft.class, "cameraEntity", this.player);
      Object camera;
      try {
         camera = GameRenderer.class.getMethod("mainCamera").invoke(this.mc.gameRenderer);
      } catch (NoSuchMethodException e) {
         camera = get(this.mc.gameRenderer, GameRenderer.class, "mainCamera");
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
      setOpt(camera, camera.getClass(), "entity", this.player);
   }

   /** Game mode as both the tab list entry (Player.isSpectator) and the local mode (abilities). */
   public void setGameMode(final GameType mode) {
      if (this.playerInfo.getGameMode() != mode) {
         this.player.onGameModeChanged(mode);
      }
      call(this.playerInfo, PlayerInfo.class, "setGameMode", new Class<?>[]{GameType.class}, mode);
      this.gameMode.setLocalMode(mode);
   }

   public LevelChunk chunk(final int cx, final int cz) {
      return this.chunks.computeIfAbsent(ChunkPos.pack(cx, cz), k -> {
         LevelChunk c = new LevelChunk(this.level, new ChunkPos(cx, cz));
         Class<?> storageClass = this.chunkStorage.getClass();
         int index = (Integer)call(this.chunkStorage, storageClass, "getIndex", new Class<?>[]{int.class, int.class}, cx, cz);
         call(this.chunkStorage, storageClass, "replace", new Class<?>[]{int.class, LevelChunk.class}, index, c);
         return c;
      });
   }

   /** Loads the chunks covering a block range (so collision / fluid queries see loaded chunks). */
   public void loadChunks(final int x0, final int z0, final int x1, final int z1) {
      for (int cx = x0 >> 4; cx <= x1 >> 4; cx++) {
         for (int cz = z0 >> 4; cz <= z1 >> 4; cz++) {
            this.chunk(cx, cz);
         }
      }
   }

   public void setBlock(final int x, final int y, final int z, final BlockState state) {
      LevelChunk c = this.chunk(x >> 4, z >> 4);
      c.getSection(c.getSectionIndex(y)).setBlockState(x & 15, y & 15, z & 15, state, false);
   }

   public BlockState getBlock(final int x, final int y, final int z) {
      return this.level.getBlockState(new BlockPos(x, y, z));
   }

   public void keys(final boolean forward, final boolean back, final boolean left, final boolean right, final boolean jump, final boolean shift, final boolean sprint) {
      this.options.keyUp.setDown(forward);
      this.options.keyDown.setDown(back);
      this.options.keyLeft.setDown(left);
      this.options.keyRight.setDown(right);
      this.options.keyJump.setDown(jump);
      this.options.keyShift.setDown(shift);
      this.options.keySprint.setDown(sprint);
   }

   /**
    * One client game tick for the player: ClientLevel.tickNonPassenger, then (26.3+)
    * LocalPlayer.sendChanges() as Minecraft.tick does after ticking entities.
    */
   public void tick() {
      this.level.tickNonPassenger(this.player);
      try {
         LocalPlayer.class.getMethod("sendChanges").invoke(this.player);
      } catch (NoSuchMethodException e) {
      } catch (java.lang.reflect.InvocationTargetException e) {
         throw new RuntimeException(e.getCause());
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }
}
