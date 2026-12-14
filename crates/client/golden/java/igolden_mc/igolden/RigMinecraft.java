package igolden;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;

/**
 * 26.1.2 (screens go through `Minecraft.setScreen`; 26.2+ uses {@link RigGui}): a Minecraft whose
 * screens are not shown. Item uses that open a screen (`LocalPlayer.openItemGui` -> BookEditScreen)
 * would need the renderer, fonts and the window; the interaction result does not depend on them.
 * Allocated without running the constructor.
 */
public class RigMinecraft extends Minecraft {
   private RigMinecraft() {
      super(null);
   }

   @Override
   public void setScreen(final Screen screen) {
   }
}
