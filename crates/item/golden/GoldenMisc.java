// Samples of the adjacent network types (one `kind<TAB>hex` line each): particles, slot / recipe
// displays, ingredients, recipe display entries, trades, number formats, bound chat types.

import com.mojang.brigadier.StringReader;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.PrintWriter;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Optional;
import java.util.Set;
import net.minecraft.commands.arguments.ParticleArgument;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.particles.ParticleOptions;
import net.minecraft.core.particles.ParticleType;
import net.minecraft.core.particles.ParticleTypes;
import net.minecraft.core.particles.SimpleParticleType;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.chat.ChatType;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.Style;
import net.minecraft.network.chat.numbers.BlankFormat;
import net.minecraft.network.chat.numbers.FixedFormat;
import net.minecraft.network.chat.numbers.NumberFormat;
import net.minecraft.network.chat.numbers.NumberFormatTypes;
import net.minecraft.network.chat.numbers.StyledFormat;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.item.crafting.Ingredient;
import net.minecraft.world.item.crafting.RecipeHolder;
import net.minecraft.world.item.crafting.display.RecipeDisplay;
import net.minecraft.world.item.crafting.display.RecipeDisplayEntry;
import net.minecraft.world.item.crafting.display.SlotDisplay;
import net.minecraft.world.item.trading.ItemCost;
import net.minecraft.world.item.trading.MerchantOffer;
import net.minecraft.world.item.trading.MerchantOffers;

public class GoldenMisc {
   static PrintWriter out;
   static RegistryAccess.Frozen access;
   static final Set<String> seen = new HashSet<>();
   static int count = 0;

   static <T> void emit(final String kind, final StreamCodec<? super RegistryFriendlyByteBuf, T> codec, final T value) {
      try {
         RegistryFriendlyByteBuf b = new RegistryFriendlyByteBuf(Unpooled.buffer(), access);
         codec.encode(b, value);
         String hex = Golden.hex(Golden.bytes(b));
         if (seen.add(kind + hex)) {
            out.println(kind + "\t" + hex);
            count++;
         }
      } catch (Throwable t) {
         System.out.println("[golden] misc " + kind + " skipped: " + t);
      }
   }

   static void particle(final String spec) {
      try {
         ParticleOptions p = ParticleArgument.readParticle(new StringReader(spec), access);
         emit("particle", ParticleTypes.STREAM_CODEC, p);
      } catch (Throwable t) {
         System.out.println("[golden] particle rejected: " + spec + " -> " + t.getMessage());
      }
   }

