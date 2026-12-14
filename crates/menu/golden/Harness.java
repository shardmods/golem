// Golden harness for golem-menu: drives REAL vanilla menus (client-side constructors, a client-side
// Level/Player) with random click sequences and dumps the resulting state after every step.
// Lines tagged //@26.3 are kept only for 26.3, //@pre only for 26.1.2/26.2 (see run.sh).

import com.mojang.brigadier.StringReader;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.ints.Int2ObjectMap;
import it.unimi.dsi.fastutil.ints.Int2ObjectOpenHashMap;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HexFormat;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.TreeMap;
import java.util.function.Function;
import java.util.zip.GZIPOutputStream;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.commands.arguments.item.ItemInput;
import net.minecraft.commands.arguments.item.ItemParser;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderSet;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentExactPredicate;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.HashedPatchMap;
import net.minecraft.network.HashedStack;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.protocol.game.ClientboundUpdateRecipesPacket;
import net.minecraft.resources.RegistryOps;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.WorldLoader;
import net.minecraft.server.packs.repository.PackRepository;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.util.HashOps;
import net.minecraft.util.RandomSource;
import net.minecraft.util.Util;
import net.minecraft.world.entity.EntityEquipment;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Inventory;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.flag.FeatureFlagSet;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.AnvilMenu;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.CrafterMenu;
import net.minecraft.world.inventory.DataSlot;
import net.minecraft.world.inventory.InventoryMenu;
import net.minecraft.world.inventory.MenuType;
import net.minecraft.world.inventory.MerchantMenu;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.BannerItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.ItemStackTemplate;
import net.minecraft.world.item.crafting.RecipeAccess;
import net.minecraft.world.item.crafting.RecipePropertySet;
import net.minecraft.world.item.crafting.SelectableRecipe;
import net.minecraft.world.item.crafting.StonecutterRecipe;
import net.minecraft.world.item.enchantment.Enchantment;
import net.minecraft.world.item.enchantment.EnchantmentEffectComponents;
import net.minecraft.world.item.trading.ItemCost;
import net.minecraft.world.item.trading.MerchantOffer;
import net.minecraft.world.item.trading.MerchantOffers;
import net.minecraft.world.level.Level;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.GameType;

public class Harness {
   static RegistryAccess.Frozen access;
   static net.minecraft.server.ReloadableServerResources managers;
   static HashedPatchMap.HashGenerator hasher;
   static RecipeAccess recipes;
   static FeatureFlagSet features;
   static Object potionBrewing;
   static Object fuelValues;
   static RandomSource levelRandom = RandomSource.create(1L);
   static GameType mode = GameType.SURVIVAL;
   static boolean canDrop = true;
   static List<String> events = new ArrayList<>();
   static Map<String, Integer> exKinds = new TreeMap<>();

   static void noteEx(final String op, Throwable t) {
      while (t.getCause() != null) {
         t = t.getCause();
      }
      StackTraceElement[] st = t.getStackTrace();
      String at = st.length > 0 ? st[0].getClassName() + "." + st[0].getMethodName() : "?";
      String at2 = "";
      for (StackTraceElement e : st) {
         if (e.getClassName().startsWith("net.minecraft")) {
            at2 = e.getClassName() + "." + e.getMethodName() + ":" + e.getLineNumber();
            break;
         }
      }
      exKinds.merge(op + " " + t.getClass().getSimpleName() + " @" + at + " <" + at2, 1, Integer::sum);
   }
   static sun.misc.Unsafe unsafe;
   static final HexFormat HEX = HexFormat.of();
   static final String ITEM_PICKER = "net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen$ItemPickerMenu";

   record Loaded(LayeredRegistryAccess<RegistryLayer> layers, net.minecraft.server.ReloadableServerResources managers) {
   }

   static EntityType<?> playerType() {
      return BuiltInRegistries.ENTITY_TYPE.getValue(net.minecraft.resources.Identifier.withDefaultNamespace("player"));
   }

   static void dropped(final ItemStack s, final boolean thrown) {
      if (!s.isEmpty()) {
         events.add("dr=" + hex(s) + ":" + (thrown ? 1 : 0));
      }
   }

   static void creativeDrop(final ItemStack s) {
      events.add("cd=" + hex(s));
   }

   static String hex(final ItemStack s) {
      RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
      ItemStack.OPTIONAL_STREAM_CODEC.encode(b, s);
      byte[] out = new byte[b.readableBytes()];
      b.readBytes(out);
      return HEX.formatHex(out);
   }

   /** Canonical (order independent) form: what the client would hash for the server. */
   static String canon(final ItemStack s) {
      if (s.isEmpty()) {
         return "E";
      }
      try {
         HashedStack h = HashedStack.create(s, hasher);
         if (!(h instanceof HashedStack.ActualItem a)) {
            return "E";
         }
         StringBuilder sb = new StringBuilder();
         sb.append(BuiltInRegistries.ITEM.getId(a.item().value())).append(':').append(a.count()).append(':');
         TreeMap<Integer, Integer> added = new TreeMap<>();
         for (Map.Entry<DataComponentType<?>, Integer> e : a.components().addedComponents().entrySet()) {
            added.put(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(e.getKey()), e.getValue());
         }
         for (Map.Entry<Integer, Integer> e : added.entrySet()) {
            sb.append(e.getKey()).append('=').append(e.getValue()).append(',');
         }
         sb.append(':');
         int[] removed = a.components().removedComponents().stream().mapToInt(BuiltInRegistries.DATA_COMPONENT_TYPE::getId).sorted().toArray();
         for (int r : removed) {
            sb.append(r).append(',');
         }
         return sb.toString();
      } catch (RuntimeException e) {
         return "X";
      }
   }

   static void setField(final Object o, final Class<?> c, final String name, final Object v) throws Exception {
      Field f = c.getDeclaredField(name);
      f.setAccessible(true);
      long off = unsafe.objectFieldOffset(f);
      if (f.getType() == boolean.class) {
         unsafe.putBoolean(o, off, (Boolean)v);
      } else if (f.getType() == int.class) {
         unsafe.putInt(o, off, (Integer)v);
      } else {
         unsafe.putObject(o, off, v);
      }
   }

   static Object getField(final Object o, final Class<?> c, final String name) throws Exception {
      Field f = c.getDeclaredField(name);
      f.setAccessible(true);
      return f.get(o);
   }

