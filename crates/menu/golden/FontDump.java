// Dumps the default font's glyph advances from the real client jar and golden Font.width /
// plainSubstrByWidth cases computed by the real Font. Run by font.sh (client jar + client libraries).
//   java FontDump <client.jar> <advances out> <golden out> <cases>
// The FontSet is built as FontManager builds it: the font definition's providers in order, references
// expanded in place (filters merged), AllMissingGlyphProvider last, no FontOptions. Textures are not
// needed for metrics: a stub GlyphStitcher hands back a BakedSheetGlyph that only carries its info.
import com.google.gson.JsonElement;
import com.google.gson.JsonParser;
import com.mojang.blaze3d.font.GlyphInfo;
import com.mojang.blaze3d.font.GlyphProvider;
import com.mojang.serialization.Codec;
import com.mojang.serialization.JsonOps;
import java.io.BufferedWriter;
import java.io.Reader;
import java.lang.reflect.Field;
import java.nio.file.FileSystem;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.EnumSet;
import java.util.List;
import java.util.Optional;
import java.util.Random;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GlyphSource;
import net.minecraft.client.gui.font.AllMissingGlyphProvider;
import net.minecraft.client.gui.font.FontOption;
import net.minecraft.client.gui.font.FontSet;
import net.minecraft.client.gui.font.GlyphStitcher;
import net.minecraft.client.gui.font.glyphs.BakedSheetGlyph;
import net.minecraft.client.gui.font.glyphs.EffectGlyph;
import net.minecraft.client.gui.font.providers.GlyphProviderDefinition;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.FontDescription;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.PackLocationInfo;
import net.minecraft.server.packs.PackResources;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.PathPackResources;
import net.minecraft.server.packs.repository.PackSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.server.packs.resources.ResourceManager;
import sun.misc.Unsafe;

public class FontDump {
   static Unsafe unsafe;

   static class StubStitcher extends GlyphStitcher {
      StubStitcher() {
         super(null, Identifier.withDefaultNamespace("stub"));
      }

      @Override
      public void reset() {
      }

      @Override
      public BakedSheetGlyph stitch(GlyphInfo info, com.mojang.blaze3d.font.GlyphBitmap bitmap) {
         try {
            BakedSheetGlyph g = (BakedSheetGlyph)unsafe.allocateInstance(BakedSheetGlyph.class);
            Field f = BakedSheetGlyph.class.getDeclaredField("info");
            unsafe.putObject(g, unsafe.objectFieldOffset(f), info);
            return g;
         } catch (Exception e) {
            throw new RuntimeException(e);
         }
      }
   }

   static final Codec<List<GlyphProviderDefinition.Conditional>> DEFINITION =
      GlyphProviderDefinition.Conditional.CODEC.listOf().fieldOf("providers").codec();

   static void expand(ResourceManager rm, Identifier font, FontOption.Filter outer, List<GlyphProvider.Conditional> out) throws Exception {
      Identifier file = font.withPath(p -> "font/" + p + ".json");
      JsonElement json;
      try (Reader r = rm.openAsReader(file)) {
         json = JsonParser.parseReader(r);
      }
      for (GlyphProviderDefinition.Conditional c : DEFINITION.parse(JsonOps.INSTANCE, json).getOrThrow()) {
         FontOption.Filter filter = outer.merge(c.filter());
         var unpacked = c.definition().unpack();
         if (unpacked.left().isPresent()) {
            out.add(new GlyphProvider.Conditional(unpacked.left().get().load(rm), filter));
         } else {
            expand(rm, unpacked.right().get().id(), filter, out);
         }
      }
   }

