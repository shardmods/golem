package golem.rec;

import java.lang.reflect.Field;
import java.lang.reflect.Method;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;

/** The few places where 26.1.x, 26.2 and 26.3 differ in what the recorder touches. */
final class Compat {
    private Compat() {}

    private static final Method GUI_SCREEN = find(net.minecraft.client.gui.Gui.class, "screen");
    private static final Method GUI_OVERLAY = find(net.minecraft.client.gui.Gui.class, "overlay");
    private static final Field MC_SCREEN = field(Minecraft.class, "screen");
    private static final Field MC_OVERLAY = field(Minecraft.class, "overlay");
    private static final Method KEY_AUX = keyAux();

    private static Method find(Class<?> c, String name) {
        try {
            Method m = c.getDeclaredMethod(name);
            m.setAccessible(true);
            return m;
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    private static Field field(Class<?> c, String name) {
        try {
            Field f = c.getDeclaredField(name);
            f.setAccessible(true);
            return f;
        } catch (ReflectiveOperationException e) {
            return null;
        }
    }

    private static Method keyAux() {
        try {
            return KeyEvent.class.getRecordComponents()[1].getAccessor();
        } catch (Throwable t) {
            return null;
        }
    }

    /** The open screen: Gui.screen() in 26.2+, the Minecraft.screen field in 26.1.x. */
    static Screen screen(Minecraft mc) {
        try {
            return (Screen) (GUI_SCREEN != null ? GUI_SCREEN.invoke(mc.gui) : MC_SCREEN.get(mc));
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    static Object overlay(Minecraft mc) {
        try {
            return GUI_OVERLAY != null ? GUI_OVERLAY.invoke(mc.gui) : MC_OVERLAY.get(mc);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    /** KeyEvent's second component: `scancode` up to 26.2, `keycode` in 26.3. */
    static int keyAux(KeyEvent e) {
        try {
            return (Integer) KEY_AUX.invoke(e);
        } catch (ReflectiveOperationException ex) {
            throw new RuntimeException(ex);
        }
    }

    /** 26.3 moved from GLFW to SDL: keys are SDL scancodes, the second KeyEvent field is the SDL keycode. */
    static final boolean SDL = keyAuxName().equals("keycode");

    static String keyAuxName() {
        return KeyEvent.class.getRecordComponents()[1].getName();
    }
}
