// The creative inventory screen for the golden traces (client jar only: run.sh compiles this file
// when GOLDEN_CLIENT=1). The real CreativeModeInventoryScreen is allocated without its constructor
// and given what slotClicked reads: a Minecraft with a player (FakeLocalPlayer) and a game mode
// (FakeGameMode: creative add/drop keep vanilla's checks and record events instead of sending),
// the ItemPickerMenu, an empty item-slot mouse-action list (the bundle actions are the caller's
// ContainerScreen's in golem-menu), a search box, and the CreativeInventoryListener that init()
// attaches to the inventory menu. The selected tab stays the default item tab.
import java.lang.reflect.Method;
import java.util.ArrayList;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.gui.screens.inventory.CreativeInventoryListener;
import net.minecraft.client.gui.screens.inventory.CreativeModeInventoryScreen;
import net.minecraft.client.multiplayer.MultiPlayerGameMode;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.network.chat.Component;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.GameType;

public class CreativeGolden {
   /** The creative search trees as SessionSearchTrees builds them over the search tab (without
    *  operator items), and the results of random queries: golden/data/<ver>/search.txt. */
   public static void dumpSearch(final java.nio.file.Path out, final int queries) throws Exception {
      net.minecraft.world.item.CreativeModeTabs.tryRebuildTabContents(Harness.features, false, Harness.access);
      java.util.List<ItemStack> items = java.util.List.copyOf(net.minecraft.world.item.CreativeModeTabs.searchTab().getDisplayItems());
      net.minecraft.world.item.Item.TooltipContext ctx = net.minecraft.world.item.Item.TooltipContext.of(Harness.access);
      net.minecraft.world.item.TooltipFlag flag = net.minecraft.world.item.TooltipFlag.NORMAL.asCreative();
      java.util.function.Function<ItemStack, java.util.stream.Stream<String>> names = st -> st.getTooltipLines(ctx, null, flag).stream()
         .map(l -> net.minecraft.ChatFormatting.stripFormatting(l.getString()).trim()).filter(x -> !x.isEmpty());
      net.minecraft.client.searchtree.SearchTree<ItemStack> byName = new net.minecraft.client.searchtree.FullTextSearchTree<>(
         names, st -> st.typeHolder().unwrapKey().map(net.minecraft.resources.ResourceKey::identifier).stream(), items);
      net.minecraft.client.searchtree.SearchTree<ItemStack> byTag = new net.minecraft.client.searchtree.IdSearchTree<>(
         st -> st.tags().map(net.minecraft.tags.TagKey::location), items);
      java.util.Map<ItemStack, Integer> index = new java.util.IdentityHashMap<>();
      for (int i = 0; i < items.size(); i++) {
         index.putIfAbsent(items.get(i), i);
      }
      java.util.Random rnd = new java.util.Random(42);
      try (java.io.PrintWriter w = new java.io.PrintWriter(java.nio.file.Files.newBufferedWriter(out))) {
         w.println("# Q name|tag <query> <result count> <FNV-1a of the comma-terminated result indices into the search tab's items (perm 0)>");
         for (int q = 0; q < queries; q++) {
            ItemStack st = items.get(rnd.nextInt(items.size()));
            String query;
            boolean tag = rnd.nextInt(5) == 0;
            int kind = rnd.nextInt(10);
            if (tag) {
               java.util.List<String> ts = st.tags().map(t -> t.location().toString()).toList();
               String t = ts.isEmpty() ? "minecraft:logs" : ts.get(rnd.nextInt(ts.size()));
               String path = t.substring(t.indexOf(':') + 1);
               int a = rnd.nextInt(path.length()), b = a + 1 + rnd.nextInt(Math.min(12, path.length() - a));
               query = kind < 3 ? "minecraft:" + path.substring(a, b) : kind < 4 ? " mine : " + path.substring(a, b) : path.substring(a, b);
            } else {
               java.util.List<String> ls = names.apply(st).toList();
               String l = ls.isEmpty() ? "x" : ls.get(rnd.nextInt(ls.size())).toLowerCase(java.util.Locale.ROOT);
               int a = rnd.nextInt(l.length()), b = a + 1 + rnd.nextInt(Math.min(14, l.length() - a));
               String sub = l.substring(a, b);
               query = kind < 2 ? "minecraft:" + sub : kind < 3 ? "zq" + sub : kind < 4 ? ":" + sub : sub;
            }
            java.util.List<ItemStack> r = (tag ? byTag : byName).search(query);
            // the result as its size and an FNV-1a hash of "i,j,k," (the lists get long)
            long h = 0xcbf29ce484222325L;
            for (ItemStack x : r) {
               for (char ch : (index.get(x) + ",").toCharArray()) {
                  h = (h ^ ch) * 0x100000001b3L;
               }
            }
            w.println("Q " + (tag ? "tag" : "name") + "\t" + query + "\t" + r.size() + "\t" + Long.toHexString(h));
         }
      }
   }

