package igolden;

import igolden.GenInteract.Case;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.Set;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;

/** The case sets of the interaction goldens. Everything is deterministic (fixed seeds, registry order). */
final class Cases {
   static final String ONLY = System.getProperty("golden.only");
   static final int STATES_PER_BLOCK = Integer.getInteger("golden.statesPerBlock", 12);

   static boolean want(final Block block, final Item item) {
      if (ONLY == null) {
         return true;
      }
      return block != null && block.getClass().getSimpleName().equals(ONLY) || item != null && item.getClass().getSimpleName().equals(ONLY)
         || item instanceof BlockItem bi && bi.getBlock().getClass().getSimpleName().equals(ONLY);
   }

   static Item item(final String path) {
      Optional<Item> i = BuiltInRegistries.ITEM.getOptional(Identifier.withDefaultNamespace(path));
      return i.orElse(null);
   }

   static List<Item> items(final String... paths) {
      List<Item> out = new ArrayList<>();
      for (String p : paths) {
         Item i = item(p);
         if (i != null) {
            out.add(i);
         }
      }
      return out;
   }

   /** Up to STATES_PER_BLOCK states of a block: the default state plus an even stride over the rest. */
   static List<BlockState> sampleStates(final Block block) {
      List<BlockState> all = block.getStateDefinition().getPossibleStates();
      Set<BlockState> out = new LinkedHashSet<>();
      out.add(block.defaultBlockState());
      int n = all.size();
      if (n <= STATES_PER_BLOCK) {
         out.addAll(all);
      } else {
         for (int i = 0; i < STATES_PER_BLOCK - 1; i++) {
            out.add(all.get((int)((long)i * n / (STATES_PER_BLOCK - 1)) % n));
         }
         out.add(all.get(n - 1));
      }
      return new ArrayList<>(out);
   }

   /** One block per Java block class (the first registered). */
   static List<Block> classRepresentatives() {
      Map<Class<?>, Block> reps = new LinkedHashMap<>();
      for (Block b : BuiltInRegistries.BLOCK) {
         reps.putIfAbsent(b.getClass(), b);
      }
      return new ArrayList<>(reps.values());
   }