   public static void main(String[] args) throws Exception {
      Field uf = Unsafe.class.getDeclaredField("theUnsafe");
      uf.setAccessible(true);
      unsafe = (Unsafe)uf.get(null);
      FileSystem fs = FileSystems.newFileSystem(Path.of(args[0]));
      PackResources pack = new PathPackResources(new PackLocationInfo("vanilla", Component.literal("vanilla"), PackSource.BUILT_IN, Optional.empty()), fs.getPath("/"));
      ResourceManager rm = new MultiPackResourceManager(PackType.CLIENT_RESOURCES, List.of(pack));
      List<GlyphProvider.Conditional> providers = new ArrayList<>();
      expand(rm, Identifier.withDefaultNamespace("default"), FontOption.Filter.ALWAYS_PASS, providers);
      providers.add(new GlyphProvider.Conditional(new AllMissingGlyphProvider(), FontOption.Filter.ALWAYS_PASS));
      FontSet set = new FontSet(new StubStitcher());
      set.reload(providers, EnumSet.noneOf(FontOption.class));
      GlyphSource any = set.source(false);
      Font font = new Font(new Font.Provider() {
         @Override
         public GlyphSource glyphs(FontDescription d) {
            return any;
         }

         @Override
         public EffectGlyph effect() {
            return set.whiteGlyph();
         }
      });

      // advances: runs of codepoints with the same (advance, bold offset)
      int runs = 0;
      try (BufferedWriter w = Files.newBufferedWriter(Path.of(args[1]))) {
         w.write("# default font glyph advances: start end advance boldOffset (codepoints hex, inclusive)\n");
         int start = 0;
         float adv = 0, bold = 0;
         for (int cp = 0; cp <= 0x110000; cp++) {
            float a = 0, b = 0;
            if (cp <= 0x10ffff) {
               GlyphInfo info = any.getGlyph(cp).info();
               a = info.getAdvance();
               b = info.getBoldOffset();
            }
            if (cp == 0) {
               adv = a;
               bold = b;
            } else if (cp > 0x10ffff || Float.floatToIntBits(a) != Float.floatToIntBits(adv) || Float.floatToIntBits(b) != Float.floatToIntBits(bold)) {
               w.write(Integer.toHexString(start) + " " + Integer.toHexString(cp - 1) + " " + adv + " " + bold + "\n");
               runs++;
               start = cp;
               adv = a;
               bold = b;
            }
         }
      }

      // golden cases
      Random rnd = new Random(1234);
      String[] pools = {
         " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~",
         "éàüßñçÆøÅ¡¿×÷€£¥©®°±µ¶·",
         "абвгдежзийклмнопрстуфхцчшщъыьэюяАБВГДЕЖ",
         "αβγδεζηθικλμνξοπρστυφχψωΩΣ",
         "漢字日本語中文한국어ひらがなカタカナ",
         "​‌‍  　 \u0000\u0001\u001f\u007f",
         "§§l§r§a§k§L§0§z§",
         "😀🎉𐀀􏿿𐀀",
         "𐀀",
         "  \n \n   a b  ",
      };
      int cases = Integer.parseInt(args[3]);
      try (BufferedWriter w = Files.newBufferedWriter(Path.of(args[2]))) {
         w.write("# utf16-hex width widthBits maxWidth headLen tailLen splitWidth splitLines(start-end,...)\n");
         for (int i = 0; i < cases; i++) {
            StringBuilder sb = new StringBuilder();
            int len = rnd.nextInt(i % 7 == 0 ? 80 : 24);
            for (int k = 0; k < len; k++) {
               String pool = pools[rnd.nextInt(pools.length)];
               if (rnd.nextInt(10) == 0) {
                  sb.append((char)(rnd.nextInt(5) == 0 ? 0xd800 + rnd.nextInt(0x800) : rnd.nextInt(0x10000)));
               } else {
                  sb.append(pool.charAt(rnd.nextInt(pool.length())));
               }
            }
            String s = sb.toString();
            int maxWidth = rnd.nextInt(200) - 5;
            StringBuilder hex = new StringBuilder();
            for (int k = 0; k < s.length(); k++) {
               if (k > 0) {
                  hex.append(',');
               }
               hex.append(Integer.toHexString(s.charAt(k)));
            }
            int splitWidth = rnd.nextInt(160) - 5;
            StringBuilder lines = new StringBuilder();
            font.getSplitter().splitLines(s, splitWidth, net.minecraft.network.chat.Style.EMPTY, false, (style, start, end) -> lines.append(lines.length() == 0 ? "" : ",").append(start).append('-').append(end));
            w.write((hex.length() == 0 ? "-" : hex.toString()) + " " + font.width(s) + " " + Integer.toHexString(Float.floatToIntBits(font.getSplitter().stringWidth(s)))
               + " " + maxWidth + " " + font.plainSubstrByWidth(s, maxWidth).length() + " " + font.plainSubstrByWidth(s, maxWidth, true).length()
               + " " + splitWidth + " " + (lines.length() == 0 ? "-" : lines.toString()) + "\n");
         }
      }
      System.out.println("golden font: " + runs + " runs, " + cases + " cases");
      System.exit(0);
   }
}