   static CreativeModeInventoryScreen screen;
   static AbstractContainerMenu menu;
   static Player player;

   public static Player newPlayer() throws Exception {
      return (Player)Harness.unsafe.allocateInstance(FakeLocalPlayer.class);
   }

   public static AbstractContainerMenu open(final Player p, final boolean inventoryTab) throws Exception {
      player = p;
      Minecraft mc = (Minecraft)Harness.unsafe.allocateInstance(Minecraft.class);
      mc.player = (LocalPlayer)p;
      mc.gameMode = (MultiPlayerGameMode)Harness.unsafe.allocateInstance(FakeGameMode.class);
      CreativeModeInventoryScreen s = (CreativeModeInventoryScreen)Harness.unsafe.allocateInstance(CreativeModeInventoryScreen.class);
      AbstractContainerMenu m = new CreativeModeInventoryScreen.ItemPickerMenu(p);
      Harness.setField(s, AbstractContainerScreen.class, "menu", m);
      Harness.setField(s, Screen.class, "minecraft", mc);
      Harness.setField(s, AbstractContainerScreen.class, "itemSlotMouseActions", new ArrayList<>());
      EditBox search = new EditBox(null, 0, 0, 80, 9, Component.empty());
      // (not editable: focus changes would tell Minecraft.getInstance() about text input)
      search.setEditable(false);
      Harness.setField(s, CreativeModeInventoryScreen.class, "searchBox", search);
      Harness.setField(s, AbstractContainerScreen.class, "quickCraftSlots", new java.util.HashSet<Slot>());
      // selectedTab is static: start every scenario on the default item tab
      java.lang.reflect.Field st = CreativeModeInventoryScreen.class.getDeclaredField("selectedTab");
      st.setAccessible(true);
      st.set(null, net.minecraft.world.item.CreativeModeTabs.getDefaultTab());
      p.containerMenu = m;
      // init(): this.listener = new CreativeInventoryListener(minecraft); inventoryMenu.addSlotListener(listener)
      p.inventoryMenu.addSlotListener(new CreativeInventoryListener(mc));
      screen = s;
      menu = m;
      if (inventoryTab) {
         Method select = CreativeModeInventoryScreen.class.getDeclaredMethod("selectTab", net.minecraft.world.item.CreativeModeTab.class);
         select.setAccessible(true);
         select.invoke(s, net.minecraft.core.registries.BuiltInRegistries.CREATIVE_MODE_TAB.getValue(net.minecraft.resources.Identifier.withDefaultNamespace("inventory")));
      }
      return m;
   }

   /** CreativeModeInventoryScreen.slotClicked(slot, slotId, button, input), with hasClickedOutside as mouseClicked sets it. */
   public static void click(final int slotId, final int button, final ContainerInput input) throws Throwable {
      Slot slot = slotId >= 0 && slotId < menu.slots.size() ? menu.slots.get(slotId) : null;
      Harness.setField(screen, CreativeModeInventoryScreen.class, "hasClickedOutside", slotId == -999);
      Method m = CreativeModeInventoryScreen.class.getDeclaredMethod("slotClicked", Slot.class, int.class, int.class, ContainerInput.class);
      m.setAccessible(true);
      try {
         m.invoke(screen, slot, slotId, button, input);
      } catch (java.lang.reflect.InvocationTargetException e) {
         throw e.getCause();
      }
   }
}

abstract class FakeLocalPlayer extends LocalPlayer {
   FakeLocalPlayer() {
      super(null, null, null, null, null, null, false, null); //@pre
      super(null, null, null, null, null, null, false, null, null); //@26.3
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

   /** The tutorial toasts (Player's is a no-op). */
   @Override
   public void updateTutorialInventoryAction(final ItemStack itemCarried, final ItemStack itemInSlot, final net.minecraft.world.inventory.ClickAction clickAction) {
   }

   public net.minecraft.world.entity.item.ItemEntity drop(final ItemStack s, final boolean thrown, final net.minecraft.util.Prediction p) { Harness.dropped(s, thrown); return null; } //@26.3
   public net.minecraft.world.entity.item.ItemEntity drop(final ItemStack s, final boolean randomly, final boolean thrown) { Harness.dropped(s, thrown); return null; } //@pre
}

abstract class FakeGameMode extends MultiPlayerGameMode {
   FakeGameMode() {
      super(null, null);
   }

   /** Vanilla's checks (infinite materials, the item's features enabled), recorded instead of sent. */
   @Override
   public void handleCreativeModeItemAdd(final ItemStack clicked, final int slot) {
      if (CreativeGolden.player.hasInfiniteMaterials() && clicked.getItem().requiredFeatures().isSubsetOf(Harness.features)) {
         Harness.events.add("ca=" + slot + ":" + Harness.hex(clicked));
      }
   }

   @Override
   public void handleCreativeModeItemDrop(final ItemStack clicked) {
      Harness.creativeDrop(clicked);
   }
}
