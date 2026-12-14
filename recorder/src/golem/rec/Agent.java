package golem.rec;

import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeModel;
import java.lang.classfile.CodeTransform;
import java.lang.classfile.MethodModel;
import java.lang.classfile.instruction.ReturnInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.lang.reflect.AccessFlag;
import java.security.ProtectionDomain;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.zip.ZipFile;

/**
 * -javaagent entry point. Rewrites a fixed list of vanilla methods (26.x jars are unobfuscated) so
 * that they call static methods of {@link Hooks} on entry and/or before each return. Nothing else in
 * the game is touched: no mod loader, no mixins, the brand stays "vanilla".
 *
 * A hook for target method  C.m(A, B)R  is  Hooks.<name>(Object self, A, B)V  (no self for statics).
 *
 * `java -cp recorder.jar golem.rec.Agent --check client.jar` verifies every hook against a client jar
 * (target exists, hook method with the right descriptor exists) without starting the game.
 */
public final class Agent {
    static final String NOARGS = "()";

    record Hook(String owner, String method, String descPrefix, String entry, String exit, boolean optional) {}

    static final List<Hook> HOOKS = new ArrayList<>();

    static void hook(String owner, String method, String descPrefix, String entry, String exit) {
        HOOKS.add(new Hook(owner, method, descPrefix, entry, exit, false));
    }

    static void opt(String owner, String method, String descPrefix, String entry, String exit) {
        HOOKS.add(new Hook(owner, method, descPrefix, entry, exit, true));
    }

    static {
        String mc = "net/minecraft/client/";
        String net = "net/minecraft/network/";
        hook(mc + "Minecraft", "runTick", "(Z)", "frameStart", null);
        hook(mc + "Minecraft", "tick", "()", "tickStart", "tickEnd");
        hook(net + "Connection", "sendPacket", "(Lnet/minecraft/network/protocol/Packet;", "sendPacket", null);
        hook(net + "Connection", "setupOutboundProtocol", "(", "outboundProtocol", null);
        hook(net + "Connection", "channelRead0", "(Lio/netty/channel/ChannelHandlerContext;Lnet/minecraft/network/protocol/Packet;)", "readEnter", "readExit");
        hook(net + "PacketDecoder", "decode", "(", "decodeEnter", "decodeExit");
        hook(net + "PacketEncoder", "encode", "(Lio/netty/channel/ChannelHandlerContext;Lnet/minecraft/network/protocol/Packet;", null, "encoded");
        hook(net + "protocol/PacketUtils", "ensureRunningOnSameThread",
                "(Lnet/minecraft/network/protocol/Packet;Lnet/minecraft/network/PacketListener;Lnet/minecraft/network/PacketProcessor;)", "ensure", null);
        hook(mc + "multiplayer/ClientPacketListener", "handleBundlePacket", "(", null, "bundleEnd");
        hook(mc + "KeyboardHandler", "keyPress", "(JI", "keyPress", null);
        hook(mc + "KeyboardHandler", "charTyped", "(J", "charTyped", null);
        hook(mc + "MouseHandler", "onButton", "(J", "mouseButton", null);
        opt(mc + "MouseHandler", "onMove", "(JDD)", "mouseMove", null);        // GLFW (<= 26.2)
        opt(mc + "MouseHandler", "onMove", "(JDDDD)", "mouseMoveRel", null);   // SDL (26.3): absolute + relative
        hook(mc + "MouseHandler", "onScroll", "(JDD)", "mouseScroll", null);
        hook(mc + "MouseHandler", "turnPlayer", "(D)", "turnPlayer", null);
        opt("com/mojang/blaze3d/platform/Window", "onFocus", "(JZ)", "windowFocus", null);
        opt("com/mojang/blaze3d/platform/Window", "onFocus", "(Z)", "windowFocusSdl", null);
        opt(mc + "gui/Gui", "setScreen", "(Lnet/minecraft/client/gui/screens/Screen;)", "setScreen", null);
        opt(mc + "Minecraft", "setScreen", "(Lnet/minecraft/client/gui/screens/Screen;)", "setScreenMc", null);
        hook(mc + "multiplayer/ClientPacketListener", "sendChat", "(Ljava/lang/String;)", "sendChat", null);
        hook(mc + "multiplayer/ClientPacketListener", "sendCommand", "(Ljava/lang/String;)", "sendCommand", null);
        hook(mc + "multiplayer/ClientPacketListener", "sendUnattendedCommand", "(Ljava/lang/String;", "sendUnattendedCommand", null);
        String gm = mc + "multiplayer/MultiPlayerGameMode";
        hook(gm, "handleContainerInput", "(III", "containerInput", null);
        opt(gm, "handleInventoryButtonClick", "(II)", "inventoryButtonClick", null);
        opt(gm, "handlePlaceRecipe", "(I", "placeRecipe", null);
        opt(gm, "handleCreativeModeItemAdd", "(", "creativeItemAdd", null);
        opt(gm, "handleCreativeModeItemDrop", "(", "creativeItemDrop", null);
        opt(gm, "handlePickItemFromBlock", "(", "pickItemFromBlock", null);
        opt(gm, "handlePickItemFromEntity", "(", "pickItemFromEntity", null);
        opt(gm, "handleSlotStateChanged", "(IIZ)", "slotStateChanged", null);
        opt(gm, "releaseUsingItem", "(", "releaseUsingItem", null);
        opt(mc + "gui/screens/inventory/AnvilScreen", "onNameChanged", "(Ljava/lang/String;)", "anvilName", null);
        opt(mc + "gui/screens/inventory/MerchantScreen", "postButtonClick", "()", "merchantSelect", null);
        opt(mc + "gui/screens/inventory/AbstractSignEditScreen", "onDone", "()", "signDone", null);
        opt(mc + "gui/screens/inventory/BookEditScreen", "saveChanges", "()", "bookSave", null);
        opt(mc + "gui/screens/inventory/BookSignScreen", "saveChanges", "()", "bookSign", null);
        opt(mc + "player/LocalPlayer", "respawn", "()", "respawn", null);
        // the answer to the server resource pack prompt (PackConfirmScreen's callback; nothing else calls these)
        opt(mc + "resources/server/DownloadedPackSource", "allowServerPacks", "()", "packPromptAllow" + NOARGS, null);
        opt(mc + "resources/server/DownloadedPackSource", "rejectServerPacks", "()", "packPromptReject" + NOARGS, null);
        // level loading: the join waits for the renderer to compile the player's chunk section (26.2+)
        opt(mc + "multiplayer/LevelLoadTracker", "loadingPacketsReceived", "()", "loadingPacketsReceived" + NOARGS, null);
        opt(mc + "multiplayer/LevelLoadTracker", "lambda$getPlayerCompiledSectionCallback$*", "(", "playerSectionCompiled" + NOARGS, null);
    }