   public static void main(final String[] args) throws Exception {
      String ver = args[0];
      Path out = Path.of(args[1]);
      Path envOut = Path.of(args[2]);
      Path itemsFile = Path.of(args[3]);
      int scenarios = Integer.parseInt(args[4]);
      int steps = Integer.parseInt(args[5]);
      String only = args.length > 6 ? args[6] : "";
      Files.createDirectories(out);
      Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
      uf.setAccessible(true);
      unsafe = (sun.misc.Unsafe)uf.get(null);
      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();

      PackRepository packs = ServerPacksSource.createVanillaTrustedRepository();
      WorldLoader.PackConfig packConfig = new WorldLoader.PackConfig(packs, WorldDataConfiguration.DEFAULT, false, true);
      WorldLoader.InitConfig init = new WorldLoader.InitConfig(packConfig, Commands.CommandSelection.DEDICATED, PermissionSet.ALL_PERMISSIONS);
      Loaded loaded = Util.<Loaded>blockUntilDone(
            executor -> WorldLoader.<Object, Loaded>load(
               init,
               context -> new WorldLoader.DataLoadOutput<Object>(null, context.datapackDimensions()),
               (resources, mgrs, layers, cookie) -> new Loaded(layers, mgrs),
               Util.backgroundExecutor(),
               executor
            )
         )
         .get();
      access = loaded.layers().compositeAccess();
      managers = loaded.managers();
      RegistryOps<com.google.common.hash.HashCode> hashOps = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
      hasher = component -> ((com.google.common.hash.HashCode)component.encodeValue(hashOps)
            .getOrThrow(msg -> new IllegalArgumentException("Failed to hash " + component + ": " + msg)))
         .asInt();
      features = WorldDataConfiguration.DEFAULT.enabledFeatures();

      // The client's view of recipes: exactly what survives ClientboundUpdateRecipesPacket.
      var rm = managers.getRecipeManager();
      rm.finalizeRecipeLoading(features);
      ClientboundUpdateRecipesPacket pkt = new ClientboundUpdateRecipesPacket(rm.getSynchronizedItemProperties(), rm.getSynchronizedStonecutterRecipes());
      RegistryFriendlyByteBuf pb = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
      ClientboundUpdateRecipesPacket.STREAM_CODEC.encode(pb, pkt);
      ClientboundUpdateRecipesPacket clientPkt = ClientboundUpdateRecipesPacket.STREAM_CODEC.decode(pb);
      final Map<ResourceKey<RecipePropertySet>, RecipePropertySet> sets = clientPkt.itemSets();
      final SelectableRecipe.SingleInputSet<StonecutterRecipe> sc = clientPkt.stonecutterRecipes();
      recipes = new RecipeAccess() {
         @Override
         public RecipePropertySet propertySet(final ResourceKey<RecipePropertySet> id) {
            return sets.getOrDefault(id, RecipePropertySet.EMPTY);
         }

         @Override
         public SelectableRecipe.SingleInputSet<StonecutterRecipe> stonecutterRecipes() {
            return sc;
         }
      };
      potionBrewing = net.minecraft.world.item.alchemy.PotionBrewing.bootstrap(features); //@pre
      fuelValues = net.minecraft.world.level.block.entity.FuelValues.vanillaBurnTimes(access, features); //@pre

      dumpEnv(envOut, sets, sc);

      // ---- pool
      List<ItemStack> pool = new ArrayList<>();
      ItemParser parser = new ItemParser(access);
      for (String line : Files.readAllLines(itemsFile, StandardCharsets.UTF_8)) {
         line = line.strip();
         if (line.isEmpty() || line.startsWith("//")) {
            continue;
         }
         int count = 1;
         String spec = line;
         int sp = line.lastIndexOf(" x");
         if (sp > 0 && line.substring(sp + 2).matches("\\d+")) {
            count = Integer.parseInt(line.substring(sp + 2));
            spec = line.substring(0, sp);
         }
         try {
            StringReader reader = new StringReader(spec);
            ItemInput input = parser.parse(reader);
            if (reader.canRead()) {
               throw new IllegalStateException("trailing data");
            }
            ItemStack s = new ItemStack(input.item(), count, input.components());
            // keep only stacks that survive the network unchanged (the client only ever holds such)
            RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
            ItemStack.OPTIONAL_STREAM_CODEC.encode(b, s);
            pool.add(ItemStack.OPTIONAL_STREAM_CODEC.decode(b));
         } catch (Exception e) {
            System.out.println("golden: skip item '" + line + "': " + e.getMessage());
         }
      }
      System.out.println("golden: pool " + pool.size());

      Level level = (Level)unsafe.allocateInstance(FakeLevel.class);
      setField(level, Level.class, "isClientSide", true);
      dumpLayout(envOut.resolveSibling("layout.txt"), level);
      dumpCreative(envOut.resolveSibling("creative.txt"));
      dumpFeatures(envOut.resolveSibling("features.txt"));

      List<String> kinds = new ArrayList<>();
      for (MenuType<?> t : BuiltInRegistries.MENU) {
         kinds.add(BuiltInRegistries.MENU.getKey(t).getPath());
      }
      kinds.add("inventory");
      // the mount inventories (ClientPacketListener.handleMountScreenOpen) over real mounts
      for (String m : new String[]{"horse", "donkey", "mule", "llama", "camel", "zombie_horse", "skeleton_horse", "nautilus", "zombie_nautilus"}) {
         kinds.add("mount_" + m);
      }
      // the creative ItemPickerMenu (a client class: only when run on the client jar, GOLDEN_CLIENT=1)
      try {
         Class.forName(ITEM_PICKER);
         kinds.add("item_picker");
         // CreativeModeInventoryScreen.slotClicked on an item tab (CreativeGolden.java)
         kinds.add("creative_items");
         kinds.add("creative_inventory");
      } catch (ClassNotFoundException e) {
      }
      if (kinds.contains("item_picker") && (only.isEmpty() || only.equals("search"))) {
         Class.forName("CreativeGolden").getMethod("dumpSearch", Path.class, int.class).invoke(null, out.resolve("search.txt"), 1500);
         System.out.println("golden: search");
      }
      for (String kind : kinds) {
         if (!only.isEmpty() && !only.equals(kind)) {
            continue;
         }
         Path file = out.resolve(kind + ".txt.gz");
         try (PrintWriter w = new PrintWriter(new GZIPOutputStream(Files.newOutputStream(file)), false, StandardCharsets.UTF_8)) {
            Random fr = new Random(kind.hashCode());
            for (int t = 0; t < 12; t++) {
               int cnt = 1 + fr.nextInt(t < 6 ? 12 : 110);
               java.util.TreeSet<Integer> keys = new java.util.TreeSet<>();
               while (keys.size() < cnt) {
                  keys.add(fr.nextInt(130));
               }
               Int2ObjectMap<Boolean> m = new Int2ObjectOpenHashMap<>();
               StringBuilder in = new StringBuilder();
               for (int k : keys) {
                  m.put(k, Boolean.TRUE);
                  in.append(k).append(',');
               }
               StringBuilder order = new StringBuilder();
               m.forEach((k, v) -> order.append(k).append(','));
               w.println("F " + in + " " + order);
            }
            int total = 0;
            int exc = 0;
            for (int sIdx = 0; sIdx < scenarios; sIdx++) {
               Scenario s = new Scenario(kind, level, pool, new Random(kind.hashCode() * 31L + sIdx * 7919L + ver.hashCode()), w, sIdx);
               s.run(steps);
               total += s.stepCount;
               exc += s.exceptions;
            }
            System.out.println("golden: " + kind + " steps=" + total + " exceptions=" + exc);
         }
      }
      for (Map.Entry<String, Integer> e : exKinds.entrySet()) {
         System.out.println("golden: ex " + e.getValue() + "x " + e.getKey());
      }
      System.out.println("golden: done");
      System.exit(0);
   }

