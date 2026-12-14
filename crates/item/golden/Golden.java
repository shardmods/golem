// golem-item golden harness.
//
// Boots the real game (registries + vanilla datapack, exactly like a dedicated server does), then
// writes into <out>/:
//   registries.txt  every static + client-synchronized registry, keys in network-id order
//   enums.txt       network id -> serialized name of every enum the item layer hashes
//   defaults.bin    per-item default DataComponentMap, encoded with the game's own stream codecs
//   stacks.txt      sample ItemStacks: network bytes (optional + untrusted), HashedStack bytes,
//                   per-component CRC32C hashes
//   misc.txt        samples of adjacent network types (slot/recipe displays, particles, ...)
// and <dbg>/stacks.debug.txt (NbtOps rendering of each hashed component, for diffing mismatches).
//
// Nothing here is hand-typed game data: every byte comes from the running game's own codecs.

import com.google.common.hash.HashCode;
import com.mojang.brigadier.StringReader;
import com.mojang.serialization.Codec;
import com.mojang.serialization.DataResult;
import com.mojang.serialization.Lifecycle;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.ByteArrayOutputStream;
import java.io.PrintWriter;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import net.minecraft.SharedConstants;
import net.minecraft.commands.Commands;
import net.minecraft.commands.arguments.item.ItemInput;
import net.minecraft.commands.arguments.item.ItemParser;
import net.minecraft.core.Holder;
import net.minecraft.core.LayeredRegistryAccess;
import net.minecraft.core.MappedRegistry;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentMap;
import net.minecraft.core.component.DataComponentPatch;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.TypedDataComponent;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.Tag;
import net.minecraft.network.HashedPatchMap;
import net.minecraft.network.HashedStack;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.VarInt;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.RegistryDataLoader;
import net.minecraft.resources.RegistryOps;
import net.minecraft.resources.ResourceKey;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.RegistryLayer;
import net.minecraft.server.WorldLoader;
import net.minecraft.server.packs.repository.PackRepository;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.util.HashOps;
import net.minecraft.util.StringRepresentable;
import net.minecraft.util.Util;
import net.minecraft.world.flag.FeatureFlags;
import net.minecraft.world.item.CreativeModeTab;
import net.minecraft.world.item.CreativeModeTabs;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.WorldDataConfiguration;
import net.minecraft.world.level.dimension.LevelStem;
import net.minecraft.world.level.levelgen.presets.WorldPresets;

public class Golden {
   static RegistryAccess.Frozen access;
   static net.minecraft.server.ReloadableServerResources managers;
   static HashedPatchMap.HashGenerator hasher;
   static RegistryOps<Tag> nbtOps;
   static PrintWriter stacksOut;
   static PrintWriter debugOut;
   static int sampleCount = 0;
   static int hashFailures = 0;
   static int rawCount = 0;
   static final Set<String> seenStacks = new HashSet<>();
   static final TreeMap<String, Integer> componentCoverage = new TreeMap<>();
   static final TreeMap<String, Integer> componentHashFail = new TreeMap<>();

   record Loaded(LayeredRegistryAccess<RegistryLayer> layers, net.minecraft.server.ReloadableServerResources managers) {
   }

