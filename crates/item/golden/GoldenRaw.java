// Hand-assembled wire bytes that a vanilla server would never produce but a third-party server
// legally could (non-canonical text NBT, patch entries equal to defaults, inline holders, ...).
// Each is decoded by the real client codec; the hashes recorded are what the real client computes
// from the stack it then holds. This pins down golem's decode -> canonical re-encode modelling.

import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.nbt.Tag;
import net.minecraft.nbt.TagParser;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.VarInt;
import net.minecraft.resources.Identifier;

public class GoldenRaw {
   record Comp(String type, Consumer<FriendlyByteBuf> body) {
   }

   static int item(final String name) {
      return BuiltInRegistries.ITEM.getId(BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(name)));
   }

   static int type(final String name) {
      var t = BuiltInRegistries.DATA_COMPONENT_TYPE.getValue(Identifier.withDefaultNamespace(name));
      if (t == null) {
         throw new IllegalArgumentException("no component " + name);
      }
      return BuiltInRegistries.DATA_COMPONENT_TYPE.getId(t);
   }

   static int reg(final String registry, final String name) {
      var r = (net.minecraft.core.Registry<Object>)Golden.access.lookupOrThrow(net.minecraft.resources.ResourceKey.createRegistryKey(Identifier.withDefaultNamespace(registry)));
      Object v = r.getValue(Identifier.parse(name));
      if (v == null) {
         throw new IllegalArgumentException("no " + name + " in " + registry);
      }
      return r.getId(v);
   }

   static Comp nbt(final String type, final String snbt) {
      return new Comp(type, b -> {
         try {
            Tag t = TagParser.create(net.minecraft.nbt.NbtOps.INSTANCE).parseFully(snbt);
            b.writeNbt(t);
         } catch (Exception e) {
            throw new RuntimeException(e);
         }
      });
   }

   static Comp varint(final String type, final int v) {
      return new Comp(type, b -> b.writeVarInt(v));
   }

   static Comp raw(final String type, final Consumer<FriendlyByteBuf> body) {
      return new Comp(type, body);
   }

   static void sample(final String label, final String itemName, final int count, final List<Comp> added, final String... removed) {
      try {
         FriendlyByteBuf b = new FriendlyByteBuf(Unpooled.buffer());
         b.writeVarInt(count);
         b.writeVarInt(item(itemName));
         b.writeVarInt(added.size());
         b.writeVarInt(removed.length);
         for (Comp c : added) {
            b.writeVarInt(type(c.type()));
            c.body().accept(b);
         }
         for (String r : removed) {
            b.writeVarInt(type(r));
         }
         Golden.emitRaw("raw:" + label, Golden.bytes(b));
      } catch (Throwable t) {
         System.out.println("[golden] raw sample skipped: " + label + " -> " + t);
      }
   }

   static void text(final String snbt) {
      sample("custom_name=" + snbt, "stick", 1, List.of(nbt("custom_name", snbt)));
   }

   static void dump() {
      // patch entries the client's PatchedDataComponentMap.fromPatch throws away
      sample("default max_stack_size", "stone", 3, List.of(varint("max_stack_size", 64)));
      sample("default damage+rarity", "diamond_sword", 1, List.of(varint("damage", 0), varint("rarity", 0), varint("repair_cost", 0)));
      sample("default + real", "diamond_sword", 1, List.of(varint("damage", 0), varint("repair_cost", 4)));
      sample("remove absent", "stick", 2, List.of(), "food", "damage");
      sample("remove absent + present", "bread", 2, List.of(), "damage", "food");
      sample("default lore + enchantments", "stick", 1, List.of(raw("lore", b -> b.writeVarInt(0)), raw("enchantments", b -> b.writeVarInt(0))));

      // text components in forms the vanilla encoder never emits
      text("{text:\"collapsible\"}");
      text("{text:\"b\",bold:1b}");
      text("{text:\"b\",bold:1}");
      text("{text:\"b\",bold:2b,italic:0}");
      text("{text:\"b\",bold:0.0f}");
      text("[\"a\",\"b\"]");
      text("[\"solo\"]");
      text("[{text:\"a\",color:\"red\"},{text:\"b\"}]");
      text("[{text:\"a\",extra:[\"x\"]},\"b\",[\"c\",\"d\"]]");
      text("{text:\"a\",color:\"#ff00aa\"}");
      text("{text:\"a\",color:\"#FF5555\"}");
      text("{text:\"a\",color:\"#f\"}");
      text("{text:\"a\",unknown:1,another:{x:1}}");
      text("{type:\"text\",text:\"a\",translate:\"ignored\"}");
      text("{type:\"translatable\",translate:\"k\",text:\"ignored\"}");
      text("{text:\"both\",translate:\"k\"}");
      text("{keybind:\"k\",translate:\"t\"}");
      text("{translate:\"k\",with:[1,2]}");
      text("{translate:\"k\",with:[I;1,2]}");
      text("{translate:\"k\",with:[B;1b,2b]}");
      text("{translate:\"k\",with:[L;5L]}");
      text("{translate:\"k\",with:[]}");
      text("{translate:\"k\",with:[{text:\"collapses\"},{text:\"x\",bold:1b},[\"l1\",\"l2\"]]}");
      text("{translate:\"k\",with:[1b,\"s\",{text:\"c\"}]}");
      text("{translate:\"k\",fallback:5}");
      text("{text:\"a\",shadow_color:[0.5f,0.25f,1.0f,1.0f]}");
      text("{text:\"a\",shadow_color:[0.5d,0.25d,1.0d,0.0d]}");
      text("{text:\"a\",shadow_color:5b}");
      text("{text:\"a\",shadow_color:7L}");
      text("{text:\"a\",font:\"alt\"}");
      text("{text:\"a\",font:\"other:f\"}");
      text("{text:\"a\",insertion:\"\"}");
      text("{text:\"a\",hover_event:{action:\"show_item\",id:\"stone\",count:1}}");
      text("{text:\"a\",hover_event:{action:\"show_item\",id:\"minecraft:stone\",count:2b}}");
      text("{text:\"a\",hover_event:{action:\"show_item\",id:\"minecraft:stone\",components:{}}}");
      text("{text:\"a\",hover_event:{action:\"show_item\",id:\"diamond_sword\",components:{\"minecraft:damage\":5,\"minecraft:unbreakable\":{},enchantment_glint_override:1b,custom_name:{text:\"n\",italic:0b},lore:[\"l\",{text:\"m\",bold:1b}],\"!minecraft:weapon\":{},food:{nutrition:1,saturation:2.0f,can_always_eat:1b},tool:{rules:[{blocks:\"minecraft:stone\",correct_for_drops:1b}],can_destroy_blocks_in_creative:0b},consumable:{has_consume_particles:0b,on_consume_effects:[{type:\"minecraft:apply_effects\",effects:[{id:\"minecraft:speed\",ambient:1b,show_icon:0b}]}]},potion_contents:\"minecraft:healing\",written_book_content:{title:\"t\",author:\"a\",resolved:1b,pages:[\"p\",{raw:{text:\"q\",bold:1b}}]},container:[{slot:0,item:{id:\"minecraft:stick\",components:{\"minecraft:enchantment_glint_override\":0b}}},{slot:1,item:\"minecraft:stone\"}],fireworks:{flight_duration:2b,explosions:[{shape:\"star\",has_trail:1b}]},equippable:{slot:\"head\",swappable:0b},custom_model_data:{flags:[1b,0b]},tooltip_display:{hide_tooltip:1b},use_effects:{can_sprint:1b},lodestone_tracker:{tracked:0b},piercing_weapon:{dismounts:1b},attribute_modifiers:[{type:\"minecraft:attack_damage\",id:\"a:b\",amount:1.0d,operation:\"add_value\",display:{type:\"override\",value:{text:\"v\",bold:1b}}}],bundle_contents:[{id:\"minecraft:stick\",components:{\"minecraft:custom_name\":\"inner\"}}],use_remainder:\"minecraft:bowl\",death_protection:{death_effects:[{type:\"minecraft:clear_all_effects\"}]},firework_explosion:{shape:\"burst\",has_twinkle:1b},writable_book_content:{pages:[\"x\",{raw:\"y\",filtered:\"z\"}]},trim:{material:\"minecraft:gold\",pattern:\"minecraft:coast\"},custom_data:{flag:1b}}}}");
      text("{text:\"a\",hover_event:{action:\"show_entity\",id:\"pig\",uuid:\"01234567-89ab-cdef-0123-456789abcdef\"}}");
      text("{text:\"a\",hover_event:{action:\"show_entity\",id:\"minecraft:pig\",uuid:[1,2,3,4],name:{text:\"n\"}}}");
      text("{text:\"a\",hover_event:{action:\"show_text\",value:{text:\"collapses\"}}}");
      text("{text:\"a\",click_event:{action:\"change_page\",page:2b}}");
      text("{text:\"a\",click_event:{action:\"custom\",id:\"evt\",payload:[1,\"x\",{a:1b}]}}");
      text("{text:\"a\",click_event:{action:\"show_dialog\",dialog:\"server_links\"}}");
      text("{text:\"a\",extra:[{text:\"b\"},\"c\",{text:\"d\",extra:[{text:\"e\"}]}]}");
      text("{text:\"\",extra:[\"only extra\"]}");
      text("{selector:\"@p\",separator:{text:\"sep\"}}");
      text("{nbt:\"a\",entity:\"@s\",interpret:1b,plain:0b}");
      text("{nbt:\"a\",source:\"storage\",storage:\"foo\",interpret:0}");
      text("{nbt:\"a\",block:\"1 2 3\",entity:\"@s\"}");
      text("{object:\"atlas\",sprite:\"item/stick\",atlas:\"blocks\"}");
      text("{sprite:\"minecraft:item/stick\",atlas:\"minecraft:items\"}");
      text("{player:{name:\"N\",id:[I;1,2,3,4],properties:[{name:\"textures\",value:\"v\"}]},hat:1b}");
      text("{player:{id:[I;1,2,3,4]},hat:0b}");
      text("{player:{name:\"N\",properties:{textures:[\"a\"]}}}");
      text("{score:{name:\"n\",objective:\"o\"},text:\"t\"}");
      sample("lore mixed", "stick", 1, List.of(raw("lore", b -> {
         b.writeVarInt(3);
         for (String s : new String[]{"{text:\"x\"}", "[\"a\",{text:\"b\",bold:1b}]", "\"plain\""}) {
            try {
               b.writeNbt(TagParser.create(net.minecraft.nbt.NbtOps.INSTANCE).parseFully(s));
            } catch (Exception e) {
               throw new RuntimeException(e);
            }
         }
      })));
      sample("item_name compound", "stick", 1, List.of(nbt("item_name", "{text:\"n\"}")));

      // identifiers without namespace
      sample("item_model bare", "stick", 1, List.of(raw("item_model", b -> b.writeUtf("foo/bar"))));
      sample("tooltip_style bare", "stick", 1, List.of(raw("tooltip_style", b -> b.writeUtf("fancy"))));
      sample("note_block_sound bare", "stick", 1, List.of(raw("note_block_sound", b -> b.writeUtf("entity.pig.ambient"))));
      sample("break_sound direct bare", "stick", 1, List.of(raw("break_sound", b -> {
         b.writeVarInt(0);
         b.writeUtf("custom_sound");
         b.writeBoolean(false);
      })));
      sample("use_cooldown bare group", "stick", 1, List.of(raw("use_cooldown", b -> {
         b.writeFloat(2.0F);
         b.writeBoolean(true);
         b.writeUtf("grp");
      })));
      sample("lodestone bare dimension", "compass", 1, List.of(raw("lodestone_tracker", b -> {
         b.writeBoolean(true);
         b.writeUtf("overworld");
         b.writeBlockPos(new net.minecraft.core.BlockPos(1, 2, 3));
         b.writeBoolean(true);
      })));

      // normalisations in value constructors
      sample("tooltip_display duplicates", "stick", 1, List.of(raw("tooltip_display", b -> {
         b.writeBoolean(false);
         b.writeVarInt(4);
         b.writeVarInt(type("lore"));
         b.writeVarInt(type("damage"));
         b.writeVarInt(type("lore"));
         b.writeVarInt(type("enchantments"));
      })));
      for (int amp : new int[]{127, 128, 255, 256, 300, -1, -200}) {
         sample("potion amplifier " + amp, "potion", 1, List.of(raw("potion_contents", b -> {
            b.writeBoolean(false);
            b.writeBoolean(false);
            b.writeVarInt(1);
            b.writeVarInt(reg("mob_effect", "speed"));
            b.writeVarInt(amp);
            b.writeVarInt(100);
            b.writeBoolean(false);
            b.writeBoolean(true);
            b.writeBoolean(true);
            b.writeBoolean(true);
            b.writeVarInt(amp + 3);
            b.writeVarInt(-5);
            b.writeBoolean(true);
            b.writeBoolean(false);
            b.writeBoolean(false);
            b.writeBoolean(false);
            b.writeBoolean(false);
         })));
      }
      for (int dur : new int[]{127, 128, 200, 255}) {
         sample("fireworks duration " + dur, "firework_rocket", 1, List.of(raw("fireworks", b -> {
            b.writeVarInt(dur);
            b.writeVarInt(0);
         })));
      }
      sample("profile interleaved properties", "player_head", 1, List.of(raw("profile", b -> {
         b.writeBoolean(true);
         b.writeUUID(new java.util.UUID(1L, 2L));
         b.writeUtf("Name");
         b.writeVarInt(4);
         String[][] props = {{"a", "1"}, {"b", "2"}, {"a", "3"}, {"c", "4"}};
         for (String[] p : props) {
            b.writeUtf(p[0]);
            b.writeUtf(p[1]);
            b.writeBoolean(false);
         }
         b.writeBoolean(false);
         b.writeBoolean(false);
         b.writeBoolean(false);
         b.writeBoolean(false);
      })));
      sample("profile partial both, no props", "player_head", 1, List.of(raw("profile", b -> {
         b.writeBoolean(false);
         b.writeBoolean(true);
         b.writeUtf("Name");
         b.writeBoolean(true);
         b.writeUUID(new java.util.UUID(3L, 4L));
         b.writeVarInt(0);
         b.writeBoolean(false);
         b.writeBoolean(false);
         b.writeBoolean(false);
         b.writeBoolean(true);
         b.writeBoolean(false);
      })));
      sample("enchantments duplicate key", "diamond_sword", 1, List.of(raw("enchantments", b -> {
         b.writeVarInt(3);
         b.writeVarInt(reg("enchantment", "sharpness"));
         b.writeVarInt(1);
         b.writeVarInt(reg("enchantment", "unbreaking"));
         b.writeVarInt(2);
         b.writeVarInt(reg("enchantment", "sharpness"));
         b.writeVarInt(5);
      })));
      sample("block_state duplicate key", "oak_stairs", 1, List.of(raw("block_state", b -> {
         b.writeVarInt(3);
         b.writeUtf("facing");
         b.writeUtf("north");
         b.writeUtf("half");
         b.writeUtf("top");
         b.writeUtf("facing");
         b.writeUtf("south");
      })));
      sample("entity_data with id inside", "pig_spawn_egg", 1, List.of(raw("entity_data", b -> {
         b.writeVarInt(reg("entity_type", "pig"));
         try {
            b.writeNbt(TagParser.create(net.minecraft.nbt.NbtOps.INSTANCE).parseFully("{id:\"minecraft:cow\",NoAI:1b}"));
         } catch (Exception e) {
            throw new RuntimeException(e);
         }
      })));
      sample("container sparse", "shulker_box", 1, List.of(raw("container", b -> {
         b.writeVarInt(4);
         b.writeBoolean(false);
         b.writeBoolean(true);
         b.writeVarInt(item("stone"));
         b.writeVarInt(5);
         b.writeVarInt(0);
         b.writeVarInt(0);
         b.writeBoolean(false);
         b.writeBoolean(false);
      })));
      sample("container all empty", "shulker_box", 1, List.of(raw("container", b -> {
         b.writeVarInt(2);
         b.writeBoolean(false);
         b.writeBoolean(false);
      })));
      sample("nested default-equal patch", "bundle", 1, List.of(raw("bundle_contents", b -> {
         b.writeVarInt(1);
         b.writeVarInt(item("stone"));
         b.writeVarInt(2);
         b.writeVarInt(1);
         b.writeVarInt(1);
         b.writeVarInt(type("max_stack_size"));
         b.writeVarInt(64);
         b.writeVarInt(type("food"));
      })));
      sample("custom_data list wrappers", "stick", 1, List.of(raw("custom_data", b -> {
         net.minecraft.nbt.CompoundTag root = new net.minecraft.nbt.CompoundTag();
         net.minecraft.nbt.ListTag mixed = new net.minecraft.nbt.ListTag();
         mixed.add(net.minecraft.nbt.IntTag.valueOf(1));
         mixed.add(net.minecraft.nbt.StringTag.valueOf("two"));
         net.minecraft.nbt.CompoundTag three = new net.minecraft.nbt.CompoundTag();
         three.putInt("three", 3);
         mixed.add(three);
         net.minecraft.nbt.CompoundTag wrapperLike = new net.minecraft.nbt.CompoundTag();
         wrapperLike.putInt("", 5);
         mixed.add(wrapperLike);
         root.put("l", mixed);
         net.minecraft.nbt.ListTag wrappers = new net.minecraft.nbt.ListTag();
         net.minecraft.nbt.CompoundTag w1 = new net.minecraft.nbt.CompoundTag();
         w1.putString("", "x");
         wrappers.add(w1);
         net.minecraft.nbt.CompoundTag w2 = new net.minecraft.nbt.CompoundTag();
         w2.putInt("k", 2);
         wrappers.add(w2);
         root.put("w", wrappers);
         net.minecraft.nbt.CompoundTag e = new net.minecraft.nbt.CompoundTag();
         e.putInt("", 7);
         root.put("e", e);
         b.writeNbt(root);
      })));
      sample("attribute id bare", "diamond_sword", 1, List.of(raw("attribute_modifiers", b -> {
         b.writeVarInt(1);
         b.writeVarInt(reg("attribute", "attack_damage"));
         b.writeUtf("bare_id");
         b.writeDouble(-0.0);
         b.writeVarInt(0);
         b.writeVarInt(0);
         b.writeVarInt(0);
      })));
      sample("float default exactness", "stick", 1, List.of(raw("weapon", b -> {
         b.writeVarInt(1);
         b.writeFloat(0.0F);
      }), raw("use_effects", b -> {
         b.writeBoolean(false);
         b.writeBoolean(true);
         b.writeFloat(0.2F);
      }), raw("attack_range", b -> {
         b.writeFloat(0.0F);
         b.writeFloat(3.0F);
         b.writeFloat(0.0F);
         b.writeFloat(5.0F);
         b.writeFloat(0.3F);
         b.writeFloat(Float.intBitsToFloat(Float.floatToIntBits(1.0F) + 1));
      })));

      // inline holders whose Codec is registry-fixed (network-only values; hashing must fail)
      sample("jukebox direct", "stick", 1, List.of(raw("jukebox_playable", b -> {
         b.writeVarInt(0);
         b.writeVarInt(reg("sound_event", "music_disc.cat") + 1);
         b.writeNbt(net.minecraft.nbt.StringTag.valueOf("Inline song"));
         b.writeFloat(12.5F);
         b.writeVarInt(7);
      })));
      sample("painting direct", "painting", 1, List.of(raw("painting/variant", b -> {
         b.writeVarInt(0);
         b.writeVarInt(2);
         b.writeVarInt(3);
         b.writeUtf("minecraft:custom_painting");
         b.writeBoolean(true);
         b.writeNbt(net.minecraft.nbt.StringTag.valueOf("Title"));
         b.writeBoolean(false);
      })));
      sample("painting ref", "painting", 1, List.of(raw("painting/variant", b -> b.writeVarInt(3))));
      sample("jukebox ref", "stick", 1, List.of(raw("jukebox_playable", b -> b.writeVarInt(2))));
      sample("trim direct pattern", "iron_helmet", 1, List.of(raw("trim", b -> {
         b.writeVarInt(reg("trim_material", "gold") + 1);
         b.writeVarInt(0);
         b.writeUtf("minecraft:custom_pattern");
         b.writeNbt(net.minecraft.nbt.StringTag.valueOf("Custom pattern"));
         b.writeBoolean(true);
      })));
   }
}
