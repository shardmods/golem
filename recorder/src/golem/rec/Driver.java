package golem.rec;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.mojang.blaze3d.platform.InputConstants;
import com.mojang.blaze3d.platform.Window;
import java.io.FileWriter;
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.Iterator;
import java.util.List;
import java.util.Set;
import java.util.SplittableRandom;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.KeyboardHandler;
import net.minecraft.client.Minecraft;
import net.minecraft.client.MouseHandler;
import net.minecraft.client.gui.components.AbstractWidget;
import net.minecraft.client.gui.components.events.GuiEventListener;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.inventory.AbstractContainerScreen;
import net.minecraft.client.input.CharacterEvent;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonInfo;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.phys.Vec3;

/**
 * Scripted input. Everything goes in through the handlers GLFW's callbacks call
 * (KeyboardHandler.keyPress / charTyped, MouseHandler.onButton / onMove / onScroll), so vanilla's own
 * code turns it into behaviour. The driver never calls game logic.
 *
 * Keys and buttons are injected just before a client tick starts; mouse movement just after a tick
 * ends (vanilla turns the player once per frame, after that frame's ticks). So every input lies
 * between ticks, as real GLFW events do, and a script produces the same inputs on the same ticks no
 * matter the frame rate.
 *
 * Script format: lab/SCRIPTS.md.
 */
final class Driver {
    final String source;
    private final List<JsonObject> steps = new ArrayList<>();
    private final ArrayDeque<JsonObject> macro = new ArrayDeque<>();
    private int pc;
    private boolean ready, finished;
    private long t; // script ticks since ready
    private long startTick = -1;
    private long blockedUntil;
    /** {"away": true}: the player may be gone (reconfiguration, transfer) until {"away": false}. */
    private boolean away;
    private long frameGate = -1; // wait until a frame newer than this has started
    private String until;
    private long untilDeadline;
    private final List<Object[]> releases = new ArrayList<>(); // {tick, Runnable}
    private final ArrayDeque<double[]> mouse = new ArrayDeque<>();
    private double[] lookTarget; // {yaw, pitch} or {x,y,z}
    private int lookTicks;
    private Fuzz fuzz;
    private final Set<String> held = new HashSet<>();
    private final Minecraft[] mcRef = new Minecraft[1];
    private long notReadyFrames;
    /** meta "packPrompt": the widget text to click when a server resource pack prompt opens while joining. */
    private String packPrompt;
    private int promptTicks;
    private int settled;

    private final Method keyPress, charTyped, textInput, onButton, onMove, onScroll, onFocus;