   public static void main(final String[] args) throws Exception {
      String ver = args[0];
      Path out = Path.of(args[1]);
      Path dbg = Path.of(args[2]);
      Path give = Path.of(args[3]);
      Files.createDirectories(out);
      Files.createDirectories(dbg);
      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();
      Bootstrap.validate();

      PackRepository packs = ServerPacksSource.createVanillaTrustedRepository();
      WorldLoader.PackConfig packConfig = new WorldLoader.PackConfig(packs, WorldDataConfiguration.DEFAULT, false, true);
      WorldLoader.InitConfig init = new WorldLoader.InitConfig(packConfig, Commands.CommandSelection.DEDICATED, PermissionSet.ALL_PERMISSIONS);
      Loaded loaded = Util.<Loaded>blockUntilDone(
            executor -> WorldLoader.<Object, Loaded>load(init, context -> {
               return new WorldLoader.DataLoadOutput<Object>(null, context.datapackDimensions());
            }, (resources, mgrs, layers, cookie) -> new Loaded(layers, mgrs), Util.backgroundExecutor(), executor)
         )
         .get();
      access = loaded.layers().compositeAccess();
      managers = loaded.managers();
      RegistryOps<HashCode> hashOps = access.createSerializationContext(HashOps.CRC32C_INSTANCE);
      hasher = component -> ((HashCode)component.encodeValue(hashOps)
            .getOrThrow(msg -> new IllegalArgumentException("Failed to hash " + component + ": " + msg)))
         .asInt();
      nbtOps = access.createSerializationContext(NbtOps.INSTANCE);

      dumpRegistries(out.resolve("registries.txt"));
      dumpEnums(out.resolve("enums.txt"));
      dumpDefaults(out.resolve("defaults.bin"));
      stacksOut = new PrintWriter(Files.newBufferedWriter(out.resolve("stacks.txt"), StandardCharsets.UTF_8));
      debugOut = new PrintWriter(Files.newBufferedWriter(dbg.resolve("stacks.debug.txt"), StandardCharsets.UTF_8));
      dumpStacks(give);
      GoldenRaw.dump();
      System.out.println("[golden] raw samples=" + rawCount);
      stacksOut.close();
      debugOut.close();
      try (PrintWriter misc = new PrintWriter(Files.newBufferedWriter(out.resolve("misc.txt"), StandardCharsets.UTF_8))) {
         GoldenMisc.dump(misc, access, managers);
      }
      try (PrintWriter cov = new PrintWriter(Files.newBufferedWriter(dbg.resolve("coverage.txt"), StandardCharsets.UTF_8))) {
         for (DataComponentType<?> t : BuiltInRegistries.DATA_COMPONENT_TYPE) {
            String k = BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(t).toString();
            cov.println(k + "\t" + componentCoverage.getOrDefault(k, 0) + "\thashfail=" + componentHashFail.getOrDefault(k, 0));
         }
      }
      System.out.println("[golden " + ver + "] samples=" + sampleCount + " hashFailures=" + hashFailures);
      System.exit(0);
   }

   // ---------------------------------------------------------------- registries

   static String shortId(final Identifier id) {
      return id.getNamespace().equals("minecraft") ? id.getPath() : id.toString();
   }