   /** One item per Java item class, plus the items whose behaviour is data driven or block specific. */
   static List<Item> interestingItems() {
      Map<Class<?>, Item> reps = new LinkedHashMap<>();
      for (Item i : BuiltInRegistries.ITEM) {
         if (i != Items.AIR) {
            reps.putIfAbsent(i.getClass(), i);
         }
      }
      Set<Item> out = new LinkedHashSet<>(reps.values());
      out.addAll(items(
         "stick", "stone", "water_bucket", "lava_bucket", "bucket", "milk_bucket", "powder_snow_bucket", "glass_bottle", "potion", "honey_bottle", "honeycomb",
         "iron_axe", "iron_shovel", "iron_hoe", "iron_pickaxe", "iron_sword", "shears", "flint_and_steel", "fire_charge", "bone_meal", "white_dye", "red_dye", "ink_sac",
         "glow_ink_sac", "candle", "torch", "redstone_torch", "brush", "lead", "name_tag", "bow", "crossbow", "trident", "shield", "apple", "golden_apple", "bread",
         "cookie", "dried_kelp", "ender_pearl", "ender_eye", "snowball", "egg", "firework_rocket", "spyglass", "goat_horn", "map", "writable_book", "iron_helmet",
         "elytra", "carved_pumpkin", "pig_spawn_egg", "oak_boat", "minecart", "rail", "redstone", "string", "wheat_seeds", "wheat", "cocoa_beans", "sweet_berries",
         "glow_berries", "nether_wart", "kelp", "bamboo", "sugar_cane", "cactus", "vine", "lily_pad", "scaffolding", "white_bed", "oak_door", "oak_sign",
         "oak_hanging_sign", "white_banner", "skeleton_skull", "flower_pot", "poppy", "oak_sapling", "oak_slab", "oak_stairs", "cobblestone_wall", "oak_fence",
         "glass_pane", "chest", "hopper", "piston", "observer", "lever", "stone_button", "stone_pressure_plate", "tripwire_hook", "ladder", "snow", "white_carpet",
         "moss_carpet", "pointed_dripstone", "amethyst_cluster", "lantern", "iron_chain", "end_rod", "lightning_rod", "bell", "grindstone", "anvil", "turtle_egg",
         "sea_pickle", "cake", "gunpowder", "music_disc_13", "compass", "glowstone", "end_crystal", "armor_stand", "item_frame", "painting", "wind_charge", "mace",
         "nether_star", "book", "enchanted_book", "paper", "feather", "bowl", "mushroom_stew", "suspicious_stew", "rotten_flesh", "chorus_fruit", "totem_of_undying",
         "wooden_spear", "iron_spear", "bundle", "saddle", "white_wool", "sand", "gravel", "tnt", "sponge", "oak_log", "oak_leaves", "dirt", "grass_block", "farmland",
         "pitcher_pod", "torchflower_seeds", "beetroot_seeds", "melon_seeds", "carrot", "potato", "big_dripleaf", "small_dripleaf", "spore_blossom", "glow_lichen",
         "sculk_vein", "pink_petals", "leaf_litter", "sunflower", "tall_grass", "short_grass", "fern", "dead_bush", "seagrass", "brain_coral", "brain_coral_fan",
         "redstone_block", "repeater", "comparator", "daylight_detector", "note_block", "jukebox", "respawn_anchor", "lodestone", "composter", "cauldron", "lectern",
         "chiseled_bookshelf", "decorated_pot", "campfire", "beehive", "bee_nest", "barrel", "furnace", "crafting_table", "ender_chest", "shulker_box", "beacon",
         "conduit", "dragon_egg", "spawner", "light", "barrier", "structure_void", "debug_stick", "copper_ingot", "iron_ingot", "ominous_bottle", "trial_key",
         "ominous_trial_key", "heavy_core", "vault", "crafter", "copper_bulb", "oak_shelf", "copper_chest", "copper_golem_statue", "dried_ghast", "resin_clump",
         "firefly_bush", "cactus_flower", "wildflowers", "hanging_moss", "pale_moss_carpet", "creaking_heart", "open_eyeblossom", "frogspawn", "sniffer_egg"));
      out.remove(null);
      return new ArrayList<>(out);
   }

   static Case base(final int mode) {
      Case c = new Case();
      c.kind = 0;
      c.mode = mode;
      return c;
   }

   /** Every block (sampled states) used with an empty hand and with a plain block item, on two faces. */
   static void use(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      Item stoneItem = Items.STONE;
      for (Block block : BuiltInRegistries.BLOCK) {
         if (!want(block, null)) {
            continue;
         }
         List<BlockState> states = sampleStates(block);
         for (BlockState s : states) {
            for (Direction face : new Direction[]{Direction.UP, Direction.NORTH}) {
               for (Item held : new Item[]{null, stoneItem}) {
                  Case c = base(0);
                  c.block(0, 0, 0, s).block(0, -1, 0, stone);
                  c.main = held;
                  GenInteract.aim(c, 0, 0, 0, face, 0.5, 0.5, face == Direction.UP ? 30.0F : 180.0F, face == Direction.UP ? 60.0F : 10.0F);
                  out.add(c);
               }
            }
         }
         // sneaking, off hand only, adventure, spectator: default state
         BlockState d = block.defaultBlockState();
         for (int variant = 0; variant < 5; variant++) {
            Case c = base(variant == 3 ? 2 : variant == 4 ? 3 : 0);
            c.block(0, 0, 0, d).block(0, -1, 0, stone);
            switch (variant) {
               case 0 -> c.shift = true;
               case 1 -> {
                  c.shift = true;
                  c.main = stoneItem;
               }
               case 2 -> c.off = stoneItem;
               default -> c.main = stoneItem;
            }
            GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
            out.add(c);
         }
      }
   }