   // ------------------------------------------------------------------------------------ layout

   /** Slot positions (Slot.x, Slot.y) of every menu type as its constructor lays them out: the GUI
    *  needs them to map a cursor position to a slot (AbstractContainerScreen.isHovering). */
   static void dumpLayout(final Path f, final Level level) throws Exception {
      Player p = (Player)unsafe.allocateInstance(FakePlayer.class);
      setField(p, net.minecraft.world.entity.Entity.class, "level", level);
      setField(p, net.minecraft.world.entity.Entity.class, "type", playerType());
      EntityEquipment eq = new EntityEquipment();
      setField(p, net.minecraft.world.entity.LivingEntity.class, "equipment", eq);
      Inventory inv = new Inventory(p, eq);
      setField(p, Player.class, "inventory", inv);
      setField(p, Player.class, "abilities", new Abilities());
      InventoryMenu im = new InventoryMenu(inv, false, p);
      setField(p, Player.class, "inventoryMenu", im);
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(f, StandardCharsets.UTF_8))) {
         for (MenuType<?> t : BuiltInRegistries.MENU) {
            AbstractContainerMenu m = t.create(1, inv);
            w.println(layoutLine(BuiltInRegistries.MENU.getKey(t).getPath(), m));
         }
         w.println(layoutLine("inventory", im));
      }
   }

   static String layoutLine(final String kind, final AbstractContainerMenu m) {
      StringBuilder sb = new StringBuilder("L ").append(kind);
      for (Slot s : m.slots) {
         sb.append(' ').append(s.x).append(',').append(s.y);
      }
      return sb.toString();
   }

   /** The creative inventory's tabs as CreativeModeTabs builds them for a vanilla server's
    *  registries and features, without and with operator permissions: what each tab shows. */
   /** SessionSearchTrees.getTooltipLines for one stack: each tooltip line's string, formatting
    *  codes stripped, trimmed, empty ones dropped (tab-separated). */
   static String tooltip(final ItemStack st, final net.minecraft.world.item.TooltipFlag flag) {
      StringBuilder sb = new StringBuilder();
      for (net.minecraft.network.chat.Component l : st.getTooltipLines(net.minecraft.world.item.Item.TooltipContext.of(access), null, flag)) {
         String line = net.minecraft.ChatFormatting.stripFormatting(l.getString()).trim();
         if (!line.isEmpty()) {
            sb.append('\t').append(line.replace('\t', ' ').replace('\n', ' '));
         }
      }
      return sb.toString();
   }

   static void dumpCreative(final Path f) throws Exception {
      Map<String, Integer> index = new java.util.LinkedHashMap<>();
      Map<String, ItemStack> stacks = new HashMap<>();
      List<String> tabLines = new ArrayList<>();
      for (int perm = 0; perm < 2; perm++) {
         net.minecraft.world.item.CreativeModeTabs.tryRebuildTabContents(features, perm == 1, access);
         for (net.minecraft.world.item.CreativeModeTab tab : net.minecraft.world.item.CreativeModeTabs.allTabs()) {
            StringBuilder sb = new StringBuilder("T ").append(perm).append(' ')
               .append(BuiltInRegistries.CREATIVE_MODE_TAB.getKey(tab).getPath()).append(' ')
               .append(tab.getType().name()).append(' ').append(tab.row().name()).append(' ').append(tab.column()).append(' ')
               .append(tab.isAlignedRight() ? 1 : 0).append(' ').append(tab.canScroll() ? 1 : 0).append(' ')
               .append(tab.showTitle() ? 1 : 0).append(' ').append(tab.shouldDisplay() ? 1 : 0);
            for (ItemStack st : tab.getDisplayItems()) {
               String h = hex(st);
               Integer i = index.get(h);
               if (i == null) {
                  i = index.size();
                  index.put(h, i);
                  stacks.put(h, st);
               }
               sb.append(' ').append(i);
            }
            tabLines.add(sb.toString());
         }
      }
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(f, StandardCharsets.UTF_8))) {
         w.println("default " + BuiltInRegistries.CREATIVE_MODE_TAB.getKey(net.minecraft.world.item.CreativeModeTabs.getDefaultTab()).getPath());
         for (String h : index.keySet()) {
            w.println("S " + h);
         }
         for (String l : tabLines) {
            w.println(l);
         }
         // tooltip lines for the search trees: L = creative flag (the creative name search),
         // N = normal flag where it differs (recipe-book search over result stacks), D = an
         // item's default stack with the normal flag
         net.minecraft.world.item.TooltipFlag.Default normal = net.minecraft.world.item.TooltipFlag.NORMAL;
         net.minecraft.world.item.TooltipFlag creative = normal.asCreative();
         int i = 0;
         for (String h : index.keySet()) {
            ItemStack st = stacks.get(h);
            String lc = tooltip(st, creative);
            String ln = tooltip(st, normal);
            w.println("L " + i + lc);
            // ItemStack.getHoverName().getString(): what the anvil's name box and rename compare use
            w.println("H " + i + "\t" + st.getHoverName().getString());
            if (!ln.equals(lc)) {
               w.println("N " + i + ln);
            }
            i++;
         }
         for (net.minecraft.world.item.Item item : BuiltInRegistries.ITEM) {
            if (item == net.minecraft.world.item.Items.AIR) {
               continue;
            }
            w.println("D " + BuiltInRegistries.ITEM.getId(item) + tooltip(new ItemStack(item), normal));
         }
      }
   }

   /** Items whose required feature flags are more than {minecraft:vanilla}: `Item.isEnabled(flags)`
    *  is `requiredFeatures().isSubsetOf(flags)`, and the server chooses the flags. */
   static void dumpFeatures(final Path f) throws Exception {
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(f, StandardCharsets.UTF_8))) {
         for (Item item : BuiltInRegistries.ITEM) {
            java.util.Set<net.minecraft.resources.Identifier> names = net.minecraft.world.flag.FeatureFlags.REGISTRY.toNames(item.requiredFeatures());
            if (names.size() == 1 && names.contains(net.minecraft.resources.Identifier.withDefaultNamespace("vanilla"))) {
               continue;
            }
            StringBuilder sb = new StringBuilder("F ").append(BuiltInRegistries.ITEM.getId(item));
            new java.util.TreeSet<>(names.stream().map(Object::toString).toList()).forEach(n -> sb.append(' ').append(n));
            w.println(sb);
         }
      }
   }

   // ------------------------------------------------------------------------------------ env

   static String ids(final java.util.stream.IntStream s) {
      StringBuilder sb = new StringBuilder();
      s.sorted().forEach(i -> sb.append(' ').append(i));
      return sb.toString();
   }

   static <T> void dumpTags(final PrintWriter w, final ResourceKey<? extends Registry<T>> key, final String name) {
      Registry<T> reg = access.lookupOrThrow(key);
      reg.getTags().forEach(named -> {
         StringBuilder sb = new StringBuilder();
         // tag order as sent by the server (holder order)
         for (Holder<T> h : named) {
            sb.append(' ').append(reg.getId(h.value()));
         }
         w.println("tag " + name + " " + named.key().location() + sb);
      });
   }

   static void dumpEnv(final Path envOut, final Map<ResourceKey<RecipePropertySet>, RecipePropertySet> sets, final SelectableRecipe.SingleInputSet<StonecutterRecipe> sc)
      throws Exception {
      Files.createDirectories(envOut.getParent());
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(envOut, StandardCharsets.UTF_8))) {
         w.println("player_type " + BuiltInRegistries.ENTITY_TYPE.getId(playerType()));
         TreeMap<String, String> ps = new TreeMap<>();
         for (Map.Entry<ResourceKey<RecipePropertySet>, RecipePropertySet> e : sets.entrySet()) {
            StringBuilder sb = new StringBuilder();
            java.util.stream.IntStream.Builder ib = java.util.stream.IntStream.builder();
            for (Item item : BuiltInRegistries.ITEM) {
               if (e.getValue().test(new ItemStack(item))) {
                  ib.add(BuiltInRegistries.ITEM.getId(item));
               }
            }
            ps.put(e.getKey().identifier().toString(), ids(ib.build()));
         }
         for (Map.Entry<String, String> e : ps.entrySet()) {
            w.println("propset " + e.getKey() + e.getValue());
         }
         for (SelectableRecipe.SingleInputEntry<StonecutterRecipe> e : sc.entries()) {
            w.println("sc" + ids(e.input().items().mapToInt(h -> BuiltInRegistries.ITEM.getId(h.value()))));
         }
         Registry<Enchantment> ench = access.lookupOrThrow(Registries.ENCHANTMENT);
         for (Enchantment e : ench) {
            int id = ench.getId(e);
            StringBuilder sb = new StringBuilder("ench " + id + " " + ench.getKey(e) + " " + e.getMaxLevel() + " " + e.getAnvilCost() + " " + e.getMinCost(1) + " "
               + (e.getMinCost(2) - e.getMinCost(1)) + " " + (e.effects().has(EnchantmentEffectComponents.PREVENT_ARMOR_CHANGE) ? 1 : 0) + " |");
            sb.append(ids(e.definition().supportedItems().stream().mapToInt(h -> BuiltInRegistries.ITEM.getId(h.value()))));
            sb.append(" |");
            sb.append(ids(e.exclusiveSet().stream().mapToInt(h -> ench.getId(h.value()))));
            w.println(sb);
         }
         dumpTags(w, Registries.ITEM, "item");
         dumpTags(w, Registries.ENTITY_TYPE, "entity_type");
         dumpTags(w, Registries.BANNER_PATTERN, "banner_pattern");
         dumpTags(w, Registries.ENCHANTMENT, "enchantment");
         java.util.stream.IntStream.Builder nofit = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder banner = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder disabled = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder bundleItems = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder mapItems = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder fuel = java.util.stream.IntStream.builder();
         java.util.stream.IntStream.Builder brew = java.util.stream.IntStream.builder();
         for (Item item : BuiltInRegistries.ITEM) {
            int id = BuiltInRegistries.ITEM.getId(item);
            if (!item.canFitInsideContainerItems()) {
               nofit.add(id);
            }
            if (item instanceof BannerItem) {
               banner.add(id);
            }
            if (item instanceof net.minecraft.world.item.BundleItem) {
               bundleItems.add(id);
            }
            if (item instanceof net.minecraft.world.item.MapItem) {
               mapItems.add(id);
            }
            if (!item.isEnabled(features)) {
               disabled.add(id);
            }
            ItemStackTemplate rem = item.getCraftingRemainder();
            if (rem != null) {
               w.println("remainder " + id + " " + hex(rem.create()));
            }
            if (((net.minecraft.world.level.block.entity.FuelValues)fuelValues).isFuel(new ItemStack(item))) fuel.add(id); //@pre
            if (((net.minecraft.world.item.alchemy.PotionBrewing)potionBrewing).isIngredient(new ItemStack(item))) brew.add(id); //@pre
         }
         w.println("nofit" + ids(nofit.build()));
         w.println("banner" + ids(banner.build()));
         w.println("bundleitem" + ids(bundleItems.build()));
         w.println("mapitem" + ids(mapItems.build()));
         w.println("disabled" + ids(disabled.build()));
         w.println("fuel" + ids(fuel.build()));
         w.println("brewing_ingredient" + ids(brew.build()));
      }
   }

   // ------------------------------------------------------------------------------------ scenario

   static class Scenario {
      final String kind;
      final Random rnd;
      final PrintWriter w;
      final List<ItemStack> pool;
      final Player player;
      final Inventory inventory;
      final AbstractContainerMenu menu;
      final List<DataSlot> dataSlots;
      final Map<String, Integer> poolIdx = new HashMap<>();
      String[] prev;
      int stepCount;
      int exceptions;
      final List<int[]> pending = new ArrayList<>();
      boolean creative;

      @SuppressWarnings("unchecked")
      Scenario(final String kind, final Level level, final List<ItemStack> pool, final Random rnd, final PrintWriter w, final int idx) throws Exception {
         this.kind = kind;
         this.rnd = rnd;
         this.w = w;
         this.pool = pool;
         mode = GameType.SURVIVAL;
         canDrop = true;
         this.creative = kind.startsWith("creative_");
         Player p = this.creative ? (Player)Class.forName("CreativeGolden").getMethod("newPlayer").invoke(null) : (Player)unsafe.allocateInstance(FakePlayer.class);
         setField(p, net.minecraft.world.entity.Entity.class, "level", level);
         setField(p, net.minecraft.world.entity.Entity.class, "type", playerType());
         setField(p, net.minecraft.world.entity.Entity.class, "random", RandomSource.create(7L));
         EntityEquipment eq = new EntityEquipment();
         setField(p, net.minecraft.world.entity.LivingEntity.class, "equipment", eq);
         Inventory inv = new Inventory(p, eq);
         setField(p, Player.class, "inventory", inv);
         setField(p, Player.class, "abilities", new Abilities());
         InventoryMenu im = new InventoryMenu(inv, false, p);
         setField(p, Player.class, "inventoryMenu", im);
         this.player = p;
         this.inventory = inv;
         String mountLine = "";
         if (kind.equals("inventory")) {
            this.menu = im;
         } else if (this.creative) {
            this.menu = (AbstractContainerMenu)Class.forName("CreativeGolden").getMethod("open", Player.class, boolean.class).invoke(null, p, kind.equals("creative_inventory"));
         } else if (kind.equals("item_picker")) {
            this.menu = (AbstractContainerMenu)Class.forName(ITEM_PICKER).getConstructor(Player.class).newInstance(p);
         } else if (kind.startsWith("mount_")) {
            net.minecraft.world.entity.EntityType<?> et = BuiltInRegistries.ENTITY_TYPE.getValue(net.minecraft.resources.Identifier.withDefaultNamespace(kind.substring(6)));
            net.minecraft.world.entity.LivingEntity mount = (net.minecraft.world.entity.LivingEntity)et.create(level, net.minecraft.world.entity.EntitySpawnReason.LOAD);
            boolean tame = rnd.nextInt(4) != 0;
            boolean baby = rnd.nextInt(6) == 0;
            if (mount instanceof net.minecraft.world.entity.AgeableMob a && baby) {
               a.setAge(-24000);
            }
            int cols;
            if (mount instanceof net.minecraft.world.entity.animal.equine.AbstractHorse h) {
               h.setTamed(tame);
               if (h instanceof net.minecraft.world.entity.animal.equine.AbstractChestedHorse ch && rnd.nextInt(3) != 0) {
                  ch.setChest(true);
               }
               if (h instanceof net.minecraft.world.entity.animal.equine.Llama) {
                  java.lang.reflect.Method st = net.minecraft.world.entity.animal.equine.Llama.class.getDeclaredMethod("setStrength", int.class);
                  st.setAccessible(true);
                  st.invoke(h, 1 + rnd.nextInt(5));
               }
               cols = h.getInventoryColumns();
               this.menu = new net.minecraft.world.inventory.HorseInventoryMenu(1 + idx, inv, new net.minecraft.world.SimpleContainer(cols * 3), h, cols);
            } else {
               net.minecraft.world.entity.animal.nautilus.AbstractNautilus n = (net.minecraft.world.entity.animal.nautilus.AbstractNautilus)mount;
               n.setTame(tame, false);
               cols = n.getInventoryColumns();
               this.menu = new net.minecraft.world.inventory.NautilusInventoryMenu(1 + idx, inv, new net.minecraft.world.SimpleContainer(cols * 3), n, cols);
            }
            mountLine = " mount=" + BuiltInRegistries.ENTITY_TYPE.getId(et) + "," + cols + "," + (mount.canUseSlot(net.minecraft.world.entity.EquipmentSlot.SADDLE) ? 1 : 0)
               + "," + (mount.canUseSlot(net.minecraft.world.entity.EquipmentSlot.BODY) ? 1 : 0) + "," + (this.menu.slots.get(0).isActive() ? 1 : 0) + "," + (this.menu.slots.get(1).isActive() ? 1 : 0);
         } else {
            MenuType<?> type = BuiltInRegistries.MENU.getValue(net.minecraft.resources.Identifier.withDefaultNamespace(kind));
            this.menu = type.create(1 + idx, inv);
         }
         p.containerMenu = this.menu;
         this.dataSlots = (List<DataSlot>)getField(this.menu, AbstractContainerMenu.class, "dataSlots");
         boolean creative = rnd.nextInt(8) == 0;
         int xp = rnd.nextInt(45);
         p.experienceLevel = xp;
         p.getAbilities().instabuild = creative;
         mode = creative ? GameType.CREATIVE : GameType.SURVIVAL;
         w.println("M " + kind + " " + (1 + idx) + " " + this.menu.slots.size() + " " + this.dataSlots.size() + " creative=" + (creative ? 1 : 0) + " xp=" + xp + mountLine);
         // equipment / offhand first (direct inventory sets)
         for (int i = 36; i < 43; i++) {
            if (rnd.nextInt(3) == 0) {
               ItemStack s = randomStack();
               w.println("W " + i + " " + ref(s));
               inv.setItem(i, s);
            }
         }
         initTheme();
         List<ItemStack> items = new ArrayList<>();
         StringBuilder sb = new StringBuilder("I 7");
         for (int i = 0; i < this.menu.slots.size(); i++) {
            ItemStack s = rnd.nextInt(100) < (this.specialSlots.contains(i) ? 60 : 45) ? stackFor(i) : ItemStack.EMPTY;
            items.add(s);
            sb.append(' ').append(ref(s));
         }
         ItemStack carried = rnd.nextInt(4) == 0 ? randomStack() : ItemStack.EMPTY;
         sb.append(' ').append(ref(carried));
         w.println(sb);
         this.prev = new String[this.menu.slots.size() + 1 + 43];
         Arrays.fill(this.prev, "?");
         try {
            this.menu.initializeContents(7, items, carried);
         } catch (Throwable t) {
            events.add("ex");
            noteEx("init", t);
         }
         dump(null);
      }

      static final Map<String, String[]> THEMES = Map.ofEntries(
         Map.entry("anvil", new String[]{"sword", "pickaxe", "book", "helmet", "chestplate", "bow", "ingot", "diamond", "elytra", "trident", "stick", "shield", "leggings", "boots"}),
         Map.entry("grindstone", new String[]{"sword", "pickaxe", "book", "helmet", "chestplate", "bow", "elytra", "trident", "stick", "fishing_rod", "stone"}),
         Map.entry("enchantment", new String[]{"sword", "pickaxe", "book", "helmet", "lapis", "bow", "stick"}),
         Map.entry("smithing", new String[]{"template", "sword", "helmet", "chestplate", "ingot", "diamond", "emerald", "redstone", "quartz", "amethyst"}),
         Map.entry("loom", new String[]{"banner", "dye"}),
         Map.entry("cartography_table", new String[]{"map", "paper", "glass_pane"}),
         Map.entry("brewing_stand", new String[]{"potion", "bottle", "wart", "blaze", "redstone", "glowstone", "gunpowder", "spider_eye"}),
         Map.entry("furnace", new String[]{"coal", "ore", "raw", "beef", "log", "planks", "bucket", "potato", "blaze_rod", "sand", "cobblestone"}),
         Map.entry("blast_furnace", new String[]{"coal", "ore", "raw", "bucket", "blaze_rod", "sword", "helmet"}),
         Map.entry("smoker", new String[]{"coal", "beef", "potato", "bucket", "planks"}),
         Map.entry("merchant", new String[]{"emerald", "diamond", "book", "paper", "stick", "stone", "coal"}),
         Map.entry("stonecutter", new String[]{"stone", "cobblestone", "planks", "sand", "quartz", "redstone_block", "copper"}),
         Map.entry("beacon", new String[]{"emerald", "diamond", "ingot"}),
         Map.entry("crafting", new String[]{"bucket", "bottle", "breath", "planks", "stick", "map", "use_remainder"}),
         Map.entry("inventory", new String[]{"bucket", "bottle", "breath", "planks", "helmet", "chestplate", "leggings", "boots", "elytra", "shield", "pumpkin", "totem", "head", "equippable"}),
         Map.entry("crafter_3x3", new String[]{"bucket", "planks", "stick"}),
         Map.entry("shulker_box", new String[]{"shulker", "bundle", "bee_nest"}),
         Map.entry("lectern", new String[]{"book"})
      );
      List<ItemStack> themed;
      List<Integer> specialSlots;

      void initTheme() {
         this.themed = new ArrayList<>();
         String[] keys = THEMES.getOrDefault(this.kind, new String[]{"bundle"});
         for (ItemStack s : this.pool) {
            String id = BuiltInRegistries.ITEM.getKey(s.getItem()).getPath() + s.getComponentsPatch();
            for (String k : keys) {
               if (id.contains(k) || id.contains("bundle")) {
                  this.themed.add(s);
                  break;
               }
            }
         }
         this.specialSlots = new ArrayList<>();
         for (int i = 0; i < this.menu.slots.size(); i++) {
            Slot sl = this.menu.slots.get(i);
            if (sl.container != this.inventory || sl.getClass() != Slot.class) {
               this.specialSlots.add(i);
            }
         }
      }

      /** A stack for slot `slot` (-1: anywhere): special slots mostly get items that make sense there. */
      ItemStack stackFor(final int slot) {
         if (!this.themed.isEmpty() && this.rnd.nextInt(100) < (this.specialSlots.contains(slot) ? 70 : 25)) {
            ItemStack base = this.themed.get(this.rnd.nextInt(this.themed.size())).copy();
            int max = base.getMaxStackSize();
            if (max > 1 && this.rnd.nextInt(3) == 0) {
               base.setCount(1 + this.rnd.nextInt(max));
            } else if (this.rnd.nextInt(4) == 0) {
               base.setCount(1);
            }
            return base;
         }
         return randomStack();
      }

      ItemStack randomStack() {
         ItemStack base = this.pool.get(this.rnd.nextInt(this.pool.size())).copy();
         int r = this.rnd.nextInt(10);
         int max = base.getMaxStackSize();
         if (r == 0) {
            base.setCount(1);
         } else if (r == 1) {
            base.setCount(max);
         } else if (r == 2 && max > 1) {
            base.setCount(1 + this.rnd.nextInt(max));
         } else if (r == 3 && max > 1) {
            base.setCount(max - 1);
         }
         return base;
      }

      /** Pool reference: defines the stack inline (P line) on first use. */
      String ref(final ItemStack s) {
         if (s.isEmpty()) {
            return "-";
         }
         String h = hex(s);
         Integer i = this.poolIdx.get(h);
         if (i == null) {
            i = this.poolIdx.size();
            this.poolIdx.put(h, i);
            this.w.println("P " + i + " " + h);
         }
         return Integer.toString(i);
      }

      void dump(final String extra) {
         int n = this.menu.slots.size();
         StringBuilder sb = new StringBuilder();
         long digest = 0xcbf29ce484222325L;
         for (int i = 0; i < this.prev.length; i++) {
            ItemStack s = i < n ? this.menu.slots.get(i).getItem() : i == n ? this.menu.getCarried() : this.inventory.getItem(i - n - 1);
            String c = canon(s);
            for (int k = 0; k < c.length(); k++) {
               digest = (digest ^ c.charAt(k)) * 0x100000001b3L;
            }
            digest = (digest ^ '\n') * 0x100000001b3L;
            if (!c.equals(this.prev[i])) {
               this.prev[i] = c;
               sb.append(' ').append(i < n ? "s" + i : i == n ? "c" : "i" + (i - n - 1)).append('=').append(hex(s));
            }
         }
         StringBuilder d = new StringBuilder();
         for (DataSlot ds : this.dataSlots) {
            int v = ds.get();
            d.append(d.length() == 0 ? "" : ",").append(v);
            digest = (digest ^ (v & 0xffffffffL)) * 0x100000001b3L;
         }
         StringBuilder line = new StringBuilder("R " + Long.toHexString(digest));
         if (d.length() > 0) {
            line.append(" d=").append(d);
         }
         line.append(" q=").append(this.player.experienceLevel).append(',').append(this.inventory.getSelectedSlot());
         for (String e : events) {
            line.append(' ').append(e);
         }
         events.clear();
         if (extra != null) {
            line.append(' ').append(extra);
         }
         line.append(sb);
         this.w.println(line);
      }

      int randomSlot() {
         int n = this.menu.slots.size();
         int r = this.rnd.nextInt(100);
         if (!this.specialSlots.isEmpty() && this.rnd.nextInt(100) < 28) {
            return this.specialSlots.get(this.rnd.nextInt(this.specialSlots.size()));
         }
         if (r < 45) {
            return this.rnd.nextInt(n);
         } else if (r < 88) {
            // prefer a slot holding something
            for (int t = 0; t < 6; t++) {
               int i = this.rnd.nextInt(n);
               if (this.menu.slots.get(i).hasItem()) {
                  return i;
               }
            }
            return this.rnd.nextInt(n);
         } else if (r < 94) {
            return -999;
         } else if (r < 96) {
            return -1;
         } else if (r < 98) {
            return n + this.rnd.nextInt(3);
         } else {
            return -2 - this.rnd.nextInt(5);
         }
      }

      void click(final int slot, final int button, final ContainerInput type) {
         this.w.println("C " + slot + " " + button + " " + type.ordinal());
         List<ItemStack> before = new ArrayList<>();
         for (Slot s : this.menu.slots) {
            before.add(s.getItem().copy());
         }
         String extra = null;
         try {
            if (this.creative) {
               java.lang.reflect.Method m = Class.forName("CreativeGolden").getMethod("click", int.class, int.class, ContainerInput.class);
               try {
                  m.invoke(null, slot, button, type);
               } catch (java.lang.reflect.InvocationTargetException e) {
                  throw e.getCause();
               }
            } else {
               this.menu.clicked(slot, button, type, this.player);
            }
         } catch (Throwable t) {
            extra = "ex";
            this.exceptions++;
            noteEx("click " + type, t);
         }
         Int2ObjectMap<Boolean> changed = new Int2ObjectOpenHashMap<>();
         for (int i = 0; i < before.size(); i++) {
            if (!ItemStack.matches(before.get(i), this.menu.slots.get(i).getItem())) {
               changed.put(i, Boolean.TRUE);
            }
         }
         StringBuilder ch = new StringBuilder("ch=");
         changed.forEach((k, v) -> ch.append(k).append(','));
         dump(extra == null ? ch.toString() : extra + " " + ch);
      }

      void step() {
         this.stepCount++;
         if (!this.pending.isEmpty()) {
            int[] p = this.pending.remove(0);
            click(p[0], p[1], ContainerInput.QUICK_CRAFT);
            return;
         }
         int n = this.menu.slots.size();
         int r = this.rnd.nextInt(100);
         if (r < 60) {
            int t = this.rnd.nextInt(100);
            int slot = randomSlot();
            if (t < 40) {
               click(slot, this.rnd.nextInt(20) == 0 ? 2 + this.rnd.nextInt(3) : this.rnd.nextInt(2), ContainerInput.PICKUP);
            } else if (t < 58) {
               click(slot, this.rnd.nextInt(2), ContainerInput.QUICK_MOVE);
            } else if (t < 70) {
               int b = this.rnd.nextInt(100);
               click(slot, b < 78 ? this.rnd.nextInt(9) : b < 95 ? 40 : new int[]{9, 41, -1, 39}[this.rnd.nextInt(4)], ContainerInput.SWAP);
            } else if (t < 74) {
               click(slot, 2, ContainerInput.CLONE);
            } else if (t < 81) {
               click(slot, this.rnd.nextInt(2), ContainerInput.THROW);
            } else if (t < 90) {
               click(slot, this.rnd.nextInt(2), ContainerInput.PICKUP_ALL);
            } else {
               // a quick-craft drag
               int qt = this.rnd.nextInt(10) < 8 ? this.rnd.nextInt(2) : 2;
               if (this.rnd.nextInt(8) == 0) {
                  click(slot, this.rnd.nextInt(12), ContainerInput.QUICK_CRAFT);
                  return;
               }
               int adds = 1 + this.rnd.nextInt(6);
               for (int i = 0; i < adds; i++) {
                  int s = this.rnd.nextInt(10) == 0 ? randomSlot() : this.rnd.nextInt(n);
                  this.pending.add(new int[]{s, AbstractContainerMenu.getQuickcraftMask(1, qt)});
               }
               if (this.rnd.nextInt(10) != 0) {
                  this.pending.add(new int[]{-999, AbstractContainerMenu.getQuickcraftMask(2, qt)});
               }
               if (this.menu.getCarried().isEmpty() && this.rnd.nextInt(10) < 8) {
                  ItemStack s = randomStack();
                  this.w.println("K " + ref(s));
                  this.menu.setCarried(s);
                  dump(null);
               }
               click(-999, AbstractContainerMenu.getQuickcraftMask(0, qt), ContainerInput.QUICK_CRAFT);
            }
         } else if (r < 72) {
            int slot = !this.specialSlots.isEmpty() && this.rnd.nextInt(100) < 45 ? this.specialSlots.get(this.rnd.nextInt(this.specialSlots.size())) : this.rnd.nextInt(n);
            ItemStack s = this.rnd.nextInt(4) == 0 ? ItemStack.EMPTY : stackFor(slot);
            int stateId = this.rnd.nextInt(100);
            this.w.println("S " + slot + " " + stateId + " " + ref(s));
            String extra = null;
            try {
               this.menu.setItem(slot, stateId, s);
            } catch (Throwable t) {
               extra = "ex";
               noteEx("setItem", t);
            }
            dump(extra);
         } else if (r < 77) {
            ItemStack s = this.rnd.nextInt(3) == 0 ? ItemStack.EMPTY : randomStack();
            this.w.println("K " + ref(s));
            this.menu.setCarried(s);
            dump(null);
         } else if (r < 81) {
            int slot = this.rnd.nextInt(43);
            ItemStack s = this.rnd.nextInt(3) == 0 ? ItemStack.EMPTY : randomStack();
            this.w.println("W " + slot + " " + ref(s));
            this.inventory.setItem(slot, s);
            dump(null);
         } else if (r < 85) {
            int k = this.rnd.nextInt(5);
            if (k == 0) {
               boolean c = this.rnd.nextBoolean();
               this.player.getAbilities().instabuild = c;
               this.w.println("X instabuild " + (c ? 1 : 0));
            } else if (k == 1) {
               boolean c = this.rnd.nextBoolean();
               mode = c ? GameType.CREATIVE : GameType.SURVIVAL;
               this.w.println("X creative " + (c ? 1 : 0));
            } else if (k == 2) {
               this.player.experienceLevel = this.rnd.nextInt(45);
               this.w.println("X xp " + this.player.experienceLevel);
            } else if (k == 3) {
               canDrop = this.rnd.nextInt(4) != 0;
               this.w.println("X candrop " + (canDrop ? 1 : 0));
            } else {
               int sel = this.rnd.nextInt(9);
               this.inventory.setSelectedSlot(sel);
               this.w.println("X sel " + sel);
            }
            dump(null);
         } else if (r < 88) {
            int slot = this.rnd.nextInt(n);
            for (int t = 0; t < 12; t++) {
               int i = this.rnd.nextInt(n);
               if (this.menu.slots.get(i).getItem().has(DataComponents.BUNDLE_CONTENTS)) {
                  slot = i;
                  break;
               }
            }
            int sel = this.rnd.nextInt(5) - 1;
            this.w.println("G " + slot + " " + sel);
            dump(selectBundle(slot, sel));
            // as the screen would: only plain clicks on the hovered slot, then the selection is cleared
            int clicks = this.rnd.nextInt(3);
            for (int i = 0; i < clicks; i++) {
               click(slot, this.rnd.nextInt(2), ContainerInput.PICKUP);
            }
            this.w.println("G " + slot + " -1");
            dump(selectBundle(slot, -1));
         } else {
            special();
         }
      }

      String selectBundle(final int slot, final int sel) {
         try {
            this.menu.setSelectedBundleItemIndex(slot, sel);
            return null;
         } catch (Throwable t) {
            this.exceptions++;
            noteEx("selectBundle", t);
            if (exKinds.size() < 40) {
               System.out.println("golden: selectBundle threw on " + this.menu.slots.get(slot).getItem() + " " + this.menu.slots.get(slot).getItem().getComponentsPatch());
            }
            return "ex";
         }
      }

      void special() {
         int k = this.rnd.nextInt(10);
         String extra = null;
         try {
            if (k < 3 && !this.dataSlots.isEmpty()) {
               int id = this.rnd.nextInt(this.dataSlots.size());
               int v = this.rnd.nextInt(6) == 0 ? this.rnd.nextInt(300) - 2 : this.rnd.nextInt(4);
               if (this.kind.equals("anvil") || this.kind.equals("enchantment")) {
                  v = this.rnd.nextInt(45);
               }
               this.w.println("D " + id + " " + v);
               this.menu.setData(id, v);
            } else if (k < 6) {
               int id = this.rnd.nextInt(8) - 1;
               if (this.kind.equals("lectern")) {
                  id = new int[]{1, 2, 3, 3, 100, 107, 0}[this.rnd.nextInt(7)];
               }
               this.w.println("B " + id);
               extra = "ret=" + (this.menu.clickMenuButton(this.player, id) ? 1 : 0);
            } else if (this.menu instanceof AnvilMenu anvil) {
               String name = new String[]{"", "Blade", "Rock", "x", " ", "Diamond Sword", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}[this.rnd.nextInt(7)];
               this.w.println("N " + name.length() + " " + name);
               extra = "ret=" + (anvil.setItemName(name) ? 1 : 0);
            } else if (this.menu instanceof CrafterMenu crafter) {
               int slot = this.rnd.nextInt(9);
               boolean en = this.rnd.nextBoolean();
               this.w.println("Z " + slot + " " + (en ? 1 : 0));
               crafter.setSlotState(slot, en);
            } else if (this.menu instanceof MerchantMenu merchant) {
               if (this.rnd.nextInt(3) == 0 || merchant.getOffers().isEmpty()) {
                  MerchantOffers offers = new MerchantOffers();
                  int cnt = 1 + this.rnd.nextInt(5);
                  for (int i = 0; i < cnt; i++) {
                     ItemStack a = randomStack();
                     ItemStack b = randomStack();
                     if (this.rnd.nextInt(10) < 7) {
                        ItemStack held = this.menu.slots.get(this.rnd.nextInt(this.menu.slots.size())).getItem();
                        if (!held.isEmpty()) {
                           a = held.copy();
                        }
                     }
                     if (this.rnd.nextInt(10) < 6) {
                        ItemStack held = this.menu.slots.get(this.rnd.nextInt(this.menu.slots.size())).getItem();
                        if (!held.isEmpty()) {
                           b = held.copy();
                        }
                     }
                     ItemStack res = randomStack();
                     ItemCost ca = new ItemCost(a.typeHolder(), Math.max(1, a.getCount() / (1 + this.rnd.nextInt(3))), this.rnd.nextInt(3) == 0 ? DataComponentExactPredicate.allOf(a.getComponents()) : DataComponentExactPredicate.EMPTY);
                     Optional<ItemCost> cb = this.rnd.nextInt(3) == 0
                        ? Optional.of(new ItemCost(b.typeHolder(), Math.max(1, b.getCount() / 2), DataComponentExactPredicate.EMPTY))
                        : Optional.empty();
                     int maxUses = 1 + this.rnd.nextInt(4);
                     MerchantOffer o = new MerchantOffer(ca, cb, res, this.rnd.nextInt(maxUses + 1), maxUses, this.rnd.nextInt(10), this.rnd.nextInt(3) * 0.05F, this.rnd.nextInt(4));
                     o.setSpecialPriceDiff(this.rnd.nextInt(5) - 2);
                     offers.add(o);
                  }
                  RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
                  MerchantOffers.STREAM_CODEC.encode(b, offers);
                  byte[] bytes = new byte[b.readableBytes()];
                  b.getBytes(b.readerIndex(), bytes);
                  MerchantOffers decoded = MerchantOffers.STREAM_CODEC.decode(b);
                  this.w.println("O " + HEX.formatHex(bytes));
                  merchant.setOffers(decoded);
               } else {
                  int idx = this.rnd.nextInt(merchant.getOffers().size() + 1) - (this.rnd.nextInt(6) == 0 ? 1 : 0);
                  this.w.println("T " + idx);
                  merchant.setSelectionHint(idx);
                  merchant.tryMoveItems(idx);
               }
            } else {
               int id = this.rnd.nextInt(8) - 1;
               this.w.println("B " + id);
               extra = "ret=" + (this.menu.clickMenuButton(this.player, id) ? 1 : 0);
            }
         } catch (Throwable t) {
            extra = "ex";
            this.exceptions++;
            noteEx("special", t);
         }
         dump(extra);
      }

      void run(final int steps) {
         for (int i = 0; i < steps; i++) {
            step();
         }
      }
   }
}