   static void dumpRegistries(final Path path) throws Exception {
      Set<ResourceKey<? extends Registry<?>>> wanted = new LinkedHashSet<>();
      for (Registry<?> r : BuiltInRegistries.REGISTRY) {
         wanted.add(r.key());
      }
      for (RegistryDataLoader.RegistryData<?> d : RegistryDataLoader.SYNCHRONIZED_REGISTRIES) {
         wanted.add(d.key());
      }
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(path, StandardCharsets.UTF_8))) {
         for (ResourceKey<? extends Registry<?>> key : wanted) {
            Optional<? extends Registry<?>> reg = access.lookup((ResourceKey)key);
            if (reg.isEmpty()) {
               continue;
            }
            Registry<Object> r = (Registry<Object>)reg.get();
            w.println("@" + shortId(key.identifier()) + " " + r.size());
            for (int i = 0; i < r.size(); i++) {
               Object v = r.byId(i);
               w.println(shortId(r.getKey(v)));
            }
         }
      }
   }

   // ---------------------------------------------------------------- enums

   static final String[] ENUMS = {
      "net.minecraft.world.item.Rarity",
      "net.minecraft.world.item.DyeColor",
      "net.minecraft.world.item.ItemUseAnimation",
      "net.minecraft.world.item.SwingAnimationType",
      "net.minecraft.world.entity.EquipmentSlot",
      "net.minecraft.world.entity.EquipmentSlotGroup",
      "net.minecraft.world.entity.ai.attributes.AttributeModifier$Operation",
      "net.minecraft.world.item.component.FireworkExplosion$Shape",
      "net.minecraft.world.item.component.ItemAttributeModifiers$Display$Type",
      "net.minecraft.world.entity.animal.fox.Fox$Variant",
      "net.minecraft.world.entity.animal.fish.Salmon$Variant",
      "net.minecraft.world.entity.animal.parrot.Parrot$Variant",
      "net.minecraft.world.entity.animal.fish.TropicalFish$Pattern",
      "net.minecraft.world.entity.animal.cow.MushroomCow$Variant",
      "net.minecraft.world.entity.animal.rabbit.Rabbit$Variant",
      "net.minecraft.world.entity.animal.equine.Variant",
      "net.minecraft.world.entity.animal.equine.Llama$Variant",
      "net.minecraft.world.entity.animal.axolotl.Axolotl$Variant",
      "net.minecraft.world.entity.player.PlayerModelType",
      "net.minecraft.world.item.component.MapPostProcessing",
      "net.minecraft.world.item.crafting.CraftingBookCategory",
      "net.minecraft.world.item.crafting.CookingBookCategory",
   };

   static void dumpEnums(final Path path) throws Exception {
      try (PrintWriter w = new PrintWriter(Files.newBufferedWriter(path, StandardCharsets.UTF_8))) {
         for (String name : ENUMS) {
            Class<?> c;
            try {
               c = Class.forName(name);
            } catch (ClassNotFoundException e) {
               System.out.println("[golden] enum missing in this version: " + name);
               continue;
            }
            StreamCodec<ByteBuf, Object> sc = null;
            try {
               Field f = c.getDeclaredField("STREAM_CODEC");
               f.setAccessible(true);
               sc = (StreamCodec<ByteBuf, Object>)f.get(null);
            } catch (NoSuchFieldException e) {
            }
            String simple = name.substring(name.lastIndexOf('.') + 1).replace("$", ".");
            w.println("@" + simple);
            for (Object constant : c.getEnumConstants()) {
               int id = ((Enum<?>)constant).ordinal();
               if (sc != null) {
                  ByteBuf b = Unpooled.buffer();
                  sc.encode(b, constant);
                  id = VarInt.read(b);
               }
               String ser = constant instanceof StringRepresentable s ? s.getSerializedName() : ((Enum<?>)constant).name().toLowerCase();
               w.println(id + " " + ser);
            }
         }
      }
   }

   // ---------------------------------------------------------------- defaults

   static byte[] bytes(final ByteBuf b) {
      byte[] a = new byte[b.readableBytes()];
      b.getBytes(b.readerIndex(), a);
      return a;
   }

   static RegistryFriendlyByteBuf buf() {
      return new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
   }

   static String hex(final byte[] a) {
      StringBuilder sb = new StringBuilder(a.length * 2);
      for (byte x : a) {
         sb.append(Character.forDigit((x >> 4) & 15, 16)).append(Character.forDigit(x & 15, 16));
      }
      return sb.toString();
   }

   static void dumpDefaults(final Path path) throws Exception {
      LinkedHashMap<String, Integer> blobIndex = new LinkedHashMap<>();
      List<byte[]> blobs = new ArrayList<>();
      List<int[]> perItem = new ArrayList<>();
      for (int id = 0; id < BuiltInRegistries.ITEM.size(); id++) {
         Item item = BuiltInRegistries.ITEM.byId(id);
         DataComponentMap map = item.components();
         List<Integer> idx = new ArrayList<>();
         for (TypedDataComponent<?> c : map) {
            RegistryFriendlyByteBuf b = buf();
            TypedDataComponent.STREAM_CODEC.encode(b, c);
            byte[] a = bytes(b);
            String h = hex(a);
            Integer i = blobIndex.get(h);
            if (i == null) {
               i = blobs.size();
               blobIndex.put(h, i);
               blobs.add(a);
            }
            idx.add(i);
         }
         perItem.add(idx.stream().mapToInt(Integer::intValue).toArray());
      }
      ByteBuf o = Unpooled.buffer();
      VarInt.write(o, blobs.size());
      for (byte[] a : blobs) {
         VarInt.write(o, a.length);
         o.writeBytes(a);
      }
      VarInt.write(o, perItem.size());
      for (int[] idx : perItem) {
         VarInt.write(o, idx.length);
         for (int i : idx) {
            VarInt.write(o, i);
         }
      }
      Files.write(path, bytes(o));
   }

   // ---------------------------------------------------------------- stacks

   static <T> String debugNbt(final TypedDataComponent<T> c) {
      try {
         DataResult<Tag> r = c.encodeValue(nbtOps);
         return r.result().map(Tag::toString).orElse("<unencodable>");
      } catch (Throwable t) {
         return "<throws " + t + ">";
      }
   }

   /** Emits one sample. Returns false when the stack could not be network-encoded at all. */
   static boolean emit(final String label, final ItemStack stack) {
      byte[] opt;
      byte[] untrusted;
      try {
         RegistryFriendlyByteBuf b = buf();
         ItemStack.OPTIONAL_STREAM_CODEC.encode(b, stack);
         opt = bytes(b);
         b = buf();
         ItemStack.OPTIONAL_UNTRUSTED_STREAM_CODEC.encode(b, stack);
         untrusted = bytes(b);
         // The sample must also survive the real decoder, otherwise it is not something a server could send.
         ItemStack back = ItemStack.OPTIONAL_STREAM_CODEC.decode(new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(opt), access));
         RegistryFriendlyByteBuf b2 = buf();
         ItemStack.OPTIONAL_STREAM_CODEC.encode(b2, back);
         if (!java.util.Arrays.equals(bytes(b2), opt)) {
            // The game's own re-encode is not stable for this value (hash-ordered collections); still a valid sample.
         }
      } catch (Throwable t) {
         System.out.println("[golden] cannot encode " + label + ": " + t);
         return false;
      }
      String key = hex(opt);
      if (!seenStacks.add(key)) {
         return true;
      }
      StringBuilder comps = new StringBuilder();
      boolean allHashed = true;
      TreeMap<Integer, Integer> added = new TreeMap<>();
      TreeSet<Integer> removed = new TreeSet<>();
      if (!stack.isEmpty()) {
         DataComponentPatch.SplitResult split = stack.getComponentsPatch().split();
         for (TypedDataComponent<?> c : split.added()) {
            int tid = BuiltInRegistries.DATA_COMPONENT_TYPE.getId(c.type());
            String tname = BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(c.type()).toString();
            componentCoverage.merge(tname, 1, Integer::sum);
            String h;
            try {
               int v = hasher.apply(c);
               added.put(tid, v);
               h = Integer.toString(v);
            } catch (Throwable t) {
               allHashed = false;
               h = "!";
               componentHashFail.merge(tname, 1, Integer::sum);
            }
            if (comps.length() > 0) {
               comps.append(';');
            }
            comps.append(tid).append(':').append(h);
            debugOut.println(sampleCount + "\t" + tid + "\t" + tname + "\t" + h + "\t" + debugNbt(c));
         }
         for (DataComponentType<?> t : split.removed()) {
            removed.add(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(t));
         }
      }
      String hashed;
      if (!allHashed) {
         hashed = "!";
         hashFailures++;
      } else {
         ByteBuf o = Unpooled.buffer();
         if (stack.isEmpty()) {
            o.writeBoolean(false);
         } else {
            o.writeBoolean(true);
            VarInt.write(o, BuiltInRegistries.ITEM.getId(stack.getItem()));
            VarInt.write(o, stack.getCount());
            VarInt.write(o, added.size());
            for (Map.Entry<Integer, Integer> e : added.entrySet()) {
               VarInt.write(o, e.getKey());
               o.writeInt(e.getValue());
            }
            VarInt.write(o, removed.size());
            for (int r : removed) {
               VarInt.write(o, r);
            }
         }
         byte[] canonical = bytes(o);
         // Cross-check our canonical ordering against the game's own HashedStack codec + matching rule.
         HashedStack real = HashedStack.create(stack, hasher);
         HashedStack decoded = HashedStack.STREAM_CODEC.decode(new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(canonical), access));
         RegistryFriendlyByteBuf rb = buf();
         HashedStack.STREAM_CODEC.encode(rb, real);
         if (!decoded.matches(stack, hasher) || bytes(rb).length != canonical.length) {
            throw new IllegalStateException("canonical HashedStack mismatch for " + label);
         }
         hashed = hex(canonical);
      }
      stacksOut.println(label.replace('\t', ' ').replace('\n', ' ') + "\t" + hex(opt) + "\t" + hex(untrusted) + "\t" + hashed + "\t" + comps);
      sampleCount++;
      return true;
   }

   /** A sample given as raw wire bytes: recorded with what the real client decodes it into. */
   static void emitRaw(final String label, final byte[] opt) {
      ItemStack stack = ItemStack.OPTIONAL_STREAM_CODEC.decode(new RegistryFriendlyByteBuf(Unpooled.wrappedBuffer(opt), access));
      String key = hex(opt);
      if (!seenStacks.add(key)) {
         return;
      }
      if (System.getProperty("golden.probe") != null && label.contains(System.getProperty("golden.probe"))) {
         RegistryFriendlyByteBuf pb = buf();
         ItemStack.OPTIONAL_STREAM_CODEC.encode(pb, stack);
         System.out.println("[golden] PROBE " + label + "\n[golden]   in  " + key + "\n[golden]   out " + hex(bytes(pb)) + "\n[golden]   patch " + stack.getComponentsPatch());
      }
      StringBuilder comps = new StringBuilder();
      boolean allHashed = true;
      TreeMap<Integer, Integer> added = new TreeMap<>();
      TreeSet<Integer> removed = new TreeSet<>();
      DataComponentPatch.SplitResult split = stack.getComponentsPatch().split();
      for (TypedDataComponent<?> c : split.added()) {
         int tid = BuiltInRegistries.DATA_COMPONENT_TYPE.getId(c.type());
         String h;
         try {
            int v = hasher.apply(c);
            added.put(tid, v);
            h = Integer.toString(v);
         } catch (Throwable t) {
            allHashed = false;
            h = "!";
         }
         if (comps.length() > 0) {
            comps.append(';');
         }
         comps.append(tid).append(':').append(h);
         debugOut.println(sampleCount + "\t" + tid + "\t" + BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(c.type()) + "\t" + h + "\t" + debugNbt(c));
      }
      for (DataComponentType<?> t : split.removed()) {
         removed.add(BuiltInRegistries.DATA_COMPONENT_TYPE.getId(t));
      }
      String hashed = "!";
      if (allHashed) {
         ByteBuf o = Unpooled.buffer();
         o.writeBoolean(true);
         VarInt.write(o, BuiltInRegistries.ITEM.getId(stack.getItem()));
         VarInt.write(o, stack.getCount());
         VarInt.write(o, added.size());
         for (Map.Entry<Integer, Integer> e : added.entrySet()) {
            VarInt.write(o, e.getKey());
            o.writeInt(e.getValue());
         }
         VarInt.write(o, removed.size());
         for (int r : removed) {
            VarInt.write(o, r);
         }
         hashed = hex(bytes(o));
      }
      stacksOut.println(label.replace('\t', ' ').replace('\n', ' ') + "\t" + hex(opt) + "\t-\t" + hashed + "\t" + comps);
      sampleCount++;
      rawCount++;
   }

   static ItemStack withPatch(final Holder<Item> item, final int count, final DataComponentPatch patch) {
      return new ItemStack(item, count, patch);
   }

   static void dumpStacks(final Path giveFile) throws Exception {
      Registry<Item> items = BuiltInRegistries.ITEM;
      emit("empty", ItemStack.EMPTY);
      // 1. every item's default stack
      for (int id = 0; id < items.size(); id++) {
         Item item = items.byId(id);
         if (id == 0) {
            continue;
         }
         ItemStack s = new ItemStack(item);
         emit("default:" + shortId(items.getKey(item)), s);
         int max = s.getMaxStackSize();
         if (max > 1 && id % 7 == 0) {
            emit("defaultmax:" + shortId(items.getKey(item)), new ItemStack(item, max));
         }
      }
      // 2. pool of every distinct default component value
      LinkedHashMap<String, TypedDataComponent<?>> pool = new LinkedHashMap<>();
      Map<DataComponentType<?>, List<Item>> havers = new LinkedHashMap<>();
      for (int id = 1; id < items.size(); id++) {
         Item item = items.byId(id);
         for (TypedDataComponent<?> c : item.components()) {
            RegistryFriendlyByteBuf b = buf();
            TypedDataComponent.STREAM_CODEC.encode(b, c);
            pool.putIfAbsent(hex(bytes(b)), c);
            havers.computeIfAbsent(c.type(), k -> new ArrayList<>()).add(item);
         }
      }
      String[] bases = {"stick", "diamond_sword", "bundle", "player_head", "shulker_box", "written_book", "bread"};
      Map<DataComponentType<?>, List<TypedDataComponent<?>>> byType = new LinkedHashMap<>();
      for (TypedDataComponent<?> c : pool.values()) {
         byType.computeIfAbsent(c.type(), k -> new ArrayList<>()).add(c);
      }
      List<TypedDataComponent<?>> sampledPool = new ArrayList<>();
      for (List<TypedDataComponent<?>> values : byType.values()) {
         int cap = 24;
         for (int k = 0; k < Math.min(cap, values.size()); k++) {
            sampledPool.add(values.get((int)((long)k * values.size() / Math.min(cap, values.size()))));
         }
      }
      int n = 0;
      for (TypedDataComponent<?> c : sampledPool) {
         Item base = items.getValue(Identifier.withDefaultNamespace(bases[n % bases.length]));
         ItemStack s = new ItemStack(base, 1 + (n % 3));
         ((TypedDataComponent<Object>)c).applyTo(patched(s));
         emit("pool:" + shortId(items.getKey(base)) + "+" + BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(c.type()).getPath() + "#" + n, s);
         n++;
      }
      // transient (network-only) components: no Codec, so the item parser cannot build them
      try {
         ItemStack s = new ItemStack(items.getValue(Identifier.withDefaultNamespace("stick")));
         setRaw(s, "creative_slot_lock", net.minecraft.util.Unit.INSTANCE);
         emit("transient:creative_slot_lock", s);
         for (int cost : new int[]{0, 5, -3, 300}) {
            s = new ItemStack(items.getValue(Identifier.withDefaultNamespace("emerald")), 3);
            setRaw(s, "additional_trade_cost", cost);
            emit("transient:additional_trade_cost=" + cost, s);
         }
         for (Object v : Class.forName("net.minecraft.world.item.component.MapPostProcessing").getEnumConstants()) {
            s = new ItemStack(items.getValue(Identifier.withDefaultNamespace("filled_map")));
            setRaw(s, "map_post_processing", v);
            setRaw(s, "map_id", new net.minecraft.world.level.saveddata.maps.MapId(4));
            emit("transient:map_post_processing=" + v, s);
         }
      } catch (Throwable t) {
         System.out.println("[golden] transient samples skipped: " + t);
      }
      // 3. removed default components
      for (Map.Entry<DataComponentType<?>, List<Item>> e : havers.entrySet()) {
         List<Item> list = e.getValue();
         for (int k = 0; k < Math.min(3, list.size()); k++) {
            Item item = list.get((k * 97) % list.size());
            ItemStack s = new ItemStack(item);
            s.remove(e.getKey());
            emit("remove:" + shortId(items.getKey(item)) + "-" + BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(e.getKey()).getPath(), s);
         }
      }
      for (int id = 1; id < items.size(); id += 37) {
         Item item = items.byId(id);
         ItemStack s = new ItemStack(item);
         for (TypedDataComponent<?> c : item.components()) {
            s.remove(c.type());
         }
         emit("removeall:" + shortId(items.getKey(item)), s);
      }
      // 4. /give-style strings parsed by the game's own item parser
      List<TypedDataComponent<?>> givenComponents = new ArrayList<>();
      List<ItemStack> givenStacks = new ArrayList<>();
      ItemParser parser = new ItemParser(access);
      int giveOk = 0;
      int giveFail = 0;
      for (String line : Files.readAllLines(giveFile, StandardCharsets.UTF_8)) {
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
               throw new IllegalStateException("trailing data at " + reader.getCursor());
            }
            ItemStack s = withPatch(input.item(), count, input.components());
            if (emit("give:" + line, s)) {
               giveOk++;
               givenStacks.add(s);
               for (TypedDataComponent<?> c : s.getComponentsPatch().split().added()) {
                  givenComponents.add(c);
               }
            } else {
               giveFail++;
            }
         } catch (Throwable t) {
            giveFail++;
            System.out.println("[golden] give line rejected: " + line + "  -> " + t.getMessage());
         }
      }
      System.out.println("[golden] give lines ok=" + giveOk + " rejected=" + giveFail);
      // 5. creative tabs (real, game-built stacks: potions, enchanted books, fireworks, paintings, banners, ...)
      try {
         CreativeModeTabs.tryRebuildTabContents(FeatureFlags.DEFAULT_FLAGS, true, access);
         int t = 0;
         for (CreativeModeTab tab : CreativeModeTabs.allTabs()) {
            Collection<ItemStack> display = tab.getDisplayItems();
            int i = 0;
            for (ItemStack s : display) {
               if (!s.getComponentsPatch().isEmpty()) {
                  emit("tab" + t + ":" + shortId(items.getKey(s.getItem())) + "#" + i, s);
                  if (i % 5 == 0) {
                     givenStacks.add(s);
                  }
                  for (TypedDataComponent<?> c : s.getComponentsPatch().split().added()) {
                     if (i % 3 == 0) {
                        givenComponents.add(c);
                     }
                  }
               }
               i++;
            }
            t++;
         }
      } catch (Throwable t) {
         System.out.println("[golden] creative tabs unavailable: " + t);
      }
      // 6. seeded random combinations + nesting
      Random rnd = new Random(26);
      List<TypedDataComponent<?>> all = new ArrayList<>(sampledPool);
      all.addAll(givenComponents);
      for (int i = 0; i < 800; i++) {
         Item item = items.byId(1 + rnd.nextInt(items.size() - 1));
         ItemStack s = new ItemStack(item);
         int k = 1 + rnd.nextInt(6);
         for (int j = 0; j < k; j++) {
            TypedDataComponent<?> c = all.get(rnd.nextInt(all.size()));
            ((TypedDataComponent<Object>)c).applyTo(patched(s));
         }
         if (rnd.nextInt(4) == 0) {
            List<TypedDataComponent<?>> defaults = new ArrayList<>();
            item.components().forEach(defaults::add);
            if (!defaults.isEmpty()) {
               s.remove(defaults.get(rnd.nextInt(defaults.size())).type());
            }
         }
         s.setCount(1 + rnd.nextInt(Math.max(1, Math.min(99, s.getMaxStackSize()))));
         if (emit("combo#" + i, s) && i % 4 == 0) {
            givenStacks.add(s);
         }
      }
      // nested containers / bundles built from earlier samples, through the game's own parser-independent codecs
      for (int i = 0; i < 200; i++) {
         String kind = switch (i % 4) {
            case 0 -> "container";
            case 1 -> "bundle_contents";
            case 2 -> "charged_projectiles";
            default -> "use_remainder";
         };
         try {
            net.minecraft.nbt.ListTag list = new net.minecraft.nbt.ListTag();
            int k = kind.equals("use_remainder") ? 1 : 1 + rnd.nextInt(5);
            Tag single = null;
            for (int j = 0; j < k; j++) {
               ItemStack inner = givenStacks.get(rnd.nextInt(givenStacks.size()));
               if (inner.isEmpty()) {
                  continue;
               }
               Tag t = ItemStack.CODEC.encodeStart(nbtOps, inner).getOrThrow();
               single = t;
               if (kind.equals("container")) {
                  net.minecraft.nbt.CompoundTag slot = new net.minecraft.nbt.CompoundTag();
                  slot.putInt("slot", j * 3 + rnd.nextInt(3));
                  slot.put("item", t);
                  list.add(slot);
               } else {
                  list.add(t);
               }
            }
            DataComponentType<Object> type = (DataComponentType<Object>)BuiltInRegistries.DATA_COMPONENT_TYPE.getValue(Identifier.withDefaultNamespace(kind));
            Object value = type.codecOrThrow().parse(nbtOps, kind.equals("use_remainder") ? single : list).getOrThrow();
            ItemStack s = new ItemStack(items.getValue(Identifier.withDefaultNamespace(i % 2 == 0 ? "shulker_box" : "bundle")));
            s.set(type, value);
            if (emit("nested#" + i + ":" + kind, s) && i % 3 == 0) {
               givenStacks.add(s);
            }
         } catch (Throwable t) {
            System.out.println("[golden] nested sample " + i + " skipped: " + t.getMessage());
         }
      }
   }

   static void setRaw(final ItemStack s, final String type, final Object value) {
      DataComponentType<Object> t = (DataComponentType<Object>)BuiltInRegistries.DATA_COMPONENT_TYPE.getValue(Identifier.withDefaultNamespace(type));
      s.set(t, value);
   }

   /** The stack's mutable component map, reached reflectively (field is private). */
   static net.minecraft.core.component.PatchedDataComponentMap patched(final ItemStack s) {
      try {
         for (Field f : ItemStack.class.getDeclaredFields()) {
            if (f.getType() == net.minecraft.core.component.PatchedDataComponentMap.class && !Modifier.isStatic(f.getModifiers())) {
               f.setAccessible(true);
               return (net.minecraft.core.component.PatchedDataComponentMap)f.get(s);
            }
         }
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
      throw new IllegalStateException("no component map");
   }
}
