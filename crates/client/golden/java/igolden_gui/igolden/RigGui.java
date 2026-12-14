package igolden;

import net.minecraft.client.gui.Gui;
import net.minecraft.client.gui.screens.Screen;

/**
 * 26.2+ (`Gui.setScreen` exists): a Gui whose screens are not shown. Item uses that open a screen
 * (`LocalPlayer.openItemGui` -> BookEditScreen) would need the renderer, fonts and the window; the
 * interaction result does not depend on them. Allocated without running the constructor.
 */
public class RigGui extends Gui {
   private RigGui() {
      super(null, null, null);
   }

   @Override
   public void setScreen(final Screen screen) {
   }
}
