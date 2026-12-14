import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.commands.arguments.ParticleArgument;
import net.minecraft.commands.arguments.blocks.BlockPredicateArgument;
import net.minecraft.commands.arguments.blocks.BlockStateArgument;
import net.minecraft.commands.arguments.item.ItemArgument;
import net.minecraft.core.HolderLookup;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.world.flag.FeatureFlags;

/**
 * Golden data for the argument parsers whose completion lists golem ports (crates/auth/src/args/blocks.rs):
 * the REAL argument types, built the way the client builds them (CommandBuildContext over the
 * vanilla registries, vanilla features; no tags are bound in this lookup), parse and list
 * suggestions for a shared pool of inputs.
 *
 *   heavy crates/auth/golden/args_run.sh 26.1.2 26.2 26.3
 *
 * Output per case: {type, input, ok, cursor, suggestions: {start, end, texts}}.
 */
public final class ArgsGolden {
   static final Gson GSON = new GsonBuilder().disableHtmlEscaping().setPrettyPrinting().create();

   static final String[] BLOCKS = {
      "", "s", "stone", "minecraft:stone", "minecraft:sto", "minecraft:", "Stone", "oak_stairs", "oak_stairs[", "oak_stairs[f", "oak_stairs[facing",
      "oak_stairs[facing=", "oak_stairs[facing=e", "oak_stairs[facing=east", "oak_stairs[facing=east,", "oak_stairs[facing=east,h", "oak_stairs[facing=east]",
      "oak_stairs[facing=east]{", "oak_stairs[facing=up]", "oak_stairs[facing=east,facing=west]", "oak_stairs[ facing = east ]", "oak_stairs[waterlogged=",
      "minecraft:oak_stairs[facing=east,half=top,shape=straight,waterlogged=false]", "oak_stairs[facing=east,half=top,shape=straight,waterlogged=false,",
      "chest", "chest[", "chest{", "chest{Items:[]}", "chest[]{", "chest{x:1", "redstone_wire[power=", "redstone_wire[power=1", "redstone_wire[power=05]",
      "redstone_wire[power=+5]", "redstone_wire[power=16]", "repeater[delay=4,", "unknown_block", "stone[]", "stone[ ]", "stone[", "oak_sign{", "oak_sign",
      "#", "#minecraft:", "#minecraft:logs", "#minecraft:logs[axis=y]", "stone ", "stone[]x", "note_block[note=", "note_block[instrument=bass,note=2"
   };
   static final String[] ITEMS = {
      "", "dia", "minecraft:diamond", "diamond", "Diamond", "diamond[", "diamond[!", "diamond[!minecraft:dam", "diamond[!damage", "diamond[!damage]",
      "diamond[dam", "diamond[custom_name", "diamond[custom_name=", "diamond[custom_name='x'", "diamond[custom_name='x',", "diamond[custom_name='x']",
      "diamond[custom_name='x'] 2", "diamond[damage=1,damage=2]", "diamond[minecraft:creative_slot_lock={}]", "diamond[creative_slot_lock", "diamond[]",
      "diamond[ ]", "diamond[,", "diamond[damage=1,", "diamond[damage=1, ", "diamond[damage=1 ,", "unknown_item", "#minecraft:logs", "stick{", "minecraft:"
   };
   static final String[] PARTICLES = {"", "fl", "minecraft:flame", "flame", "dust{color:[1,0,0],scale:1}", "minecraft:unknown", "dust", "minecraft:"};

   public static void main(String[] args) throws Exception {
      String ver = args[0];
      net.minecraft.SharedConstants.tryDetectVersion();
      net.minecraft.server.Bootstrap.bootStrap();
      // 26.1.2/26.2: createLookup(); 26.3: createWorldLookup()
      java.lang.reflect.Method m;
      try {
         m = VanillaRegistries.class.getMethod("createLookup");
      } catch (NoSuchMethodException ex) {
         m = VanillaRegistries.class.getMethod("createWorldLookup");
      }
      HolderLookup.Provider lookup = (HolderLookup.Provider) m.invoke(null);
      CommandBuildContext ctx = CommandBuildContext.simple(lookup, FeatureFlags.DEFAULT_FLAGS);
      Map<String, ArgumentType<?>> types = new LinkedHashMap<>();
      types.put("minecraft:block_state", BlockStateArgument.block(ctx));
      types.put("minecraft:block_predicate", BlockPredicateArgument.blockPredicate(ctx));
      types.put("minecraft:item_stack", ItemArgument.item(ctx));
      types.put("minecraft:particle", ParticleArgument.particle(ctx));
      JsonArray cases = new JsonArray();
      // every particle type without options: which ones need them
      java.util.List<String> allParticles = new java.util.ArrayList<>(java.util.Arrays.asList(PARTICLES));
      for (net.minecraft.resources.Identifier id : net.minecraft.core.registries.BuiltInRegistries.PARTICLE_TYPE.keySet()) {
         allParticles.add(id.toString());
      }
      for (Map.Entry<String, ArgumentType<?>> e : types.entrySet()) {
         String[] pool = e.getKey().contains("item") ? ITEMS : e.getKey().contains("particle") ? allParticles.toArray(new String[0]) : BLOCKS;
         for (String input : pool) {
            JsonObject c = new JsonObject();
            c.addProperty("type", e.getKey());
            c.addProperty("input", input);
            StringReader r = new StringReader(input);
            try {
               e.getValue().parse(r);
               c.addProperty("ok", true);
            } catch (CommandSyntaxException ex) {
               c.addProperty("ok", false);
            } catch (RuntimeException ex) {
               c.addProperty("ok", false);
               c.addProperty("exception", ex.getClass().getSimpleName());
            }
            c.addProperty("cursor", r.getCursor());
            Suggestions s;
            try {
               s = e.getValue().listSuggestions(null, new SuggestionsBuilder(input, 0)).get();
            } catch (RuntimeException ex) {
               // the datagen lookup has no tags: listing block tags throws
               c.addProperty("suggestionsException", ex.getClass().getSimpleName());
               cases.add(c);
               continue;
            }
            JsonObject so = new JsonObject();
            so.addProperty("start", s.getRange().getStart());
            so.addProperty("end", s.getRange().getEnd());
            JsonArray texts = new JsonArray();
            List<Suggestion> list = s.getList();
            for (Suggestion x : list) {
               texts.add(x.getText());
            }
            so.add("texts", texts);
            c.add("suggestions", so);
            cases.add(c);
         }
      }
      JsonObject root = new JsonObject();
      root.addProperty("version", ver);
      root.add("cases", cases);
      Path out = Path.of(args[1]);
      Files.writeString(out, GSON.toJson(root) + "\n");
      System.out.println("golden: wrote " + out + " (" + cases.size() + " cases)");
   }
}