   /** Items against blocks: tools and data-driven items on every block, every interesting item on one block per class, every item on stone and in the air. */
   static void items(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      List<Item> tools = items("iron_axe", "iron_shovel", "iron_hoe", "shears", "honeycomb", "bone_meal", "flint_and_steel", "bucket", "water_bucket", "glass_bottle", "white_dye", "brush");
      for (Block block : BuiltInRegistries.BLOCK) {
         for (Item tool : tools) {
            if (!want(block, tool)) {
               continue;
            }
            Case c = base(0);
            c.block(0, 0, 0, block.defaultBlockState()).block(0, -1, 0, stone);
            c.main = tool;
            GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
            out.add(c);
         }
      }
      List<Item> interesting = interestingItems();
      for (Block block : classRepresentatives()) {
         for (Item it : interesting) {
            if (!want(block, it)) {
               continue;
            }
            for (int variant = 0; variant < 3; variant++) {
               Case c = base(variant == 2 ? 1 : 0);
               c.block(0, 0, 0, block.defaultBlockState()).block(0, -1, 0, stone);
               c.main = it;
               c.mainCount = 2;
               Direction face = variant == 1 ? Direction.WEST : Direction.UP;
               GenInteract.aim(c, 0, 0, 0, face, 0.5, 0.5, face == Direction.UP ? 30.0F : -90.0F, face == Direction.UP ? 60.0F : 10.0F);
               out.add(c);
            }
         }
      }
      for (Item it : BuiltInRegistries.ITEM) {
         if (it == Items.AIR || !want(null, it)) {
            continue;
         }
         // on top of stone: standing, sneaking, creative, in the off hand
         for (int variant = 0; variant < 4; variant++) {
            Case c = base(variant == 2 ? 1 : 0);
            c.block(0, 0, 0, stone);
            if (variant == 3) {
               c.off = it;
            } else {
               c.main = it;
            }
            c.shift = variant == 1;
            GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
            out.add(c);
         }
         // in the air: survival, creative, falling, with something else in the off hand
         for (int variant = 0; variant < 4; variant++) {
            Case c = base(variant == 1 ? 1 : 0);
            c.main = it;
            c.mainCount = 3;
            c.miss = true;
            c.onGround = variant != 2;
            if (variant == 3) {
               c.off = Items.SHIELD;
            }
            GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, -20.0F);
            out.add(c);
         }
      }
   }

   static final float[] YAWS = {20.0F, 110.0F, 200.0F, 290.0F, 45.5F, 135.5F, -45.5F, -135.5F};
   static final float[] PITCHES = {-70.0F, 10.0F, 70.0F, -40.0F, 40.0F};
   static final double[][] HITS = {{0.25, 0.25}, {0.75, 0.75}, {0.25, 0.75}, {0.75, 0.25}, {0.5, 0.5}};

   /** Every block item placed against stone from sampled faces, hit positions and view directions. */
   static void place(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      for (Item it : BuiltInRegistries.ITEM) {
         if (!(it instanceof BlockItem) || !want(null, it)) {
            continue;
         }
         Random r = new Random(0x601E + BuiltInRegistries.ITEM.getId(it));
         for (int i = 0; i < 36; i++) {
            Case c = base(i % 9 == 8 ? 1 : 0);
            c.block(0, 0, 0, stone);
            c.main = it;
            c.mainCount = 5;
            Direction face = Direction.values()[i % 6];
            double[] hit = HITS[r.nextInt(HITS.length)];
            GenInteract.aim(c, 0, 0, 0, face, hit[0], hit[1], YAWS[r.nextInt(YAWS.length)], PITCHES[r.nextInt(PITCHES.length)]);
            // a floor under the place position for some, so that things needing support can stand
            if (i >= 12 && face.getAxis() != Direction.Axis.Y) {
               c.block(face.getStepX(), -1, face.getStepZ(), stone);
            }
            c.shift = i % 7 == 6;
            out.add(c);
         }
      }
   }

   /** Placement into surroundings: connecting neighbours, fluids, replaceable blocks, same-block stacking, obstruction. */
   static void env(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      List<BlockState> neighbours = new ArrayList<>();
      for (String n : new String[]{"oak_fence", "cobblestone_wall", "glass_pane", "iron_bars", "oak_stairs", "oak_slab", "water", "lava", "short_grass", "snow", "fire",
         "oak_fence_gate", "chest", "redstone_wire", "oak_door", "oak_leaves", "tripwire", "vine", "ladder", "torch", "white_bed", "piston", "glass", "ice", "farmland",
         "sand", "sticky_piston", "hopper", "rail", "tall_grass", "kelp", "seagrass", "bubble_column", "scaffolding", "bamboo", "big_dripleaf", "pointed_dripstone",
         "chorus_plant", "nether_portal", "cactus", "sugar_cane", "oak_trapdoor", "oak_pressure_plate", "cobweb", "structure_void", "light", "moss_carpet", "pale_moss_carpet",
         "mangrove_roots", "copper_grate", "iron_chain", "lantern", "end_rod", "lightning_rod", "amethyst_cluster", "sea_pickle", "turtle_egg", "candle", "cake"}) {
         Optional<Block> b = BuiltInRegistries.BLOCK.getOptional(Identifier.withDefaultNamespace(n));
         b.ifPresent(block -> neighbours.add(block.defaultBlockState()));
      }
      Map<Class<?>, Item> reps = new LinkedHashMap<>();
      for (Item it : BuiltInRegistries.ITEM) {
         if (it instanceof BlockItem bi) {
            reps.putIfAbsent(bi.getBlock().getClass(), it);
         }
      }
      for (Item it : reps.values()) {
         if (!want(null, it)) {
            continue;
         }
         Block own = ((BlockItem)it).getBlock();
         Random r = new Random(0xE27 + BuiltInRegistries.ITEM.getId(it));
         // 1. a neighbour block next to / at the place position
         for (BlockState n : neighbours) {
            for (int k = 0; k < 4; k++) {
               Case c = base(0);
               c.main = it;
               c.mainCount = 5;
               Direction face = k == 0 ? Direction.UP : k == 1 ? Direction.NORTH : k == 2 ? Direction.EAST : Direction.DOWN;
               double[] hit = HITS[r.nextInt(HITS.length)];
               GenInteract.aim(c, 0, 0, 0, face, hit[0], hit[1], YAWS[r.nextInt(YAWS.length)], PITCHES[r.nextInt(PITCHES.length)]);
               c.block(0, 0, 0, stone);
               int px = face.getStepX(), py = face.getStepY(), pz = face.getStepZ();
               switch (r.nextInt(4)) {
                  case 0 -> c.block(px, py, pz, n); // at the place position (replace / waterlog / stack)
                  case 1 -> c.block(px + 1, py, pz, n).block(px, py - 1, pz, stone);
                  case 2 -> c.block(px, py, pz + 1, n).block(px - 1, py, pz, n);
                  default -> c.block(px, py + 1, pz, n).block(px, py - 1, pz, n);
               }
               out.add(c);
            }
         }
         // 2. clicking the block itself (stacking, double slabs, more candles) in every sampled state
         for (BlockState s : sampleStates(own)) {
            for (Direction face : Direction.values()) {
               Case c = base(0);
               c.main = it;
               c.mainCount = 5;
               double[] hit = HITS[r.nextInt(HITS.length)];
               GenInteract.aim(c, 0, 0, 0, face, hit[0], hit[1], YAWS[r.nextInt(YAWS.length)], PITCHES[r.nextInt(PITCHES.length)]);
               c.block(0, 0, 0, s).block(0, -1, 0, stone);
               out.add(c);
            }
         }
         // 3. the player standing in the place position
         for (Direction face : new Direction[]{Direction.UP, Direction.SOUTH}) {
            Case c = base(0);
            c.main = it;
            GenInteract.aim(c, 0, 0, 0, face, 0.5, 0.5, 0.0F, 45.0F);
            c.block(0, 0, 0, stone);
            c.x = GenInteract.TX + face.getStepX() + 0.5;
            c.y = GenInteract.TY + face.getStepY();
            c.z = GenInteract.TZ + face.getStepZ() + 0.5;
            out.add(c);
         }
      }
   }

   /** Left click: start + continue destroying every block with a set of tools, on the ground, in the air and in creative. */
   static void attack(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      List<Item> tools = new ArrayList<>();
      tools.add(null);
      tools.addAll(items("wooden_pickaxe", "iron_axe", "diamond_shovel", "netherite_hoe", "shears", "iron_sword", "golden_pickaxe", "stick", "iron_spear", "trident", "mace"));
      for (Block block : BuiltInRegistries.BLOCK) {
         for (Item tool : tools) {
            if (!want(block, tool)) {
               continue;
            }
            for (int variant = 0; variant < 3; variant++) {
               Case c = base(variant == 2 ? 1 : 0);
               c.kind = 1;
               c.continueTicks = 8;
               c.onGround = variant != 1;
               c.main = tool;
               c.block(0, 0, 0, block.defaultBlockState()).block(0, -1, 0, stone);
               GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
               out.add(c);
            }
         }
      }
      // breaking next to things that reshape (creative, instant)
      for (String n : new String[]{"oak_fence", "cobblestone_wall", "glass_pane", "oak_stairs", "redstone_wire", "snow", "water", "oak_door", "tripwire", "vine"}) {
         Optional<Block> b = BuiltInRegistries.BLOCK.getOptional(Identifier.withDefaultNamespace(n));
         if (b.isEmpty() || !want(b.get(), null)) {
            continue;
         }
         for (BlockState s : sampleStates(b.get())) {
            Case c = base(1);
            c.kind = 1;
            c.continueTicks = 2;
            c.block(0, 0, 0, stone).block(1, 0, 0, s).block(0, 0, 1, s).block(0, 1, 0, s).block(-1, 0, 0, s).block(1, -1, 0, stone).block(0, -1, 1, stone).block(-1, -1, 0, stone);
            GenInteract.aim(c, 0, 0, 0, Direction.NORTH, 0.5, 0.5, 0.0F, 10.0F);
            out.add(c);
         }
      }
   }

   // ---- block entity data (set "bedata") -------------------------------------------------------

   static final String RUN = "{text:\"run\",click_event:{action:\"run_command\",command:\"/say hi\"}}";
   static final String URL = "{text:\"url\",click_event:{action:\"open_url\",url:\"https://example.com\"}}";

   static String signText(final String first) {
      return "{messages:[" + first + ",\"\",\"\",\"\"]}";
   }

   /** Sign data a server sends: waxed or not, plain text, a run_command on the front or the back, other click events. */
   static final String[] SIGN_DATA = {
      "{is_waxed:1b,front_text:" + signText("\"plain\"") + "}",
      "{is_waxed:1b,front_text:" + signText(RUN) + "}",
      "{is_waxed:1b,back_text:" + signText(RUN) + "}",
      "{is_waxed:0b,front_text:" + signText(RUN) + ",back_text:" + signText(RUN) + "}",
      "{is_waxed:1b,front_text:" + signText(URL) + "}",
      "{is_waxed:1b,front_text:" + signText("[" + RUN + ",\"tail\"]") + "}",
      "{is_waxed:1b,front_text:" + signText("\"a\"") + ",back_text:" + signText(RUN) + "}",
   };

   /** Block entities with data the server sent (signs, decorated pots, shelves, campfires, jukeboxes, comparators). */
   static void bedata(final List<Case> out) {
      BlockState stone = Blocks.STONE.defaultBlockState();
      // signs: every kind, a few rotations, every data variant, sign applicators and hanging signs, both sides
      List<BlockState> signs = new ArrayList<>();
      for (int rot : new int[]{0, 4, 8, 12}) {
         signs.add(Blocks.OAK_SIGN.defaultBlockState().setValue(net.minecraft.world.level.block.StandingSignBlock.ROTATION, rot));
      }
      for (Direction d : new Direction[]{Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST}) {
         signs.add(Blocks.OAK_WALL_SIGN.defaultBlockState().setValue(net.minecraft.world.level.block.WallSignBlock.FACING, d));
      }
      for (int rot : new int[]{0, 8}) {
         signs.add(Blocks.OAK_HANGING_SIGN.defaultBlockState().setValue(net.minecraft.world.level.block.CeilingHangingSignBlock.ROTATION, rot));
      }
      for (Direction d : new Direction[]{Direction.NORTH, Direction.EAST}) {
         signs.add(Blocks.OAK_WALL_HANGING_SIGN.defaultBlockState().setValue(net.minecraft.world.level.block.WallHangingSignBlock.FACING, d));
      }
      List<Item> signItems = new ArrayList<>();
      signItems.add(null);
      signItems.addAll(items("red_dye", "glow_ink_sac", "ink_sac", "honeycomb", "oak_hanging_sign", "stone"));
      for (BlockState sign : signs) {
         if (!want(sign.getBlock(), null)) {
            continue;
         }
         boolean hanging = sign.getBlock() instanceof net.minecraft.world.level.block.CeilingHangingSignBlock;
         Direction[] faces = hanging ? new Direction[]{Direction.DOWN, Direction.NORTH} : new Direction[]{Direction.NORTH, Direction.SOUTH, Direction.EAST};
         for (String data : SIGN_DATA) {
            for (Item held : signItems) {
               for (Direction face : faces) {
                  Case c = base(0);
                  c.block(0, 0, 0, sign).block(0, 1, 0, stone).data(0, 0, 0, data);
                  c.main = held;
                  float yRot = switch (face) {
                     case NORTH -> 0.0F;
                     case SOUTH -> 180.0F;
                     case EAST -> 90.0F;
                     default -> 30.0F;
                  };
                  GenInteract.aim(c, 0, 0, 0, face, 0.5, 0.5, yRot, face == Direction.DOWN ? -60.0F : 10.0F);
                  out.add(c);
               }
            }
            // adventure mode (mayBuild false: no applicator use)
            Case c = base(2);
            c.block(0, 0, 0, sign).block(0, 1, 0, stone).data(0, 0, 0, data);
            c.main = item("red_dye");
            GenInteract.aim(c, 0, 0, 0, hanging ? Direction.DOWN : Direction.NORTH, 0.5, 0.5, hanging ? 30.0F : 0.0F, hanging ? -60.0F : 10.0F);
            out.add(c);
         }
      }
      // decorated pot, shelf, campfire: data the server sends, used with items and an empty hand
      String[][] others = {
         {"decorated_pot", "{sherds:[\"minecraft:brick\",\"minecraft:angler_pottery_sherd\",\"minecraft:brick\",\"minecraft:brick\"],item:{id:\"minecraft:diamond\",count:3}}"},
         {"decorated_pot", "{item:{id:\"minecraft:diamond\",count:64}}"},
         {"oak_shelf", "{Items:[{Slot:0b,id:\"minecraft:diamond\",count:1},{Slot:2b,id:\"minecraft:stone\",count:5}]}"},
         {"oak_shelf", "{Items:[{Slot:0b,id:\"minecraft:diamond\",count:1},{Slot:1b,id:\"minecraft:diamond\",count:1},{Slot:2b,id:\"minecraft:diamond\",count:1}]}"},
         {"campfire", "{Items:[{Slot:0b,id:\"minecraft:beef\",count:1},{Slot:1b,id:\"minecraft:beef\",count:1},{Slot:2b,id:\"minecraft:beef\",count:1},{Slot:3b,id:\"minecraft:beef\",count:1}],CookingTimes:[I;10,20,30,40],CookingTotalTimes:[I;600,600,600,600]}"},
         {"campfire", "{Items:[{Slot:0b,id:\"minecraft:beef\",count:1}],CookingTimes:[I;10,0,0,0],CookingTotalTimes:[I;600,0,0,0]}"},
      };
      List<Item> otherItems = new ArrayList<>();
      otherItems.add(null);
      otherItems.addAll(items("diamond", "stone", "beef", "iron_shovel", "water_bucket", "brush"));
      for (String[] o : others) {
         Block block = BuiltInRegistries.BLOCK.getValue(Identifier.withDefaultNamespace(o[0]));
         if (!want(block, null)) {
            continue;
         }
         for (BlockState st : sampleStates(block)) {
            for (Item held : otherItems) {
               for (Direction face : new Direction[]{Direction.UP, Direction.NORTH, Direction.SOUTH}) {
                  Case c = base(0);
                  c.block(0, 0, 0, st).block(0, -1, 0, stone).data(0, 0, 0, o[1]);
                  c.main = held;
                  GenInteract.aim(c, 0, 0, 0, face, 0.5, 0.5, face == Direction.SOUTH ? 180.0F : face == Direction.UP ? 30.0F : 0.0F, face == Direction.UP ? 60.0F : 10.0F);
                  out.add(c);
               }
            }
         }
      }
      // jukebox and comparator signals: a playing / finished jukebox and comparators with an output
      // signal next to the spot where a redstone-sensitive block is placed (placement reads
      // hasNeighborSignal); the block is placed on top of stone at (0,0,0), i.e. at (0,1,0)
      List<Item> placed = items("oak_door", "oak_trapdoor", "oak_fence_gate", "redstone_lamp", "note_block", "powered_rail", "iron_trapdoor", "copper_bulb");
      List<Object[]> sources = new ArrayList<>(); // state, snbt
      BlockState jukebox = Blocks.JUKEBOX.defaultBlockState().setValue(net.minecraft.world.level.block.JukeboxBlock.HAS_RECORD, true);
      sources.add(new Object[]{jukebox, "{RecordItem:{id:\"minecraft:music_disc_cat\",count:1},ticks_since_song_started:100L}"});
      sources.add(new Object[]{jukebox, "{RecordItem:{id:\"minecraft:music_disc_cat\",count:1},ticks_since_song_started:999999L}"});
      sources.add(new Object[]{jukebox, "{RecordItem:{id:\"minecraft:music_disc_11\",count:1}}"});
      sources.add(new Object[]{jukebox, "{RecordItem:{id:\"minecraft:music_disc_11\",count:1},ticks_since_song_started:0L}"});
      for (Direction facing : new Direction[]{Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST}) {
         for (boolean powered : new boolean[]{true, false}) {
            BlockState comparator = Blocks.COMPARATOR.defaultBlockState().setValue(net.minecraft.world.level.block.ComparatorBlock.FACING, facing)
               .setValue(net.minecraft.world.level.block.ComparatorBlock.POWERED, powered);
            sources.add(new Object[]{comparator, "{OutputSignal:15}"});
            sources.add(new Object[]{comparator, "{OutputSignal:0}"});
         }
      }
      for (Object[] src : sources) {
         BlockState st = (BlockState)src[0];
         if (!want(st.getBlock(), null)) {
            continue;
         }
         for (Item held : placed) {
            Case c = base(0);
            c.block(0, 0, 0, stone).block(1, 1, 0, st).block(1, 0, 0, stone).data(1, 1, 0, (String)src[1]);
            c.main = held;
            GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
            out.add(c);
         }
         // an empty hand on the source itself
         Case c = base(0);
         c.block(0, 0, 0, st).block(0, -1, 0, stone).data(0, 0, 0, (String)src[1]);
         GenInteract.aim(c, 0, 0, 0, Direction.UP, 0.5, 0.5, 30.0F, 60.0F);
         out.add(c);
      }
   }
}