    static final ClassDesc HOOKS_CLASS = ClassDesc.of("golem.rec.Hooks");

    public static void premain(String args, Instrumentation inst) {
        Map<String, List<Hook>> byOwner = new HashMap<>();
        for (Hook h : HOOKS) byOwner.computeIfAbsent(h.owner, k -> new ArrayList<>()).add(h);
        inst.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> redefined, ProtectionDomain pd, byte[] bytes) {
                List<Hook> hooks = name == null ? null : byOwner.get(name);
                if (hooks == null) return null;
                try {
                    List<String> log = new ArrayList<>();
                    byte[] out = rewrite(bytes, hooks, loader, log);
                    System.err.println("[golem-rec] instrumented " + name + " " + log);
                    return out;
                } catch (Throwable t) {
                    System.err.println("[golem-rec] FAILED to instrument " + name + ": " + t);
                    t.printStackTrace();
                    Runtime.getRuntime().halt(97);
                    return null;
                }
            }
        });
        System.err.println("[golem-rec] agent installed, " + HOOKS.size() + " hooks");
    }

    static Hook match(List<Hook> hooks, MethodModel mm) {
        if (mm.flags().has(AccessFlag.BRIDGE) || mm.flags().has(AccessFlag.ABSTRACT)) return null;
        String n = mm.methodName().stringValue(), d = mm.methodType().stringValue();
        for (Hook h : hooks) if ((h.method.endsWith("*") ? n.startsWith(h.method.substring(0, h.method.length() - 1)) : h.method.equals(n)) && d.startsWith(h.descPrefix)) return h;
        return null;
    }

    static MethodTypeDesc hookDesc(MethodModel mm) {
        MethodTypeDesc t = mm.methodTypeSymbol();
        List<ClassDesc> params = new ArrayList<>();
        if (!mm.flags().has(AccessFlag.STATIC)) params.add(ClassDesc.ofDescriptor("Ljava/lang/Object;"));
        params.addAll(t.parameterList());
        return MethodTypeDesc.of(ClassDesc.ofDescriptor("V"), params);
    }

    static byte[] rewrite(byte[] bytes, List<Hook> hooks, ClassLoader loader, List<String> log) {
        ClassLoader cl = loader != null ? loader : ClassLoader.getSystemClassLoader();
        ClassFile cf = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(
                ClassHierarchyResolver.ofResourceParsing(cl).orElse(ClassHierarchyResolver.defaultResolver())));
        ClassModel cm = cf.parse(bytes);
        return cf.transformClass(cm, (clb, ce) -> {
            Hook h = ce instanceof MethodModel mm ? match(hooks, mm) : null;
            if (h == null) {
                clb.with(ce);
                return;
            }
            MethodModel mm = (MethodModel) ce;
            boolean isStatic = mm.flags().has(AccessFlag.STATIC);
            MethodTypeDesc target = mm.methodTypeSymbol();
            MethodTypeDesc desc = hookDesc(mm);
            log.add(h.method);
            clb.transformMethod(mm, (mb, me) -> {
                if (!(me instanceof CodeModel code)) {
                    mb.with(me);
                    return;
                }
                mb.transformCode(code, new CodeTransform() {
                    void call(CodeBuilder b, String name) {
                        if (name.endsWith(NOARGS)) { // for targets whose parameter types Hooks cannot name (private classes)
                            b.invokestatic(HOOKS_CLASS, name.substring(0, name.length() - NOARGS.length()), MethodTypeDesc.ofDescriptor("()V"));
                            return;
                        }
                        int slot = 0;
                        if (!isStatic) b.aload(slot++);
                        for (ClassDesc p : target.parameterList()) {
                            java.lang.classfile.TypeKind k = java.lang.classfile.TypeKind.from(p);
                            b.loadLocal(k, slot);
                            slot += k.slotSize();
                        }
                        b.invokestatic(HOOKS_CLASS, name, desc);
                    }

                    @Override
                    public void atStart(CodeBuilder b) {
                        if (h.entry != null) call(b, h.entry);
                    }

                    @Override
                    public void accept(CodeBuilder b, CodeElement e) {
                        if (h.exit != null && e instanceof ReturnInstruction) call(b, h.exit);
                        b.with(e);
                    }
                });
            });
        });
    }

    /** Offline check of the hook table against a client jar. */
    public static void main(String[] args) throws Exception {
        if (args.length != 2 || !args[0].equals("--check")) {
            System.err.println("usage: Agent --check <client.jar>");
            System.exit(2);
        }
        Map<String, String> hookMethods = new HashMap<>();
        try (var in = Agent.class.getResourceAsStream("/golem/rec/Hooks.class")) {
            for (MethodModel m : ClassFile.of().parse(in.readAllBytes()).methods())
                hookMethods.put(m.methodName().stringValue() + m.methodType().stringValue(), "");
        }
        int bad = 0, missingOptional = 0;
        try (ZipFile zip = new ZipFile(args[1])) {
            for (Hook h : HOOKS) {
                var entry = zip.getEntry(h.owner + ".class");
                String problem = null;
                if (entry == null) {
                    problem = "class missing";
                } else {
                    ClassModel cm = ClassFile.of().parse(zip.getInputStream(entry).readAllBytes());
                    List<MethodModel> found = new ArrayList<>();
                    for (MethodModel mm : cm.methods()) if (match(List.of(h), mm) == h) found.add(mm);
                    if (found.isEmpty()) problem = "method missing";
                    else if (found.size() > 1) problem = "ambiguous (" + found.size() + " matches)";
                    else {
                        String d = hookDesc(found.get(0)).descriptorString();
                        for (String n : new String[]{h.entry, h.exit}) {
                            String key = n == null ? null : n.endsWith(NOARGS) ? n + "V" : n + d;
                            if (n != null && !hookMethods.containsKey(key)) problem = "no Hooks." + key;
                        }
                    }
                }
                if (problem != null && !(h.optional && problem.equals("method missing"))) {
                    System.out.println((h.optional ? "optional " : "REQUIRED ") + h.owner + "." + h.method + h.descPrefix + ": " + problem);
                    if (h.optional) missingOptional++;
                    else bad++;
                } else if (problem != null) {
                    missingOptional++;
                }
            }
        }
        try (ZipFile zip = new ZipFile(args[1])) {
            for (String[] alt : new String[][]{{"mouseMove", "mouseMoveRel"}, {"windowFocus", "windowFocusSdl"}, {"setScreen", "setScreenMc"}}) {
                boolean any = false;
                for (Hook h : HOOKS) {
                    if (!java.util.Arrays.asList(alt).contains(h.entry)) continue;
                    var entry = zip.getEntry(h.owner + ".class");
                    if (entry == null) continue;
                    for (MethodModel mm : ClassFile.of().parse(zip.getInputStream(entry).readAllBytes()).methods()) any |= match(List.of(h), mm) == h;
                }
                if (!any) {
                    System.out.println("REQUIRED one of " + String.join(" / ", alt) + ": none present");
                    bad++;
                }
            }
        }
        System.out.println(args[1] + ": " + HOOKS.size() + " hooks, " + bad + " broken, " + missingOptional + " optional missing");
        System.exit(bad == 0 ? 0 : 1);
    }
}