abstract class FakePlayer extends Player {
   FakePlayer() {
      super(null, null);
   }

   @Override
   public GameType gameMode() {
      return Harness.mode;
   }

   @Override
   public boolean isSilent() {
      return true;
   }

   @Override
   public void playSound(final net.minecraft.sounds.SoundEvent sound, final float volume, final float pitch) {
   }

   @Override
   public String getPlainTextName() {
      return "fake";
   }

   @Override
   public boolean canDropItems() {
      return Harness.canDrop;
   }

   @Override
   public void handleCreativeModeItemDrop(final ItemStack stack) {
      Harness.creativeDrop(stack);
   }

   public net.minecraft.world.entity.item.ItemEntity drop(final ItemStack s, final boolean thrown, final net.minecraft.util.Prediction p) { Harness.dropped(s, thrown); return null; } //@26.3
   public net.minecraft.world.entity.item.ItemEntity drop(final ItemStack s, final boolean randomly, final boolean thrown) { Harness.dropped(s, thrown); return null; } //@pre
}

abstract class FakeLevel extends Level {
   FakeLevel() {
      super(null, null, null, null, true, false, 0L, 0);
   }

   @Override
   public RecipeAccess recipeAccess() {
      return Harness.recipes;
   }

   @Override
   public FeatureFlagSet enabledFeatures() {
      return Harness.features;
   }

   @Override
   public RegistryAccess registryAccess() {
      return Harness.access;
   }

   @Override
   public RandomSource getRandom() {
      return Harness.levelRandom;
   }

   public net.minecraft.world.item.alchemy.PotionBrewing potionBrewing() { return (net.minecraft.world.item.alchemy.PotionBrewing)Harness.potionBrewing; } //@pre
   public net.minecraft.world.level.block.entity.FuelValues fuelValues() { return (net.minecraft.world.level.block.entity.FuelValues)Harness.fuelValues; } //@pre
}