    Driver(Path script) throws Exception {
        source = Files.readString(script);
        for (String line : source.split("\n")) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#") || line.startsWith("//")) continue;
            steps.add(JsonParser.parseString(line).getAsJsonObject());
        }
        if (!steps.isEmpty() && steps.get(0).has("meta")) {
            JsonObject m = steps.get(0).getAsJsonObject("meta");
            if (m.has("packPrompt")) packPrompt = m.get("packPrompt").getAsString();
        }
        keyPress = method(KeyboardHandler.class, "keyPress");
        charTyped = method(KeyboardHandler.class, "charTyped");
        Method ti = null;
        try {
            ti = method(KeyboardHandler.class, "textInput");
        } catch (IllegalStateException e) {
            // GLFW versions deliver characters one by one
        }
        textInput = ti;
        onButton = method(MouseHandler.class, "onButton");
        onMove = method(MouseHandler.class, "onMove");
        onScroll = method(MouseHandler.class, "onScroll");
        onFocus = method(Window.class, "onFocus");
    }

    private static Method method(Class<?> c, String name) {
        for (Method m : c.getDeclaredMethods()) {
            if (m.getName().equals(name)) {
                m.setAccessible(true);
                return m;
            }
        }
        throw new IllegalStateException("no method " + c.getName() + "." + name);
    }

    private static void call(Method m, Object target, Object... args) {
        try {
            m.invoke(target, args);
        } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
        }
    }

    // ------------------------------------------------------------------ primitives (the real input path)

    private Minecraft mc() {
        return mcRef[0];
    }

    private long window() {
        return mc().getWindow().handle();
    }

    private int mods;

    /** GLFW key code (what scripts use for raw keys) -> InputConstants name, so it works on SDL versions too. */
    static String glfwKeyName(int key) {
        if (key >= 'A' && key <= 'Z') return "key.keyboard." + (char) (key + 32);
        if (key >= '0' && key <= '9') return "key.keyboard." + (char) key;
        return switch (key) {
            case 32 -> "key.keyboard.space";
            case 256 -> "key.keyboard.escape";
            case 257 -> "key.keyboard.enter";
            case 258 -> "key.keyboard.tab";
            case 259 -> "key.keyboard.backspace";
            case 261 -> "key.keyboard.delete";
            case 262 -> "key.keyboard.right";
            case 263 -> "key.keyboard.left";
            case 264 -> "key.keyboard.down";
            case 265 -> "key.keyboard.up";
            case 260 -> "key.keyboard.insert";
            case 266 -> "key.keyboard.page.up";
            case 267 -> "key.keyboard.page.down";
            case 268 -> "key.keyboard.home";
            case 269 -> "key.keyboard.end";
            case 340 -> "key.keyboard.left.shift";
            case 341 -> "key.keyboard.left.control";
            case 342 -> "key.keyboard.left.alt";
            default -> throw new IllegalArgumentException("raw key " + key + " has no name here; add it to Driver.glfwKeyName");
        };
    }

    void rawKey(int glfwKey, boolean down) {
        namedKey(glfwKeyName(glfwKey), down);
    }

    /** One key event through KeyboardHandler.keyPress, with the modifier bits and aux field the platform layer would give. */
    void namedKey(String name, boolean down) {
        int key = InputConstants.getKey(name).getValue();
        // the modifier bits are as they are after a press and before a release of the modifier itself
        int bit = switch (name) {
            case "key.keyboard.left.shift" -> 1;
            case "key.keyboard.left.control" -> Compat.SDL ? 0x40 : 2;
            case "key.keyboard.left.alt" -> Compat.SDL ? 0x100 : 4;
            default -> 0;
        };
        if (down) mods |= bit;
        int aux = 0; // GLFW scancode: platform specific, vanilla only uses it for unknown keys
        if (Compat.SDL) {
            // SDL keycode: the character for printable keys, scancode | 1<<30 for the rest
            String k = name.substring("key.keyboard.".length());
            aux = k.length() == 1 ? k.charAt(0) : switch (k) {
                case "space" -> 32;
                case "escape" -> 27;
                case "enter" -> 13;
                case "tab" -> 9;
                case "backspace" -> 8;
                case "delete" -> 127;
                default -> key | 0x40000000;
            };
        }
        call(keyPress, mc().keyboardHandler, window(), down ? 1 : 0, new KeyEvent(key, aux, mods));
        if (!down) mods &= ~bit;
    }

    /** Mouse button by GLFW number (0 left, 1 right, 2 middle), translated for the platform layer. */
    void button(int button, boolean down) {
        String name = button == 0 ? "key.mouse.left" : button == 1 ? "key.mouse.right" : "key.mouse.middle";
        rawButton(InputConstants.getKey(name).getValue(), down);
    }

    void rawButton(int button, boolean down) {
        call(onButton, mc().mouseHandler, window(), new MouseButtonInfo(button, mods), down ? 1 : 0);
    }

    void key(String name, boolean down) {
        KeyMapping k = KeyMapping.get(name);
        if (k == null) throw new IllegalArgumentException("unknown key mapping " + name);
        String bound = k.saveString(); // e.g. key.keyboard.w, key.mouse.left
        InputConstants.Key key = InputConstants.getKey(bound);
        if (down) held.add(name);
        else held.remove(name);
        if (key.getType() == InputConstants.Type.MOUSE) rawButton(key.getValue(), down);
        else namedKey(bound, down);
    }

    void typeText(String text) {
        if (textInput != null) call(textInput, mc().keyboardHandler, window(), text); // SDL: one text event
        else text.codePoints().forEach(cp -> call(charTyped, mc().keyboardHandler, window(), new CharacterEvent(cp)));
    }

    void moveTo(double x, double y) {
        MouseHandler mh = mc().mouseHandler;
        if (onMove.getParameterCount() == 5) call(onMove, mh, window(), x, y, x - mh.xpos(), y - mh.ypos());
        else call(onMove, mh, window(), x, y);
    }

    void moveBy(double dx, double dy) {
        MouseHandler mh = mc().mouseHandler;
        if ((Boolean) Hooks.priv(mh, MouseHandler.class, "ignoreFirstMove")) moveTo(mh.xpos(), mh.ypos());
        moveTo(mh.xpos() + dx, mh.ypos() + dy);
    }

    void scroll(double dy) {
        call(onScroll, mc().mouseHandler, window(), 0.0, dy);
    }

    /** Moves the cursor to a point given in GUI-scaled coordinates. */
    void moveGui(double gx, double gy) {
        Window w = mc().getWindow();
        MouseHandler mh = mc().mouseHandler;
        if ((Boolean) Hooks.priv(mh, MouseHandler.class, "ignoreFirstMove")) moveTo(mh.xpos(), mh.ypos());
        moveTo(gx * w.getScreenWidth() / w.getGuiScaledWidth(), gy * w.getScreenHeight() / w.getGuiScaledHeight());
    }

    double[] slotCenter(int index) {
        if (!(Compat.screen(mc()) instanceof AbstractContainerScreen<?> s)) throw new IllegalStateException("no container screen open");
        if (index < 0 || index >= s.getMenu().slots.size()) throw new IllegalArgumentException("slot " + index + " out of range");
        Slot slot = s.getMenu().slots.get(index);
        int left = (Integer) Hooks.priv(s, AbstractContainerScreen.class, "leftPos");
        int top = (Integer) Hooks.priv(s, AbstractContainerScreen.class, "topPos");
        return new double[]{left + slot.x + 8, top + slot.y + 8};
    }

    double[] widgetCenter(JsonElement which) {
        Screen s = Compat.screen(mc());
        if (s == null) throw new IllegalStateException("no screen open");
        int n = 0;
        for (GuiEventListener c : s.children()) {
            if (!(c instanceof AbstractWidget w) || !w.visible) continue;
            boolean match = which.getAsJsonPrimitive().isNumber() ? n == which.getAsInt()
                    : w.getMessage().getString().toLowerCase().contains(which.getAsString().toLowerCase());
            n++;
            if (match) return new double[]{w.getX() + w.getWidth() / 2.0, w.getY() + w.getHeight() / 2.0};
        }
        throw new IllegalStateException("no widget " + which + " on " + s.getClass().getSimpleName());
    }

    // ------------------------------------------------------------------ scheduling

    private void later(long ticks, Runnable r) {
        releases.add(new Object[]{t + ticks, r});
    }

    private void fail(String why) {
        System.err.println("[golem-rec] script failed at step " + pc + ": " + why);
        Hooks.note("script-failed step=" + pc + ": " + why);
        finish("failed: " + why);
    }

    private void finish(String reason) {
        if (finished) return;
        finished = true;
        try {
            for (String name : new ArrayList<>(held)) key(name, false);
        } catch (Throwable e) {
            // shutting down anyway
        }
        Hooks.end(reason);
        System.err.println("[golem-rec] script finished: " + reason + " (tick " + t + ")");
        mc().stop();
    }

    boolean cond(String c) {
        Minecraft mc = mc();
        LocalPlayer p = mc.player;
        Screen s = Compat.screen(mc);
        if (c.startsWith("!")) return !cond(c.substring(1));
        if (c.startsWith("screen:")) return s != null && s.getClass().getSimpleName().equals(c.substring(7));
        if (c.startsWith("y<")) return p != null && p.getY() < Double.parseDouble(c.substring(2));
        if (c.startsWith("y>")) return p != null && p.getY() > Double.parseDouble(c.substring(2));
        if (c.startsWith("health<")) return p != null && p.getHealth() < Float.parseFloat(c.substring(7));
        if (c.startsWith("food<")) return p != null && p.getFoodData().getFoodLevel() < Integer.parseInt(c.substring(5));
        if (c.startsWith("x<")) return p != null && p.getX() < Double.parseDouble(c.substring(2));
        if (c.startsWith("x>")) return p != null && p.getX() > Double.parseDouble(c.substring(2));
        if (c.startsWith("z<")) return p != null && p.getZ() < Double.parseDouble(c.substring(2));
        if (c.startsWith("z>")) return p != null && p.getZ() > Double.parseDouble(c.substring(2));
        return switch (c) {
            case "inWorld" -> p != null && mc.level != null && s == null && Compat.overlay(mc) == null;
            case "noOverlay" -> Compat.overlay(mc) == null;
            case "onGround" -> p != null && p.onGround();
            case "screen" -> s != null;
            case "noScreen" -> s == null;
            case "container" -> p != null && p.containerMenu != p.inventoryMenu;
            case "dead" -> p != null && p.isDeadOrDying();
            case "alive" -> p != null && !p.isDeadOrDying() && p.getHealth() > 0;
            case "inWater" -> p != null && p.isInWater();
            case "riding" -> p != null && p.isPassenger();
            case "flying" -> p != null && p.getAbilities().flying;
            case "fallFlying" -> p != null && p.isFallFlying();
            case "usingItem" -> p != null && p.isUsingItem();
            case "grabbed" -> mc.mouseHandler.isMouseGrabbed();
            default -> throw new IllegalArgumentException("unknown condition " + c);
        };
    }

    /** Called on the main thread right before Minecraft.tick() (and before its TickStart record). */
    void beforeTick(Minecraft mc) {
        mcRef[0] = mc;
        if (finished) return;
        if (!ready) {
            if (mc.player == null || mc.level == null || Compat.screen(mc) != null || Compat.overlay(mc) != null) {
                Screen sc = Compat.screen(mc);
                if (sc != null && packPrompt != null && sc.getClass().getSimpleName().equals("PackConfirmScreen")) {
                    // answer the join-time pack prompt like a person at the keyboard: Tab to the button
                    // (the first button is yes/proceed, the second no/disconnect), then Enter
                    promptTicks++;
                    int tabs = packPrompt.equalsIgnoreCase("yes") || packPrompt.equalsIgnoreCase("proceed") ? 1 : 2;
                    if (promptTicks >= 20 && promptTicks < 20 + 2 * tabs) {
                        rawKey(258, (promptTicks - 20) % 2 == 0);
                    } else if (promptTicks == 24 + 2 * tabs) {
                        rawKey(257, true);
                    } else if (promptTicks == 25 + 2 * tabs) {
                        rawKey(257, false);
                    }
                    return;
                }
                promptTicks = 0;
                if (sc != null && sc.getClass().getSimpleName().equals("DisconnectedScreen")) {
                    fail("disconnected before the world was joined");
                    return;
                }
                if (++notReadyFrames % 200 == 0)
                    System.err.println("[golem-rec] waiting for world: player=" + (mc.player != null) + " screen="
                            + (Compat.screen(mc) == null ? null : Compat.screen(mc).getClass().getSimpleName()));
                return;
            }
            // Start in a fixed phase of the player's 20-tick position reminder, so that two recordings of a
            // script put the periodic position packet on the same script ticks.
            // Also wait until the player has landed and the world has been up for a second: the join itself
            // (first position packets, the on-ground flip) takes a varying number of ticks.
            if (++settled < 20 || !mc.player.onGround()) return;
            if ((Integer) Hooks.priv(mc.player, LocalPlayer.class, "positionReminder") != 0) return;
            ready = true;
            startTick = Hooks.tick;
            if (!mc.isWindowActive()) {
                Hooks.note("window not focused at script start; delivering a focus event");
                if (onFocus.getParameterCount() == 1) call(onFocus, mc.getWindow(), true);
                else call(onFocus, mc.getWindow(), window(), true);
            }
            Hooks.note("script-start tick=" + Hooks.tick + " grabbed=" + mc.mouseHandler.isMouseGrabbed() + " focused=" + mc.isWindowActive());
            System.err.println("[golem-rec] script starts at client tick " + Hooks.tick + " grabbed=" + mc.mouseHandler.isMouseGrabbed());
        }
        if (mc.player == null && !away && !"inWorld".equals(until)) {
            // ({"until": "inWorld"} waits through a reconfiguration or a transfer, when there is no player)
            fail("disconnected");
            return;
        }
        try {
            for (Iterator<Object[]> it = releases.iterator(); it.hasNext(); ) {
                Object[] r = it.next();
                if ((Long) r[0] <= t) {
                    it.remove();
                    ((Runnable) r[1]).run();
                }
            }
            if (fuzz != null && !fuzz.tick()) fuzz = null;
            run();
        } catch (Throwable e) {
            e.printStackTrace();
            fail(e.toString());
        }
        t++;
    }

    private boolean blocked() {
        if (fuzz != null || lookTarget != null || !mouse.isEmpty()) return true;
        if (t < blockedUntil || Hooks.frame <= frameGate) return true;
        if (until != null) {
            if (cond(until)) {
                until = null;
                return false;
            }
            if (t >= untilDeadline) {
                String u = until;
                until = null;
                fail("timeout waiting for " + u);
            }
            return true;
        }
        return false;
    }

    private void run() {
        while (!finished && !blocked()) {
            JsonObject step = macro.poll();
            if (step == null) {
                if (pc >= steps.size()) {
                    if (releases.isEmpty()) finish("ok");
                    return;
                }
                step = steps.get(pc++);
                if (step.has("meta")) continue;
            }
            exec(step);
        }
    }

    private static JsonObject obj(String json) {
        return JsonParser.parseString(json).getAsJsonObject();
    }

    private static String q(String s) {
        return new com.google.gson.JsonPrimitive(s).toString();
    }

    private void exec(JsonObject s) {
        if (s.has("wait")) {
            blockedUntil = t + s.get("wait").getAsLong();
        } else if (s.has("away")) {
            away = s.get("away").getAsBoolean();
        } else if (s.has("until")) {
            until = s.get("until").getAsString();
            untilDeadline = t + (s.has("timeout") ? s.get("timeout").getAsLong() : 400);
        } else if (s.has("key")) {
            key(s.get("key").getAsString(), s.get("down").getAsBoolean());
        } else if (s.has("tap")) {
            String name = s.get("tap").getAsString();
            key(name, true);
            later(s.has("ticks") ? s.get("ticks").getAsLong() : 1, () -> key(name, false));
        } else if (s.has("raw")) {
            rawKey(s.get("raw").getAsInt(), s.get("down").getAsBoolean());
        } else if (s.has("rawtap")) {
            int k = s.get("rawtap").getAsInt();
            rawKey(k, true);
            later(s.has("ticks") ? s.get("ticks").getAsLong() : 1, () -> rawKey(k, false));
        } else if (s.has("button") && !s.has("drag")) {
            // (a "drag" step names its button too: it is handled below)
            button(s.get("button").getAsInt(), s.get("down").getAsBoolean());
        } else if (s.has("type")) {
            typeText(s.get("type").getAsString());
        } else if (s.has("scroll")) {
            scroll(s.get("scroll").getAsDouble());
        } else if (s.has("mouse")) {
            JsonArray a = s.getAsJsonArray("mouse");
            mouse.add(new double[]{a.get(0).getAsDouble(), a.get(1).getAsDouble()});
        } else if (s.has("turn")) {
            JsonArray a = s.getAsJsonArray("turn");
            int n = s.has("ticks") ? s.get("ticks").getAsInt() : 1;
            for (int i = 0; i < n; i++) mouse.add(new double[]{a.get(0).getAsDouble() / n, a.get(1).getAsDouble() / n});
        } else if (s.has("lookat_rel")) {
            JsonArray a = s.getAsJsonArray("lookat_rel");
            Vec3 eye = mc().player.getEyePosition();
            lookTarget = new double[]{eye.x + a.get(0).getAsDouble(), eye.y + a.get(1).getAsDouble(), eye.z + a.get(2).getAsDouble()};
            lookTicks = s.has("ticks") ? s.get("ticks").getAsInt() : 5;
        } else if (s.has("look") || s.has("lookat")) {
            JsonArray a = s.getAsJsonArray(s.has("look") ? "look" : "lookat");
            lookTarget = new double[a.size()];
            for (int i = 0; i < a.size(); i++) lookTarget[i] = a.get(i).getAsDouble();
            lookTicks = s.has("ticks") ? s.get("ticks").getAsInt() : 5;
        } else if (s.has("chat") || s.has("cmd")) {
            String text = s.has("chat") ? s.get("chat").getAsString() : "/" + s.get("cmd").getAsString();
            macro.add(obj("{\"tap\":\"key.chat\"}"));
            macro.add(obj("{\"until\":\"screen:ChatScreen\",\"timeout\":40}"));
            macro.add(obj("{\"wait\":1}"));
            macro.add(obj("{\"type\":" + q(text) + "}"));
            macro.add(obj("{\"wait\":1}"));
            macro.add(obj("{\"rawtap\":257}"));
            macro.add(obj("{\"until\":\"noScreen\",\"timeout\":40}"));
            macro.add(obj("{\"wait\":" + (s.has("after") ? s.get("after").getAsInt() : 2) + "}"));
        } else if (s.has("click")) {
            JsonObject c = s.get("click").isJsonObject() ? s.getAsJsonObject("click") : obj("{\"slot\":" + s.get("click").getAsInt() + "}");
            int btn = c.has("button") ? c.get("button").getAsInt() : 0;
            boolean shift = c.has("shift") && c.get("shift").getAsBoolean();
            double[] at = c.has("slot") ? slotCenter(c.get("slot").getAsInt())
                    : c.has("widget") ? widgetCenter(c.get("widget"))
                    : new double[]{c.getAsJsonArray("xy").get(0).getAsDouble(), c.getAsJsonArray("xy").get(1).getAsDouble()};
            moveGui(at[0], at[1]);
            int clicks = c.has("double") && c.get("double").getAsBoolean() ? 2 : 1;
            // A human moves, then clicks: let a frame consume the movement first. (A press in the same frame as
            // the move makes vanilla treat it as a drag: QUICK_CRAFT instead of PICKUP.)
            frameGate = Hooks.frame;
            macro.addFirst(obj("{\"_press\":" + btn + ",\"shift\":" + shift + ",\"again\":" + (clicks - 1) + "}"));
        } else if (s.has("_press")) {
            int btn = s.get("_press").getAsInt();
            boolean shift = s.get("shift").getAsBoolean();
            if (shift) rawKey(340, true);
            // press on this tick, release on the next, like a real (fast) click
            macro.addFirst(obj("{\"_release\":" + btn + ",\"shift\":" + shift + ",\"again\":" + s.get("again").getAsInt() + "}"));
            macro.addFirst(obj("{\"wait\":1}"));
            button(btn, true);
        } else if (s.has("_release")) {
            int btn = s.get("_release").getAsInt();
            button(btn, false);
            if (s.get("again").getAsInt() > 0) {
                macro.addFirst(obj("{\"_release\":" + btn + ",\"shift\":" + s.get("shift").getAsBoolean() + ",\"again\":0}"));
                macro.addFirst(obj("{\"wait\":1}"));
                button(btn, true);
            } else {
                if (s.get("shift").getAsBoolean()) rawKey(340, false);
                macro.addFirst(obj("{\"wait\":1}"));
            }
        } else if (s.has("hover")) {
            JsonElement h = s.get("hover");
            double[] at = h.isJsonArray() ? new double[]{h.getAsJsonArray().get(0).getAsDouble(), h.getAsJsonArray().get(1).getAsDouble()}
                    : slotCenter(h.getAsInt());
            moveGui(at[0], at[1]);
            frameGate = Hooks.frame;
            blockedUntil = t + 1;
        } else if (s.has("drag")) {
            // quick-craft drag over slots with a button held
            JsonArray slots = s.getAsJsonArray("drag");
            int btn = s.has("button") ? s.get("button").getAsInt() : 0;
            List<JsonObject> seq = new ArrayList<>();
            seq.add(obj("{\"hover\":" + slots.get(0).getAsInt() + "}"));
            seq.add(obj("{\"button\":" + btn + ",\"down\":true}"));
            seq.add(obj("{\"wait\":1}"));
            for (int i = 1; i < slots.size(); i++) seq.add(obj("{\"hover\":" + slots.get(i).getAsInt() + "}"));
            seq.add(obj("{\"button\":" + btn + ",\"down\":false}"));
            seq.add(obj("{\"wait\":1}"));
            for (int i = seq.size() - 1; i >= 0; i--) macro.addFirst(seq.get(i));
        } else if (s.has("server")) {
            String fifo = System.getProperty("golem.server.fifo");
            if (fifo == null) throw new IllegalStateException("no golem.server.fifo");
            try (FileWriter w = new FileWriter(fifo, true)) {
                w.write(s.get("server").getAsString() + "\n");
            } catch (Exception e) {
                throw new RuntimeException(e);
            }
            // Out-of-band input: noted so a replay of this tape can issue it at the same tick.
            Hooks.note("script: server " + s.get("server").getAsString());
            blockedUntil = t + (s.has("after") ? s.get("after").getAsLong() : 5);
        } else if (s.has("note")) {
            Hooks.note("script: " + s.get("note").getAsString());
        } else if (s.has("fuzz")) {
            fuzz = new Fuzz(s.getAsJsonObject("fuzz"));
        } else if (s.has("end")) {
            pc = steps.size();
        } else {
            throw new IllegalArgumentException("unknown step " + s);
        }
    }

    /** Called on the main thread right after Minecraft.tick() returned (after TickEnd + State). */
    void afterTick(Minecraft mc) {
        if (!ready || finished) return;
        try {
            if (lookTarget != null) {
                LocalPlayer p = mc.player;
                if (p == null || !mc.mouseHandler.isMouseGrabbed()) {
                    lookTarget = null;
                    return;
                }
                double yaw, pitch;
                if (lookTarget.length == 3) {
                    Vec3 eye = p.getEyePosition();
                    double dx = lookTarget[0] - eye.x, dy = lookTarget[1] - eye.y, dz = lookTarget[2] - eye.z;
                    yaw = Math.toDegrees(Math.atan2(-dx, dz));
                    pitch = -Math.toDegrees(Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)));
                } else {
                    yaw = lookTarget[0];
                    pitch = lookTarget[1];
                }
                double dyaw = yaw - p.getYRot();
                dyaw -= 360.0 * Math.floor((dyaw + 180.0) / 360.0);
                double dpitch = pitch - p.getXRot();
                double ss = mc.options.sensitivity().get() * 0.6F + 0.2F;
                double perPixel = ss * ss * ss * 8.0 * 0.15;
                double sx = mc.options.invertMouseX().get() ? -1 : 1, sy = mc.options.invertMouseY().get() ? -1 : 1;
                int n = Math.max(1, lookTicks);
                moveBy(sx * dyaw / perPixel / n, sy * dpitch / perPixel / n);
                if (--lookTicks <= 0) lookTarget = null;
            } else if (!mouse.isEmpty()) {
                double[] d = mouse.poll();
                moveBy(d[0], d[1]);
            } else if (fuzz != null) {
                fuzz.mouse();
            }
        } catch (Throwable e) {
            e.printStackTrace();
            fail(e.toString());
        }
    }

    // ------------------------------------------------------------------ fuzzer

    /** Seeded random play: every decision comes from the seed, the tick number and what screen is open. */
    final class Fuzz {
        final SplittableRandom r;
        long left;
        final boolean gui, combat;
        double vx, vy; // mouse velocity (pixels per tick), a damped random walk
        int invTicks;
        int deadTicks;
        static final String[] MOVE = {"key.forward", "key.forward", "key.forward", "key.back", "key.left", "key.right"};
        // "rich" mode (opt-in; without it every decision is exactly the plain fuzzer's): its own
        // random stream, so the plain stream `r` is untouched by what rich mode adds.
        final SplittableRandom rr;
        final List<double[]> targets = new ArrayList<>();
        final List<String> kit = new ArrayList<>();
        long kitEvery;
        double[] aim; // world point the mouse is turning toward
        int aimTicks;
        int aimAction;

        Fuzz(JsonObject o) {
            long seed = o.has("seed") ? o.get("seed").getAsLong() : 0;
            r = new SplittableRandom(seed);
            left = o.has("ticks") ? o.get("ticks").getAsLong() : 600;
            gui = !o.has("gui") || o.get("gui").getAsBoolean();
            combat = !o.has("actions") || o.get("actions").getAsBoolean();
            if (o.has("rich")) {
                JsonObject rich = o.getAsJsonObject("rich");
                rr = new SplittableRandom(seed * 0x9E3779B97F4A7C15L + 0x632BE59BD9B4E019L);
                if (rich.has("targets")) {
                    for (JsonElement e : rich.getAsJsonArray("targets")) {
                        JsonArray a = e.getAsJsonArray();
                        targets.add(new double[]{a.get(0).getAsDouble(), a.get(1).getAsDouble(), a.get(2).getAsDouble()});
                    }
                }
                if (rich.has("kit")) for (JsonElement e : rich.getAsJsonArray("kit")) kit.add(e.getAsString());
                kitEvery = rich.has("kitEvery") ? rich.get("kitEvery").getAsLong() : 300;
            } else {
                rr = null;
            }
        }

        /** Rich mode, in the world with no screen: aim at something, then act on it with the held item. */
        void richTick(LocalPlayer p) {
            if (!kit.isEmpty() && kitEvery > 0 && left % kitEvery == 0) {
                // refill one kit item (out of band, noted like a script `server` step)
                String give = "give " + p.getName().getString() + " " + kit.get(rr.nextInt(kit.size()));
                String fifo = System.getProperty("golem.server.fifo");
                if (fifo != null) {
                    try (FileWriter w = new FileWriter(fifo, true)) {
                        w.write(give + "\n");
                    } catch (Exception e) {
                        throw new RuntimeException(e);
                    }
                    Hooks.note("script: server " + give);
                }
            }
            if (aim != null) return;
            double x = rr.nextDouble();
            if (x < 0.04) {
                startAim(p);
            } else if (x < 0.065) {
                String k = "key.hotbar." + (1 + rr.nextInt(9));
                key(k, true);
                later(1, () -> key(k, false));
            } else if (x < 0.075) {
                act(rr.nextInt(5));
            }
        }

        void startAim(LocalPlayer p) {
            double k = rr.nextDouble();
            double[] at = null;
            if (k < 0.35 && !targets.isEmpty()) {
                double[] tg = targets.get(rr.nextInt(targets.size()));
                at = new double[]{tg[0], tg[1], tg[2]};
            } else if (k < 0.65) {
                List<net.minecraft.world.entity.Entity> es = mc().level.getEntities(p, p.getBoundingBox().inflate(4.0), e -> e.isAlive());
                if (!es.isEmpty()) {
                    Vec3 c = es.get(rr.nextInt(es.size())).getBoundingBox().getCenter();
                    at = new double[]{c.x, c.y, c.z};
                }
            }
            if (at == null) {
                net.minecraft.core.BlockPos base = p.blockPosition();
                for (int i = 0; i < 12 && at == null; i++) {
                    net.minecraft.core.BlockPos bp = base.offset(rr.nextInt(-3, 4), rr.nextInt(-2, 3), rr.nextInt(-3, 4));
                    if (!mc().level.getBlockState(bp).isAir()) {
                        at = new double[]{bp.getX() + 0.5 + (rr.nextDouble() - 0.5) * 0.9, bp.getY() + 0.5 + (rr.nextDouble() - 0.5) * 0.9, bp.getZ() + 0.5 + (rr.nextDouble() - 0.5) * 0.9};
                    }
                }
            }
            if (at == null) return;
            aim = at;
            aimTicks = rr.nextInt(3, 9);
            aimAction = rr.nextInt(6);
        }

        /** 0 tap use, 1 hold use, 2 tap attack, 3 hold attack (mining), 4 pick block, 5 nothing. */
        void act(int what) {
            switch (what) {
                case 0 -> {
                    key("key.use", true);
                    later(1, () -> key("key.use", false));
                }
                case 1 -> {
                    int n = rr.nextInt(2, 45);
                    key("key.use", true);
                    later(n, () -> key("key.use", false));
                }
                case 2 -> {
                    key("key.attack", true);
                    later(1, () -> key("key.attack", false));
                }
                case 3 -> {
                    int n = rr.nextInt(5, 80);
                    key("key.attack", true);
                    later(n, () -> key("key.attack", false));
                }
                case 4 -> {
                    key("key.pickItem", true);
                    later(1, () -> key("key.pickItem", false));
                }
                default -> {
                }
            }
        }

        /** Rich mode: one tick of turning toward `aim` (the `lookat` step's arithmetic); acts when there. */
        boolean richMouse() {
            if (aim == null) return false;
            LocalPlayer p = mc().player;
            Minecraft mc = mc();
            Vec3 eye = p.getEyePosition();
            double dx = aim[0] - eye.x, dy = aim[1] - eye.y, dz = aim[2] - eye.z;
            double yaw = Math.toDegrees(Math.atan2(-dx, dz));
            double pitch = -Math.toDegrees(Math.atan2(dy, Math.sqrt(dx * dx + dz * dz)));
            double dyaw = yaw - p.getYRot();
            dyaw -= 360.0 * Math.floor((dyaw + 180.0) / 360.0);
            double dpitch = pitch - p.getXRot();
            double ss = mc.options.sensitivity().get() * 0.6F + 0.2F;
            double perPixel = ss * ss * ss * 8.0 * 0.15;
            int n = Math.max(1, aimTicks);
            moveBy(Math.rint(dyaw / perPixel / n), Math.rint(dpitch / perPixel / n));
            if (--aimTicks <= 0) {
                aim = null;
                act(aimAction);
            }
            return true;
        }

        void toggle(String name, double pDown, double pUp) {
            if (held.contains(name)) {
                if (r.nextDouble() < pUp) key(name, false);
            } else if (r.nextDouble() < pDown) key(name, true);
        }

        void releaseAll() {
            for (String name : new ArrayList<>(held)) key(name, false);
        }

        boolean tick() {
            if (--left < 0) {
                releaseAll();
                if (Compat.screen(mc()) != null) rawKey(256, true);
                later(1, () -> {
                    if ((mods & 1) != 0) rawKey(340, false);
                });
                return false;
            }
            Screen s = Compat.screen(mc());
            LocalPlayer p = mc().player;
            if (p == null) return true;
            if (s != null && s.getClass().getSimpleName().equals("DeathScreen")) {
                if (++deadTicks == 30) {
                    double[] at = widgetCenter(new com.google.gson.JsonPrimitive(0));
                    moveGui(at[0], at[1]);
                    button(0, true);
                    later(1, () -> button(0, false));
                }
                if (deadTicks > 60) deadTicks = 0;
                return true;
            }
            deadTicks = 0;
            if (s instanceof AbstractContainerScreen<?> cs) {
                invTicks++;
                int n = cs.getMenu().slots.size();
                double x = r.nextDouble();
                if (x < 0.25) {
                    double[] at = slotCenter(r.nextInt(n));
                    moveGui(at[0], at[1]);
                } else if (x < 0.45) {
                    int btn = r.nextDouble() < 0.75 ? 0 : 1;
                    boolean shift = r.nextDouble() < 0.2;
                    if (shift) rawKey(340, true);
                    button(btn, true);
                    later(1, () -> {
                        button(btn, false);
                        if (shift) rawKey(340, false);
                    });
                } else if (x < 0.50) {
                    String k = "key.hotbar." + (1 + r.nextInt(9));
                    key(k, true);
                    later(1, () -> key(k, false));
                } else if (x < 0.53) {
                    key("key.drop", true);
                    later(1, () -> key("key.drop", false));
                } else if (x < 0.55) {
                    key("key.swapOffhand", true);
                    later(1, () -> key("key.swapOffhand", false));
                } else if (x < 0.57) {
                    // click outside the window area: drops the carried stack
                    moveGui(2, 2);
                }
                if (rr != null && rr.nextDouble() < 0.03) {
                    // rich: movement keys pressed / released while the screen is open
                    String m = MOVE[rr.nextInt(MOVE.length)];
                    key(m, !held.contains(m));
                }
                if (invTicks > 10 && r.nextDouble() < 0.04) {
                    invTicks = 0;
                    if (r.nextBoolean()) {
                        rawKey(256, true);
                        later(1, () -> rawKey(256, false));
                    } else {
                        key("key.inventory", true);
                        later(1, () -> key("key.inventory", false));
                    }
                }
                return true;
            }
            if (s != null) {
                // some other screen (chat, pause...): close it
                rawKey(256, true);
                later(1, () -> rawKey(256, false));
                return true;
            }
            for (String m : new String[]{"key.forward", "key.back", "key.left", "key.right"}) {
                double down = m.equals("key.forward") ? 0.08 : 0.02;
                toggle(m, down, m.equals("key.forward") ? 0.02 : 0.08);
            }
            toggle("key.jump", 0.04, 0.25);
            toggle("key.sprint", 0.03, 0.03);
            toggle("key.sneak", 0.01, 0.08);
            if (combat) {
                toggle("key.attack", 0.03, 0.10);
                toggle("key.use", 0.02, 0.12);
            }
            double x = r.nextDouble();
            if (x < 0.02) {
                String k = "key.hotbar." + (1 + r.nextInt(9));
                key(k, true);
                later(1, () -> key(k, false));
            } else if (x < 0.03) {
                scroll(r.nextBoolean() ? 1 : -1);
            } else if (x < 0.035) {
                key("key.swapOffhand", true);
                later(1, () -> key("key.swapOffhand", false));
            } else if (x < 0.04) {
                key("key.drop", true);
                later(1, () -> key("key.drop", false));
            } else if (x < 0.045) {
                key("key.pickItem", true);
                later(1, () -> key("key.pickItem", false));
            } else if (gui && x < 0.052) {
                // rich: half the time keep the held keys down while the inventory opens
                if (rr == null || rr.nextBoolean()) releaseAll();
                key("key.inventory", true);
                later(1, () -> key("key.inventory", false));
            }
            if (rr != null) richTick(p);
            return true;
        }

        void mouse() {
            if (Compat.screen(mc()) != null || !mc().mouseHandler.isMouseGrabbed()) return;
            if (rr != null && richMouse()) return;
            // damped random walk with occasional flicks; whole pixels, like a real mouse
            vx = vx * 0.85 + (r.nextDouble() - 0.5) * 14;
            vy = vy * 0.80 + (r.nextDouble() - 0.5) * 6;
            LocalPlayer p = mc().player;
            if (p != null) vy -= p.getXRot() * 0.02; // drift back toward the horizon
            if (r.nextDouble() < 0.01) vx += (r.nextDouble() - 0.5) * 300;
            if (r.nextDouble() < 0.01) vy += (r.nextDouble() - 0.5) * 120;
            double dx = Math.rint(vx), dy = Math.rint(vy);
            if (r.nextDouble() < 0.3) return; // no mouse event this tick
            if (dx != 0 || dy != 0) moveBy(dx, dy);
        }
    }
}