   static void dump(final PrintWriter writer, final RegistryAccess.Frozen registryAccess, final net.minecraft.server.ReloadableServerResources managers) throws Exception {
      out = writer;
      access = registryAccess;
      // ---- particles: every simple type, plus parsed samples of every parameterised type
      for (ParticleType<?> t : BuiltInRegistries.PARTICLE_TYPE) {
         if (t instanceof SimpleParticleType simple) {
            emit("particle", ParticleTypes.STREAM_CODEC, simple);
         }
      }
      String[] particles = {
         "block{block_state:\"minecraft:stone\"}",
         "block{block_state:{Name:\"minecraft:oak_stairs\",Properties:{facing:\"east\",half:\"top\"}}}",
         "block_marker{block_state:\"minecraft:barrier\"}",
         "falling_dust{block_state:\"minecraft:sand\"}",
         "dust_pillar{block_state:\"minecraft:redstone_block\"}",
         "block_crumble{block_state:\"minecraft:dirt\"}",
         "dust{color:[1.0f,0.0f,0.0f],scale:1.0f}",
         "dust{color:16711935,scale:3.5f}",
         "dust_color_transition{from_color:[1.0f,0.0f,0.0f],to_color:[0.0f,0.0f,1.0f],scale:2.0f}",
         "effect{color:16711680,power:1.0f}",
         "effect{color:[0.1f,0.2f,0.3f],power:0.5f}",
         "instant_effect{color:255,power:2.0f}",
         "entity_effect{color:[0.1f,0.2f,0.3f,0.4f]}",
         "entity_effect{color:-16711936}",
         "tinted_leaves{color:65280}",
         "flash{color:-1}",
         "dragon_breath{power:1.5f}",
         "dragon_breath",
         "sculk_charge{roll:0.5f}",
         "shriek{delay:7}",
         "item{item:\"minecraft:diamond\"}",
         "item{item:{id:\"minecraft:diamond_sword\",components:{\"minecraft:damage\":5,\"minecraft:custom_name\":\"x\"}}}",
         "vibration{destination:{type:\"minecraft:block\",pos:[1,-2,3]},arrival_in_ticks:20}",
         "vibration{destination:{type:\"minecraft:block\",pos:[30000000,319,-30000000]},arrival_in_ticks:0}",
         "trail{target:[1.5d,2.5d,-3.5d],color:16711680,duration:40}",
         "geyser{water_blocks:3}",
         "geyser_plume{water_blocks:1}",
         "geyser_base{water_blocks:2,burst_impulse_base:0.5f}",
         "geyser_poof{water_blocks:4,burst_impulse_base:1.25f}",
      };
      for (String p : particles) {
         particle(p);
      }
      try {
         ByteBuf raw = Unpooled.buffer();
         net.minecraft.network.VarInt.write(raw, 1234);
         raw.writeFloat(1.5F);
         var source = net.minecraft.world.level.gameevent.EntityPositionSource.STREAM_CODEC.decode(raw);
         emit("particle", ParticleTypes.STREAM_CODEC, new net.minecraft.core.particles.VibrationParticleOption(source, 33));
      } catch (Throwable t) {
         System.out.println("[golden] entity vibration particle skipped: " + t);
      }

      // ---- recipe book: every display the vanilla recipes produce
      var recipes = managers.getRecipeManager();
      int n = 0;
      for (RecipeHolder<?> holder : recipes.getRecipes()) {
         for (RecipeDisplay d : holder.value().display()) {
            emit("recipe_display", RecipeDisplay.STREAM_CODEC, d);
         }
         try {
            for (Ingredient ing : holder.value().placementInfo().ingredients()) {
               if (n % 5 == 0) {
                  emit("ingredient", Ingredient.CONTENTS_STREAM_CODEC, ing);
               }
            }
         } catch (Throwable t) {
         }
         n++;
      }
      try {
         recipes.finalizeRecipeLoading(net.minecraft.world.flag.FeatureFlags.DEFAULT_FLAGS);
      } catch (Throwable t) {
         System.out.println("[golden] finalizeRecipeLoading: " + t);
      }
      for (int i = 0; i < 4000; i += 3) {
         var info = recipes.getRecipeFromDisplay(new net.minecraft.world.item.crafting.display.RecipeDisplayId(i));
         if (info == null) {
            break;
         }
         emit("recipe_display_entry", RecipeDisplayEntry.STREAM_CODEC, info.display());
      }
      emit("slot_display", SlotDisplay.STREAM_CODEC, SlotDisplay.Empty.INSTANCE);
      emit("slot_display", SlotDisplay.STREAM_CODEC, SlotDisplay.AnyFuel.INSTANCE);
      emit("slot_display", SlotDisplay.STREAM_CODEC, new SlotDisplay.ItemSlotDisplay(Items.DIAMOND.builtInRegistryHolder()));
      emit(
         "slot_display",
         SlotDisplay.STREAM_CODEC,
         new SlotDisplay.Composite(
            List.of(
               new SlotDisplay.WithRemainder(new SlotDisplay.ItemSlotDisplay(Items.MILK_BUCKET.builtInRegistryHolder()), new SlotDisplay.ItemSlotDisplay(Items.BUCKET.builtInRegistryHolder())),
               new SlotDisplay.WithAnyPotion(new SlotDisplay.ItemSlotDisplay(Items.POTION.builtInRegistryHolder())),
               SlotDisplay.Empty.INSTANCE
            )
         )
      );

      // ---- trades
      ItemCost emeralds = new ItemCost(Items.EMERALD, 5);
      ItemCost book = new ItemCost(Items.BOOK);
      emit("item_cost", ItemCost.STREAM_CODEC, emeralds);
      emit("item_cost", ItemCost.STREAM_CODEC, book);
      ItemStack sword = new ItemStack(Items.DIAMOND_SWORD);
      sword.setDamageValue(17);
      ItemCost fancy = null;
      try {
         fancy = new ItemCost(Items.POTION, 2).withComponents(b -> b.expect(net.minecraft.core.component.DataComponents.REPAIR_COST, 3)
            .expect(net.minecraft.core.component.DataComponents.CUSTOM_NAME, Component.literal("Named").withStyle(s -> s.withBold(true))));
         emit("item_cost", ItemCost.STREAM_CODEC, fancy);
      } catch (Throwable t) {
         System.out.println("[golden] component item cost skipped: " + t);
      }
      MerchantOffer a = new MerchantOffer(emeralds, new ItemStack(Items.BREAD, 6), 16, 2, 0.05F);
      MerchantOffer b = new MerchantOffer(emeralds, Optional.of(book), sword, 3, 30, 0.2F);
      b.increaseUses();
      b.setSpecialPriceDiff(-2);
      b.addToSpecialPriceDiff(5);
      MerchantOffer c = new MerchantOffer(fancy != null ? fancy : book, Optional.empty(), new ItemStack(Items.EMERALD, 1), 1, 5, 0.0F);
      c.setToOutOfStock();
      emit("merchant_offer", MerchantOffer.STREAM_CODEC, a);
      emit("merchant_offer", MerchantOffer.STREAM_CODEC, b);
      emit("merchant_offer", MerchantOffer.STREAM_CODEC, c);
      MerchantOffers offers = new MerchantOffers();
      offers.add(a);
      offers.add(b);
      offers.add(c);
      emit("merchant_offers", MerchantOffers.STREAM_CODEC, offers);
      emit("merchant_offers", MerchantOffers.STREAM_CODEC, new MerchantOffers());

      // ---- number formats
      emit("number_format", NumberFormatTypes.STREAM_CODEC, (NumberFormat)BlankFormat.INSTANCE);
      emit("number_format", NumberFormatTypes.STREAM_CODEC, (NumberFormat)new StyledFormat(Style.EMPTY));
      emit("number_format", NumberFormatTypes.STREAM_CODEC, (NumberFormat)new StyledFormat(Style.EMPTY.withBold(true).withColor(0x12ab34)));
      emit("number_format", NumberFormatTypes.STREAM_CODEC, (NumberFormat)new FixedFormat(Component.literal("fixed")));
      emit("number_format", NumberFormatTypes.STREAM_CODEC, (NumberFormat)new FixedFormat(Component.translatable("k", 1, "two").withStyle(s -> s.withItalic(true))));

      // ---- bound chat types
      try {
         ChatType.Bound bound = ChatType.bind(ChatType.CHAT, access, Component.literal("Steve"));
         emit("chat_type_bound", ChatType.Bound.STREAM_CODEC, bound);
         emit("chat_type_bound", ChatType.Bound.STREAM_CODEC, ChatType.bind(ChatType.MSG_COMMAND_OUTGOING, access, Component.literal("A").withStyle(s -> s.withColor(0xff0000))).withTargetName(Component.literal("B")));
         net.minecraft.network.chat.ChatTypeDecoration deco = net.minecraft.network.chat.ChatTypeDecoration.withSender("custom.chat.key");
         emit("chat_type_bound", ChatType.Bound.STREAM_CODEC, new ChatType.Bound(net.minecraft.core.Holder.direct(new ChatType(deco, deco)), Component.literal("Direct"), Optional.empty()));
      } catch (Throwable t) {
         System.out.println("[golden] chat type samples skipped: " + t);
      }
      System.out.println("[golden] misc samples=" + count);
   }
}
