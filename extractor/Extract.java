// golem data extractor. Boots the real game's registries and dumps everything the client
// simulation needs into a compact binary (see README.md for the format).
//
// Plain Java, compiled by run.sh against the unpacked server bundle of the target version.
// Nothing in here is hand-typed game data: every value is read from the running game.

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import it.unimi.dsi.fastutil.doubles.DoubleList;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.PrintWriter;
import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassModel;
import java.lang.classfile.CodeElement;
import java.lang.classfile.MethodModel;
import java.lang.classfile.Opcode;
import java.lang.classfile.instruction.InvokeDynamicInstruction;
import java.lang.classfile.instruction.InvokeInstruction;
import java.lang.classfile.instruction.TypeCheckInstruction;
import java.lang.constant.ConstantDesc;
import java.lang.constant.DirectMethodHandleDesc;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationHandler;
import java.lang.reflect.Method;
import java.lang.reflect.Proxy;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collection;
import java.util.HashMap;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import net.minecraft.SharedConstants;
import net.minecraft.WorldVersion;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.HolderLookup;
import net.minecraft.core.Registry;
import net.minecraft.core.RegistryAccess;
import net.minecraft.core.component.DataComponentMap;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.component.TypedDataComponent;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.registries.Registries;
import net.minecraft.data.registries.VanillaRegistries;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.resources.Identifier;
import net.minecraft.server.Bootstrap;
import net.minecraft.server.packs.PackResources;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.repository.ServerPacksSource;
import net.minecraft.server.packs.resources.MultiPackResourceManager;
import net.minecraft.tags.TagKey;
import net.minecraft.tags.TagLoader;
import net.minecraft.util.Mth;
import net.minecraft.world.effect.MobEffect;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntityDimensions;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.AttributeSupplier;
import net.minecraft.world.entity.ai.attributes.DefaultAttributes;
import net.minecraft.world.entity.ai.attributes.RangedAttribute;
import net.minecraft.world.entity.item.FallingBlockEntity;
import net.minecraft.world.item.BlockItem;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.BlockGetter;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.SupportType;
import net.minecraft.world.level.block.state.BlockBehaviour;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BooleanProperty;
import net.minecraft.world.level.block.state.properties.EnumProperty;
import net.minecraft.world.level.block.state.properties.IntegerProperty;
import net.minecraft.world.level.block.state.properties.Property;
import net.minecraft.world.level.material.FlowingFluid;
import net.minecraft.world.level.material.Fluid;
import net.minecraft.world.level.material.FluidState;
import net.minecraft.world.level.material.Fluids;
import net.minecraft.world.level.material.PushReaction;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.phys.shapes.ArrayVoxelShape;
import net.minecraft.world.phys.shapes.CollisionContext;
import net.minecraft.world.phys.shapes.CubeVoxelShape;
import net.minecraft.world.phys.shapes.DiscreteVoxelShape;
import net.minecraft.world.phys.shapes.EntityCollisionContext;
import net.minecraft.world.phys.shapes.Shapes;
import net.minecraft.world.phys.shapes.SliceShape;
import net.minecraft.world.phys.shapes.VoxelShape;

@SuppressWarnings({"unchecked", "rawtypes", "deprecation"})
public final class Extract {
   static final int FORMAT_VERSION = 2;

   /** Block.getBounceRestitution() (26.2+); 0 where the property does not exist (26.1.x). */
   static float bounceRestitution(final Block b) {
      try {
         return (Float)Block.class.getMethod("getBounceRestitution").invoke(b);
      } catch (NoSuchMethodException e) {
         return 0.0F;
      } catch (ReflectiveOperationException e) {
         throw new RuntimeException(e);
      }
   }

   // ---- per-state flag bits (hot record). Keep in sync with golem/src/data/mod.rs ----
   static final int F_AIR = 1 << 0;
   static final int F_REPLACEABLE = 1 << 1;
   static final int F_BLOCKS_MOTION = 1 << 2;
   static final int F_SOLID = 1 << 3;
   static final int F_LIQUID = 1 << 4;
   static final int F_REQUIRES_TOOL = 1 << 5;
   static final int F_SUFFOCATING = 1 << 6;
   static final int F_VIEW_BLOCKING = 1 << 7;
   static final int F_REDSTONE_CONDUCTOR = 1 << 8;
   static final int F_CAN_OCCLUDE = 1 << 9;
   static final int F_SOLID_RENDER = 1 << 10;
   static final int F_HAS_BLOCK_ENTITY = 1 << 11;
   static final int F_COLLISION_FULL_BLOCK = 1 << 12;
   static final int F_LARGE_COLLISION = 1 << 13;
   static final int F_COLLISION_CTX = 1 << 14;
   static final int F_COLLISION_LEVEL = 1 << 15;
   static final int F_COLLISION_POS = 1 << 16;
   static final int F_OUTLINE_CTX = 1 << 17;
   static final int F_OUTLINE_LEVEL = 1 << 18;
   static final int F_OUTLINE_POS = 1 << 19;
   static final int F_HAS_OFFSET = 1 << 20;
   static final int F_DYNAMIC_SHAPE = 1 << 21;
   static final int F_USE_SHAPE_FOR_LIGHT_OCCLUSION = 1 << 22;
   static final int F_PROPAGATES_SKYLIGHT = 1 << 23;
   static final int F_IGNITED_BY_LAVA = 1 << 24;
   static final int F_RANDOMLY_TICKING = 1 << 25;
   static final int F_SIGNAL_SOURCE = 1 << 26;
   static final int F_HAS_COLLISION = 1 << 27;
   static final int F_EMPTY_FLUID = 1 << 28;

   // dependence bits
   static final int D_CTX = 1, D_LEVEL = 2, D_POS = 4;

   // ---------------------------------------------------------------- output helpers
   static final class Out {
      final ByteArrayOutputStream b = new ByteArrayOutputStream();

      void u8(int v) {
         if (v < 0 || v > 0xFF) throw new IllegalStateException("u8 overflow " + v);
         b.write(v);
      }

      void u16(int v) {
         if (v < 0 || v > 0xFFFF) throw new IllegalStateException("u16 overflow " + v);
         b.write(v);
         b.write(v >>> 8);
      }

      void u32(int v) {
         b.write(v);
         b.write(v >>> 8);
         b.write(v >>> 16);
         b.write(v >>> 24);
      }

      void u64(long v) {
         u32((int)v);
         u32((int)(v >>> 32));
      }

      void f32(float v) {
         u32(Float.floatToRawIntBits(v));
      }

      void f64(double v) {
         u64(Double.doubleToRawLongBits(v));
      }

      void bytes(byte[] v) {
         b.write(v, 0, v.length);
      }

      int size() {
         return b.size();
      }

      byte[] toByteArray() {
         return b.toByteArray();
      }
   }

   static final Map<String, Integer> STR_IDS = new HashMap<>();
   static final List<String> STRS = new ArrayList<>();

   static int S(String s) {
      if (s == null) throw new IllegalStateException("null string");
      Integer id = STR_IDS.get(s);
      if (id == null) {
         id = STRS.size();
         STRS.add(s);
         STR_IDS.put(s, id);
      }
      return id;
   }

   // class table: simple name + parent
   static final Map<Class<?>, Integer> CLASS_IDS = new HashMap<>();
   static final List<int[]> CLASSES = new ArrayList<>(); // {nameStr, parent}

   static int classId(Class<?> c) {
      while (c != null && (c.isAnonymousClass() || c.getSimpleName().isEmpty())) c = c.getSuperclass();
      if (c == null || c == Object.class) return -1;
      Integer id = CLASS_IDS.get(c);
      if (id != null) return id;
      int parent = classId(c.getSuperclass());
      id = CLASSES.size();
      CLASSES.add(new int[]{S(c.getSimpleName()), parent});
      CLASS_IDS.put(c, id);
      return id;
   }

   static final LinkedHashMap<String, byte[]> SECTIONS = new LinkedHashMap<>();
   static PrintWriter LOG;

   static void log(String s) {
      LOG.println(s);
   }

   static <T> int idOf(Registry<T> reg, T value) {
      int id = reg.getId(value);
      if (id < 0) throw new IllegalStateException("unregistered value " + value + " in " + reg.key());
      return id;
   }

   // ---------------------------------------------------------------- shapes
   static final Field VOXEL_SHAPE_FIELD;
   static final Field OFFSET_FUNCTION_FIELD;
   static final Field HAS_COLLISION_FIELD;
   static final Method MAX_H_OFFSET, MAX_V_OFFSET;

   static {
      try {
         VOXEL_SHAPE_FIELD = VoxelShape.class.getDeclaredField("shape");
         VOXEL_SHAPE_FIELD.setAccessible(true);
         OFFSET_FUNCTION_FIELD = BlockBehaviour.BlockStateBase.class.getDeclaredField("offsetFunction");
         OFFSET_FUNCTION_FIELD.setAccessible(true);
         HAS_COLLISION_FIELD = BlockBehaviour.class.getDeclaredField("hasCollision");
         HAS_COLLISION_FIELD.setAccessible(true);
         MAX_H_OFFSET = BlockBehaviour.class.getDeclaredMethod("getMaxHorizontalOffset");
         MAX_H_OFFSET.setAccessible(true);
         MAX_V_OFFSET = BlockBehaviour.class.getDeclaredMethod("getMaxVerticalOffset");
         MAX_V_OFFSET.setAccessible(true);
      } catch (ReflectiveOperationException e) {
         throw new ExceptionInInitializerError(e);
      }
   }

   static final Map<ByteBuffer, Integer> SHAPE_IDS = new HashMap<>();
   static final Out SHAPE_OUT = new Out();
   static int shapeCount = 0;
   static final Map<VoxelShape, Integer> SHAPE_IDENTITY_CACHE = new java.util.IdentityHashMap<>();

   static final int SHAPE_KIND_ARRAY = 0, SHAPE_KIND_CUBE = 1, SHAPE_KIND_SLICE = 2;
   static final int SHAPE_F_BLOCK_INSTANCE = 1, SHAPE_F_EMPTY_INSTANCE = 2;

   /** Structural serialisation of a shape; identical bytes == identical behaviour. */
   static byte[] shapeBytes(VoxelShape shape) {
      try {
         Out o = new Out();
         int kind;
         if (shape instanceof CubeVoxelShape) kind = SHAPE_KIND_CUBE;
         else if (shape instanceof ArrayVoxelShape) kind = SHAPE_KIND_ARRAY;
         else if (shape instanceof SliceShape) kind = SHAPE_KIND_SLICE;
         else throw new IllegalStateException("unknown VoxelShape class " + shape.getClass());
         int flags = (shape == Shapes.block() ? SHAPE_F_BLOCK_INSTANCE : 0) | (shape == Shapes.empty() ? SHAPE_F_EMPTY_INSTANCE : 0);
         DiscreteVoxelShape d = (DiscreteVoxelShape)VOXEL_SHAPE_FIELD.get(shape);
         int nx = d.getXSize(), ny = d.getYSize(), nz = d.getZSize();
         DoubleList xs = shape.getCoords(Direction.Axis.X), ys = shape.getCoords(Direction.Axis.Y), zs = shape.getCoords(Direction.Axis.Z);
         if (xs.size() != nx + 1 || ys.size() != ny + 1 || zs.size() != nz + 1) {
            throw new IllegalStateException("coord list size mismatch for " + shape);
         }
         List<AABB> boxes = shape.toAabbs();
         o.u8(kind);
         o.u8(flags);
         o.u16(0);
         o.u32(nx);
         o.u32(ny);
         o.u32(nz);
         o.u32(boxes.size());
         for (int i = 0; i <= nx; i++) o.f64(xs.getDouble(i));
         for (int i = 0; i <= ny; i++) o.f64(ys.getDouble(i));
         for (int i = 0; i <= nz; i++) o.f64(zs.getDouble(i));
         for (AABB bb : boxes) {
            o.f64(bb.minX);
            o.f64(bb.minY);
            o.f64(bb.minZ);
            o.f64(bb.maxX);
            o.f64(bb.maxY);
            o.f64(bb.maxZ);
         }
         byte[] bits = new byte[(nx * ny * nz + 7) / 8];
         for (int x = 0; x < nx; x++) {
            for (int y = 0; y < ny; y++) {
               for (int z = 0; z < nz; z++) {
                  if (d.isFull(x, y, z)) {
                     int idx = (x * ny + y) * nz + z;
                     bits[idx >> 3] |= (byte)(1 << (idx & 7));
                  }
               }
            }
         }
         o.bytes(bits);
         return o.toByteArray();
      } catch (IllegalAccessException e) {
         throw new IllegalStateException(e);
      }
   }

   static int shapeId(VoxelShape shape) {
      Integer cached = SHAPE_IDENTITY_CACHE.get(shape);
      if (cached != null) return cached;
      byte[] bytes = shapeBytes(shape);
      ByteBuffer key = ByteBuffer.wrap(bytes);
      Integer id = SHAPE_IDS.get(key);
      if (id == null) {
         id = shapeCount++;
         if (id > 0xFFFF) throw new IllegalStateException("more than 65536 distinct shapes");
         SHAPE_IDS.put(key, id);
         SHAPE_OUT.bytes(bytes);
      }
      SHAPE_IDENTITY_CACHE.put(shape, id);
      return id;
   }

   static ByteBuffer shapeKey(VoxelShape shape) {
      return ByteBuffer.wrap(shapeBytes(shape));
   }

   /** Geometry-only comparison (ignores class / instance identity). */
   static boolean sameGeometry(VoxelShape a, VoxelShape b) {
      byte[] x = shapeBytes(a), y = shapeBytes(b);
      return Arrays.equals(x, 4, x.length, y, 4, y.length);
   }

   // ---------------------------------------------------------------- dynamic shape probing
   static final class ProbeError extends Error {
      ProbeError(String m) {
         super(m);
      }
   }

   static final boolean[] LEVEL_ACCESSED = new boolean[1];
   static final BlockGetter RECORDING_LEVEL = (BlockGetter)Proxy.newProxyInstance(
      Extract.class.getClassLoader(), new Class<?>[]{BlockGetter.class}, (proxy, m, args) -> {
         if (m.getDeclaringClass() == Object.class) {
            return switch (m.getName()) {
               case "hashCode" -> 1;
               case "equals" -> proxy == args[0];
               default -> "RecordingLevel";
            };
         }
         LEVEL_ACCESSED[0] = true;
         if (m.isDefault()) return InvocationHandler.invokeDefault(proxy, m, args);
         return switch (m.getName()) {
            case "getBlockEntity" -> null;
            case "getBlockState" -> Blocks.AIR.defaultBlockState();
            case "getFluidState" -> Fluids.EMPTY.defaultFluidState();
            case "getHeight" -> 384;
            case "getMinY" -> -64;
            default -> throw new ProbeError("recording level: unhandled BlockGetter method " + m);
         };
      }
   );

   static final class ProbeCtx extends EntityCollisionContext {
      final boolean above, holding, standOnFluid;

      ProbeCtx(boolean descending, boolean placement, boolean alwaysFluid, Entity entity, boolean above, boolean holding, boolean standOnFluid) {
         super(descending, placement, above ? Double.MAX_VALUE : -Double.MAX_VALUE, ItemStack.EMPTY, alwaysFluid, entity);
         this.above = above;
         this.holding = holding;
         this.standOnFluid = standOnFluid;
      }

      @Override
      public boolean isAbove(VoxelShape shape, BlockPos pos, boolean defaultValue) {
         return this.above;
      }

      @Override
      public boolean isHoldingItem(Item item) {
         return this.holding;
      }

      @Override
      public boolean canStandOnFluid(FluidState above, FluidState fluid) {
         return this.standOnFluid;
      }
   }

   static final List<CollisionContext> PROBE_CONTEXTS = new ArrayList<>();
   static final BlockPos[] PROBE_POSITIONS = {
      new BlockPos(1, 0, 0), new BlockPos(0, 0, 1), new BlockPos(0, 1, 0), new BlockPos(3, 7, -5), new BlockPos(123, -40, 456), new BlockPos(-17, 200, 9)
   };

   static void initProbeContexts() throws Exception {
      Field uf = sun.misc.Unsafe.class.getDeclaredField("theUnsafe");
      uf.setAccessible(true);
      sun.misc.Unsafe unsafe = (sun.misc.Unsafe)uf.get(null);
      // Constructor-less entities: enough for instanceof / field reads, anything deeper throws
      // (and a throwing probe is itself recorded as context dependence).
      FallingBlockEntity falling = (FallingBlockEntity)unsafe.allocateInstance(FallingBlockEntity.class);
      FallingBlockEntity fallingFast = (FallingBlockEntity)unsafe.allocateInstance(FallingBlockEntity.class);
      fallingFast.fallDistance = 3.0F;
      Entity living = (Entity)unsafe.allocateInstance(net.minecraft.world.entity.decoration.ArmorStand.class);
      Entity[] entities = {null, falling, fallingFast, living};
      PROBE_CONTEXTS.add(CollisionContext.emptyWithFluidCollisions());
      for (Entity e : entities) {
         for (int m = 0; m < 64; m++) {
            PROBE_CONTEXTS.add(new ProbeCtx((m & 1) != 0, (m & 2) != 0, (m & 4) != 0, e, (m & 8) != 0, (m & 16) != 0, (m & 32) != 0));
         }
      }
   }

   interface ShapeFn {
      VoxelShape get(BlockState state, BlockGetter level, BlockPos pos, CollisionContext ctx);
   }

   static final String[] SHAPE_FN_NAMES = {"getCollisionShape", "getShape", "getVisualShape", "getBlockSupportShape", "getInteractionShape"};
   static final boolean[] SHAPE_FN_HAS_CTX = {true, true, true, false, false};
   static final ShapeFn[] SHAPE_FNS = {
      (s, l, p, c) -> s.getCollisionShape(l, p, c),
      (s, l, p, c) -> s.getShape(l, p, c),
      (s, l, p, c) -> s.getVisualShape(l, p, c),
      (s, l, p, c) -> s.getBlockSupportShape(l, p),
      (s, l, p, c) -> s.getInteractionShape(l, p),
   };

   /** Empirically probes whether fn's result for state depends on context / level / position. */
   static int probe(BlockState state, int fnIdx, VoxelShape base, Object offsetFn) throws Exception {
      ShapeFn fn = SHAPE_FNS[fnIdx];
      int bits = 0;
      ByteBuffer baseKey = shapeKey(base);
      LEVEL_ACCESSED[0] = false;
      // level: same call through the recording level
      VoxelShape viaRecording = fn.get(state, RECORDING_LEVEL, BlockPos.ZERO, CollisionContext.empty());
      if (!shapeKey(viaRecording).equals(baseKey)) bits |= D_LEVEL;
      if (SHAPE_FN_HAS_CTX[fnIdx]) {
         for (CollisionContext ctx : PROBE_CONTEXTS) {
            try {
               VoxelShape s = fn.get(state, RECORDING_LEVEL, BlockPos.ZERO, ctx);
               if (s != base && !shapeKey(s).equals(baseKey)) bits |= D_CTX;
            } catch (RuntimeException e) {
               if (isTagsNotBound(e)) throw e;
               bits |= D_CTX;
            }
         }
      }
      if (LEVEL_ACCESSED[0]) bits |= D_LEVEL;
      // position: with the real offset function back in place
      OFFSET_FUNCTION_FIELD.set(state, offsetFn);
      try {
         BlockPos[] all = new BlockPos[PROBE_POSITIONS.length + 1];
         all[0] = BlockPos.ZERO;
         System.arraycopy(PROBE_POSITIONS, 0, all, 1, PROBE_POSITIONS.length);
         for (BlockPos pos : all) {
            VoxelShape s = fn.get(state, EmptyBlockGetter.INSTANCE, pos, CollisionContext.empty());
            if (s != base && !shapeKey(s).equals(baseKey)) bits |= D_POS;
            if (offsetFn != null) {
               // The Rust side reconstructs offset shapes as base.move(offset): prove that is right.
               Vec3 off = state.getOffset(pos);
               VoxelShape expect = base.move(off.x, off.y, off.z);
               if (!sameGeometry(s, expect)) {
                  // only acceptable if the function ignores the offset entirely
                  if (!sameGeometry(s, base)) {
                     throw new IllegalStateException(
                        "offset block " + state + " " + SHAPE_FN_NAMES[fnIdx] + " at " + pos + " is neither base nor base.move(offset)"
                     );
                  }
               }
            }
         }
      } finally {
         OFFSET_FUNCTION_FIELD.set(state, null);
      }
      return bits;
   }

   // ---------------------------------------------------------------- static (bytecode) analysis
   static final class Analyzer {
      static final String BS = "Lnet/minecraft/world/level/block/state/BlockState;";
      static final String BG = "Lnet/minecraft/world/level/BlockGetter;";
      static final String BP = "Lnet/minecraft/core/BlockPos;";
      static final String CC = "Lnet/minecraft/world/phys/shapes/CollisionContext;";
      static final String VS = "Lnet/minecraft/world/phys/shapes/VoxelShape;";
      static final Set<String> SHAPE_METHODS = Set.of(SHAPE_FN_NAMES);
      static final String BLOCK_BEHAVIOUR = "net/minecraft/world/level/block/state/BlockBehaviour";

      final Map<String, Optional<ClassModel>> models = new HashMap<>();
      final Map<String, Optional<Class<?>>> classes = new HashMap<>();
      final Map<String, Integer> memo = new HashMap<>();
      final Set<String> inProgress = new HashSet<>();

      ClassModel model(String internal) {
         return this.models.computeIfAbsent(internal, n -> {
            if (!n.startsWith("net/minecraft/")) return Optional.empty();
            try (InputStream in = Extract.class.getClassLoader().getResourceAsStream(n + ".class")) {
               if (in == null) throw new IllegalStateException("class bytes not found: " + n);
               return Optional.of(ClassFile.of().parse(in.readAllBytes()));
            } catch (java.io.IOException e) {
               throw new IllegalStateException(e);
            }
         }).orElse(null);
      }

      Class<?> cls(String internal) {
         return this.classes.computeIfAbsent(internal, n -> {
            if (n.startsWith("[")) return Optional.empty();
            try {
               return Optional.of(Class.forName(n.replace('/', '.'), false, Extract.class.getClassLoader()));
            } catch (ClassNotFoundException e) {
               return Optional.empty();
            }
         }).orElse(null);
      }

      /** Finds the class declaring (name, desc) with code, walking up from owner. Returns "owner name desc" or null. */
      String[] resolve(String owner, String name, String desc) {
         String c = owner;
         while (c != null) {
            ClassModel cm = this.model(c);
            if (cm == null) return null;
            for (MethodModel mm : cm.methods()) {
               if (mm.methodName().equalsString(name) && mm.methodType().equalsString(desc)) {
                  return mm.code().isPresent() ? new String[]{c, name, desc} : null;
               }
            }
            c = cm.superclass().map(e -> e.asInternalName()).orElse(null);
         }
         return null;
      }

      MethodModel find(String[] m) {
         for (MethodModel mm : this.model(m[0]).methods()) {
            if (mm.methodName().equalsString(m[1]) && mm.methodType().equalsString(m[2])) return mm;
         }
         throw new IllegalStateException();
      }

      /** Dependence bits of a block-level shape method, dispatched on the block's runtime class. */
      int entry(Block block, boolean hasCollision, String fnName) {
         String runtime = block.getClass().getName().replace('.', '/');
         String desc = switch (fnName) {
            case "getCollisionShape", "getShape", "getVisualShape" -> "(" + BS + BG + BP + CC + ")" + VS;
            default -> "(" + BS + BG + BP + ")" + VS;
         };
         String[] target = this.resolve(runtime, fnName, desc);
         if (target == null) throw new IllegalStateException("cannot resolve " + fnName + " on " + runtime);
         return this.analyze(runtime, hasCollision, target);
      }

      int analyze(String runtime, boolean hasCollision, String[] target) {
         // BlockBehaviour.getCollisionShape is `hasCollision ? state.getShape(level, pos) : Shapes.empty()`:
         // for a no-collision block it is a constant, whatever getShape does.
         if (!hasCollision && target[0].equals(BLOCK_BEHAVIOUR) && target[1].equals("getCollisionShape")) return 0;
         // BlockBehaviour.getBlockSupportShape is `this.getCollisionShape(state, level, pos, CollisionContext.empty())`:
         // the context is a constant there.
         if (target[0].equals(BLOCK_BEHAVIOUR) && target[1].equals("getBlockSupportShape")) {
            String[] t = this.resolve(runtime, "getCollisionShape", "(" + BS + BG + BP + CC + ")" + VS);
            return this.analyze(runtime, hasCollision, t) & ~D_CTX;
         }
         String key = runtime + "|" + hasCollision + "|" + target[0] + "|" + target[1] + "|" + target[2];
         Integer done = this.memo.get(key);
         if (done != null) return done;
         if (!this.inProgress.add(key)) return 0;
         int bits = 0;
         Class<?> runtimeClass = this.cls(runtime);
         MethodModel mm = this.find(target);
         for (CodeElement el : mm.code().get()) {
            switch (el) {
               case InvokeInstruction inv -> {
                  String o = inv.owner().asInternalName(), n = inv.name().stringValue(), d = inv.type().stringValue();
                  boolean isStatic = inv.opcode() == Opcode.INVOKESTATIC;
                  Class<?> oc = this.cls(o);
                  if (oc == null) break;
                  if (CollisionContext.class.isAssignableFrom(oc)) {
                     if (!isStatic) bits |= D_CTX;
                  } else if (Entity.class.isAssignableFrom(oc)) {
                     bits |= D_CTX;
                  } else if (BlockGetter.class.isAssignableFrom(oc)) {
                     if (!isStatic) bits |= D_LEVEL;
                  } else if (BlockBehaviour.BlockStateBase.class.isAssignableFrom(oc)) {
                     if (n.equals("getOffset") || n.equals("getSeed")) {
                        bits |= D_POS;
                     } else if (SHAPE_METHODS.contains(n)) {
                        String full = "(" + BS + d.substring(1);
                        String[] t = this.resolve(runtime, n, full);
                        if (t != null) {
                           bits |= this.analyze(runtime, hasCollision, t);
                        } else {
                           // (level, pos) overload: forwards with CollisionContext.empty()
                           t = this.resolve(runtime, n, "(" + BS + BG + BP + CC + ")" + VS);
                           if (t == null) throw new IllegalStateException("cannot dispatch state." + n + d);
                           bits |= this.analyze(runtime, hasCollision, t) & ~D_CTX;
                        }
                     }
                  } else if (net.minecraft.core.Vec3i.class.isAssignableFrom(oc)) {
                     if (n.equals("getX") || n.equals("getY") || n.equals("getZ") || n.equals("asLong") || n.equals("hashCode")) bits |= D_POS;
                  } else if (oc == Mth.class) {
                     if (n.equals("getSeed")) bits |= D_POS;
                  } else if (BlockBehaviour.class.isAssignableFrom(oc)) {
                     String from = inv.opcode() == Opcode.INVOKESPECIAL || isStatic || !oc.isAssignableFrom(runtimeClass) ? o : runtime;
                     String[] t = this.resolve(from, n, d);
                     if (t != null) bits |= this.analyze(runtime, hasCollision, t);
                  }
               }
               case InvokeDynamicInstruction indy -> {
                  for (ConstantDesc arg : indy.bootstrapArgs()) {
                     if (arg instanceof DirectMethodHandleDesc mh) {
                        String o = mh.owner().descriptorString();
                        o = o.substring(1, o.length() - 1);
                        Class<?> oc = this.cls(o);
                        if (oc != null && BlockBehaviour.class.isAssignableFrom(oc)) {
                           String[] t = this.resolve(o, mh.methodName(), mh.lookupDescriptor());
                           if (t != null) bits |= this.analyze(runtime, hasCollision, t);
                        }
                     }
                  }
               }
               case TypeCheckInstruction tc -> {
                  Class<?> c = this.cls(tc.type().asInternalName());
                  if (c != null && (CollisionContext.class.isAssignableFrom(c) || Entity.class.isAssignableFrom(c))) bits |= D_CTX;
               }
               default -> {
               }
            }
         }
         this.inProgress.remove(key);
         this.memo.put(key, bits);
         return bits;
      }
   }

   // ---------------------------------------------------------------- version shims and tag-driven predicates
   static final int CAP_BLOCKS_MOTION = 1, CAP_VIEW_BLOCKING_NEAR_PLANE = 2;
   /** BlockStateBase.blocksMotion(): exists up to 26.2, removed in 26.3. */
   static final Method BLOCKS_MOTION;
   /** isViewBlocking(level, pos) up to 26.2; isViewBlocking(level, pos, AABB nearPlaneBox) from 26.3. */
   static final Method IS_VIEW_BLOCKING;
   static final Field HOLDER_TAGS;
   static final List<TagKey<Block>> BLOCK_TAG_UNIVERSE = new ArrayList<>();
   static final Map<Block, Set<TagKey<Block>>> VANILLA_BLOCK_TAGS = new HashMap<>();

   static {
      Method bm = null, vb = null;
      for (Method m : BlockBehaviour.BlockStateBase.class.getMethods()) {
         if (m.getName().equals("blocksMotion") && m.getParameterCount() == 0) bm = m;
         if (m.getName().equals("isViewBlocking")) {
            if (vb != null) throw new ExceptionInInitializerError("ambiguous isViewBlocking");
            vb = m;
         }
      }
      if (vb == null || vb.getParameterCount() < 2 || vb.getParameterCount() > 3) throw new ExceptionInInitializerError("unknown isViewBlocking signature");
      BLOCKS_MOTION = bm;
      IS_VIEW_BLOCKING = vb;
      try {
         HOLDER_TAGS = Holder.Reference.class.getDeclaredField("tags");
         HOLDER_TAGS.setAccessible(true);
      } catch (ReflectiveOperationException e) {
         throw new ExceptionInInitializerError(e);
      }
   }

   static boolean isTagsNotBound(Throwable e) {
      return e instanceof IllegalStateException && "Tags not bound".equals(e.getMessage());
   }

   static boolean isViewBlocking(BlockState state) throws Exception {
      try {
         // On 26.3 the predicate takes the camera's near-plane box; we evaluate it for a box covering the whole block.
         return IS_VIEW_BLOCKING.getParameterCount() == 2
            ? (Boolean)IS_VIEW_BLOCKING.invoke(state, EmptyBlockGetter.INSTANCE, BlockPos.ZERO)
            : (Boolean)IS_VIEW_BLOCKING.invoke(state, EmptyBlockGetter.INSTANCE, BlockPos.ZERO, new AABB(0.0, 0.0, 0.0, 1.0, 1.0, 1.0));
      } catch (java.lang.reflect.InvocationTargetException e) {
         if (e.getCause() instanceof RuntimeException re) throw re;
         throw e;
      }
   }

   static HolderLookup.Provider vanillaLookup() {
      for (String name : new String[]{"createLookup", "createWorldLookup"}) {
         try {
            return (HolderLookup.Provider)VanillaRegistries.class.getMethod(name).invoke(null);
         } catch (NoSuchMethodException e) {
            // next spelling
         } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
         }
      }
      throw new IllegalStateException("VanillaRegistries has no lookup factory");
   }

   /**
    * The vanilla datapack as the server opens it. Up to 26.2 VanillaPackResources is itself a PackResources;
    * from 26.3 it is a holder of resource layers (the server loads `resourceLayers`).
    */
   static List<PackResources> vanillaPacks() {
      Object pack = ServerPacksSource.createVanillaPackSource();
      if (pack instanceof PackResources pr) return List.of(pr);
      try {
         Field f = pack.getClass().getDeclaredField("resourceLayers");
         f.setAccessible(true);
         List<PackResources> layers = (List<PackResources>)f.get(pack);
         if (layers.isEmpty()) throw new IllegalStateException("vanilla pack has no layers");
         return layers;
      } catch (ReflectiveOperationException e) {
         throw new IllegalStateException(e);
      }
   }

   /**
    * Registry freeze binds every holder to an empty tag set, which would make tag lookups silently answer
    * "false". Unbind them so that any code path consulting a tag throws "Tags not bound" and cannot go unnoticed.
    */
   static void unbindAllTags() throws Exception {
      int n = 0;
      for (Registry<?> reg : (Registry<Registry<?>>)BuiltInRegistries.REGISTRY) {
         for (Holder.Reference<?> h : (Iterable<Holder.Reference<?>>)(Iterable)reg.listElements()::iterator) {
            HOLDER_TAGS.set(h, null);
            n++;
         }
      }
      if (n == 0 || !isTagsNotBoundThrown()) throw new IllegalStateException("could not unbind tags");
   }

   static boolean isTagsNotBoundThrown() {
      try {
         Blocks.STONE.builtInRegistryHolder().is(BLOCK_TAG_UNIVERSE.get(0));
         return false;
      } catch (IllegalStateException e) {
         return isTagsNotBound(e);
      }
   }

   interface StatePred {
      boolean test(BlockState state) throws Exception;
   }

   /**
    * Evaluates a state predicate. Block tags are deliberately left unbound, so a predicate that consults a tag
    * throws; in that case we find exactly which tags matter (each vanilla block tag alone vs. none), prove the
    * predicate is "true iff the block is in one of them", record the rule and return the value under vanilla tags.
    */
   static boolean tagAware(Block block, BlockState state, StatePred pred, int bit, TreeMap<String, Integer> rule) throws Exception {
      try {
         return pred.test(state);
      } catch (IllegalStateException e) {
         if (!isTagsNotBound(e)) throw e;
      }
      Holder.Reference<Block> holder = block.builtInRegistryHolder();
      try {
         HOLDER_TAGS.set(holder, Set.of());
         boolean none = pred.test(state);
         List<TagKey<Block>> relevant = new ArrayList<>();
         for (TagKey<Block> tag : BLOCK_TAG_UNIVERSE) {
            HOLDER_TAGS.set(holder, Set.of(tag));
            if (pred.test(state) != none) relevant.add(tag);
         }
         if (none && !relevant.isEmpty()) throw new IllegalStateException("tag turns a predicate off for " + state + ": " + relevant);
         Set<TagKey<Block>> vanilla = VANILLA_BLOCK_TAGS.getOrDefault(block, Set.of());
         HOLDER_TAGS.set(holder, Set.copyOf(BLOCK_TAG_UNIVERSE));
         boolean all = pred.test(state);
         HOLDER_TAGS.set(holder, vanilla);
         boolean van = pred.test(state);
         boolean expectVan = none;
         for (TagKey<Block> tag : relevant) expectVan |= vanilla.contains(tag);
         if (all != (none || !relevant.isEmpty()) || van != expectVan) {
            throw new IllegalStateException("predicate on " + state + " is not a simple OR over tags " + relevant);
         }
         for (TagKey<Block> tag : relevant) rule.merge(tag.location().toString(), bit, (a, b) -> a | b);
         return van;
      } finally {
         HOLDER_TAGS.set(holder, null);
      }
   }

   // ---------------------------------------------------------------- sections
   static void meta(String expectVersion) throws Exception {
      String raw;
      try (InputStream in = SharedConstants.class.getResourceAsStream("/version.json")) {
         if (in == null) throw new IllegalStateException("version.json not on classpath");
         raw = new String(in.readAllBytes(), StandardCharsets.UTF_8);
      }
      JsonObject json = JsonParser.parseString(raw).getAsJsonObject();
      WorldVersion v = SharedConstants.getCurrentVersion();
      if (!v.id().equals(json.get("id").getAsString())
         || v.protocolVersion() != json.get("protocol_version").getAsInt()
         || v.dataVersion().version() != json.get("world_version").getAsInt()) {
         throw new IllegalStateException("version.json disagrees with SharedConstants");
      }
      if (!v.id().equals(expectVersion)) throw new IllegalStateException("expected version " + expectVersion + " but jar is " + v.id());
      Out o = new Out();
      o.u32(S(v.id()));
      o.u32(S(v.name()));
      o.u32(v.protocolVersion());
      o.u32(v.dataVersion().version());
      o.u32(S(v.dataVersion().series()));
      o.u32(S(raw));
      o.u32((BLOCKS_MOTION != null ? CAP_BLOCKS_MOTION : 0) | (IS_VIEW_BLOCKING.getParameterCount() == 3 ? CAP_VIEW_BLOCKING_NEAR_PLANE : 0));
      SECTIONS.put("META", o.toByteArray());
      log("version " + v.id() + " name=" + v.name() + " protocol=" + v.protocolVersion() + " world=" + v.dataVersion().version());
   }

   static void registries() {
      Out o = new Out();
      Registry<Registry<?>> root = (Registry<Registry<?>>)BuiltInRegistries.REGISTRY;
      o.u32(root.size());
      for (int r = 0; r < root.size(); r++) {
         Registry reg = root.byId(r);
         if (reg == null || root.getId(reg) != r) throw new IllegalStateException("registry ids not dense at " + r);
         o.u32(S(reg.key().identifier().toString()));
         o.u32(reg.size());
         for (int i = 0; i < reg.size(); i++) {
            Object v = reg.byId(i);
            if (v == null || reg.getId(v) != i) throw new IllegalStateException("ids not dense in " + reg.key() + " at " + i);
            Identifier key = reg.getKey(v);
            if (key == null) throw new IllegalStateException("no key in " + reg.key() + " at " + i);
            o.u32(S(key.toString()));
         }
         log("registry " + reg.key().identifier() + " " + reg.size());
      }
      SECTIONS.put("REGS", o.toByteArray());
   }

   static void enums() {
      Out o = new Out();
      Object[][] tables = {
         PushReaction.values(),
         net.minecraft.world.effect.MobEffectCategory.values(),
         Attribute.Sentiment.values(),
         AttributeModifier.Operation.values(),
         SupportType.values(),
         Direction.values(),
         net.minecraft.world.entity.MobCategory.values(),
      };
      String[] names = {"push_reaction", "mob_effect_category", "attribute_sentiment", "attribute_operation", "support_type", "direction", "mob_category"};
      o.u32(tables.length);
      for (int t = 0; t < tables.length; t++) {
         o.u32(S(names[t]));
         o.u32(tables[t].length);
         for (Object e : tables[t]) {
            if (((Enum<?>)e).ordinal() > 0xFF) throw new IllegalStateException();
            o.u32(S(((Enum<?>)e).name()));
         }
      }
      for (AttributeModifier.Operation op : AttributeModifier.Operation.values()) {
         if (op.id() != op.ordinal()) throw new IllegalStateException("attribute operation id != ordinal");
      }
      SECTIONS.put("ENUM", o.toByteArray());
   }

   static void blocks() throws Exception {
      Registry<Block> reg = BuiltInRegistries.BLOCK;
      int nStates = Block.BLOCK_STATE_REGISTRY.size();
      Out blk = new Out(), hot = new Out(), cold = new Out(), pv = new Out();
      LinkedHashMap<TreeMap<String, Integer>, Integer> tagRules = new LinkedHashMap<>();
      tagRules.put(new TreeMap<>(), 0);
      Analyzer analyzer = new Analyzer();
      TreeMap<String, TreeSet<String>> flagged = new TreeMap<>();
      TreeSet<String> staticOnly = new TreeSet<>();

      if (shapeId(Shapes.empty()) != 0 || shapeId(Shapes.block()) != 1) throw new IllegalStateException("shape ids 0/1 not empty/block");

      blk.u32(reg.size());
      hot.u32(nStates);
      cold.u32(nStates);
      int nextState = 0;
      for (int b = 0; b < reg.size(); b++) {
         Block block = reg.byId(b);
         String blockName = reg.getKey(block).toString();
         List<BlockState> states = block.getStateDefinition().getPossibleStates();
         int first = Block.BLOCK_STATE_REGISTRY.getId(states.get(0));
         if (first != nextState) throw new IllegalStateException("block states not contiguous at " + blockName);
         for (int i = 0; i < states.size(); i++) {
            if (Block.BLOCK_STATE_REGISTRY.getId(states.get(i)) != first + i || Block.BLOCK_STATE_REGISTRY.byId(first + i) != states.get(i)) {
               throw new IllegalStateException("state id order mismatch in " + blockName);
            }
         }
         nextState += states.size();
         boolean hasCollision = HAS_COLLISION_FIELD.getBoolean(block);
         Item item = block.asItem();
         List<Property<?>> props = new ArrayList<>(block.getStateDefinition().getProperties());

         // offset type, derived from the real offset function
         BlockState def = block.defaultBlockState();
         int offsetType = 0;
         if (def.hasOffsetFunction()) {
            offsetType = 1;
            for (int x = -8; x <= 8 && offsetType == 1; x++) {
               for (int z = -8; z <= 8; z++) {
                  Vec3 off = def.getOffset(new BlockPos(x * 7, 5, z * 13));
                  if (off.y != 0.0) {
                     offsetType = 2;
                     break;
                  }
               }
            }
         }
         for (BlockState s : states) {
            if (s.hasOffsetFunction() != def.hasOffsetFunction()) throw new IllegalStateException("mixed offset functions in " + blockName);
         }

         blk.u32(classId(block.getClass()));
         blk.u32(first);
         blk.u32(states.size());
         blk.u32(Block.BLOCK_STATE_REGISTRY.getId(def));
         blk.u32(item == Items.AIR ? -1 : idOf(BuiltInRegistries.ITEM, item));
         blk.f32(block.getFriction());
         blk.f32(block.getSpeedFactor());
         blk.f32(block.getJumpFactor());
         blk.f32(block.getExplosionResistance());
         blk.f32(block.defaultDestroyTime());
         blk.f32(bounceRestitution(block));
         blk.u8((hasCollision ? 1 : 0) | (block.hasDynamicShape() ? 2 : 0));
         blk.u8(offsetType);
         blk.f32((Float)MAX_H_OFFSET.invoke(block));
         blk.f32((Float)MAX_V_OFFSET.invoke(block));
         blk.u32(props.size());
         blk.u32(pv.size());
         for (Property p : props) {
            blk.u32(S(p.getName()));
            int kind = p instanceof BooleanProperty ? 0 : p instanceof IntegerProperty ? 1 : p instanceof EnumProperty ? 2 : -1;
            if (kind < 0) throw new IllegalStateException("unknown property class " + p.getClass());
            blk.u8(kind);
            List<Comparable> values = p.getPossibleValues();
            blk.u32(values.size());
            for (Comparable v : values) blk.u32(S(p.getName(v)));
         }

         // static analysis is per block
         int[] staticBits = new int[SHAPE_FNS.length];
         for (int f = 0; f < SHAPE_FNS.length; f++) staticBits[f] = analyzer.entry(block, hasCollision, SHAPE_FN_NAMES[f]);

         for (BlockState state : states) {
            for (Property p : props) {
               int idx = p.getPossibleValues().indexOf(state.getValue(p));
               if (idx < 0) throw new IllegalStateException();
               pv.u8(idx);
            }
            Object offsetFn = OFFSET_FUNCTION_FIELD.get(state);
            int[] shapeIds = new int[SHAPE_FNS.length];
            int[] dyn = new int[SHAPE_FNS.length];
            VoxelShape collision;
            // Base shapes are taken with the offset function removed, so that offset blocks store the
            // un-shifted shape; probe() proves real == base.move(offset).
            OFFSET_FUNCTION_FIELD.set(state, null);
            try {
               collision = SHAPE_FNS[0].get(state, EmptyBlockGetter.INSTANCE, BlockPos.ZERO, CollisionContext.empty());
               for (int f = 0; f < SHAPE_FNS.length; f++) {
                  VoxelShape base = f == 0 ? collision : SHAPE_FNS[f].get(state, EmptyBlockGetter.INSTANCE, BlockPos.ZERO, CollisionContext.empty());
                  shapeIds[f] = shapeId(base);
                  int probed = probe(state, f, base, offsetFn);
                  dyn[f] = probed | staticBits[f];
                  if ((staticBits[f] & ~probed) != 0) {
                     staticOnly.add(blockName + " " + SHAPE_FN_NAMES[f] + ": " + depName(staticBits[f] & ~probed) + " (some state)");
                  }
                  if ((probed & ~staticBits[f]) != 0) {
                     throw new IllegalStateException(
                        "probe found dependence the bytecode analysis missed: " + state + " " + SHAPE_FN_NAMES[f] + " probed=" + probed + " static=" + staticBits[f]
                     );
                  }
                  if (dyn[f] != 0) {
                     flagged.computeIfAbsent(SHAPE_FN_NAMES[f] + " " + depName(dyn[f]), k -> new TreeSet<>()).add(blockName);
                  }
               }
            } finally {
               OFFSET_FUNCTION_FIELD.set(state, offsetFn);
            }

            FluidState fluid = state.getFluidState();
            int flags = 0;
            if (state.isAir()) flags |= F_AIR;
            if (state.canBeReplaced()) flags |= F_REPLACEABLE;
            if (BLOCKS_MOTION != null && (Boolean)BLOCKS_MOTION.invoke(state)) flags |= F_BLOCKS_MOTION;
            if (state.isSolid()) flags |= F_SOLID;
            if (state.liquid()) flags |= F_LIQUID;
            if (state.requiresCorrectToolForDrops()) flags |= F_REQUIRES_TOOL;
            TreeMap<String, Integer> rule = new TreeMap<>();
            if (tagAware(block, state, s -> s.isSuffocating(EmptyBlockGetter.INSTANCE, BlockPos.ZERO), F_SUFFOCATING, rule)) flags |= F_SUFFOCATING;
            if (tagAware(block, state, Extract::isViewBlocking, F_VIEW_BLOCKING, rule)) flags |= F_VIEW_BLOCKING;
            if (state.isRedstoneConductor(EmptyBlockGetter.INSTANCE, BlockPos.ZERO)) flags |= F_REDSTONE_CONDUCTOR;
            if (state.canOcclude()) flags |= F_CAN_OCCLUDE;
            if (state.isSolidRender()) flags |= F_SOLID_RENDER;
            if (state.hasBlockEntity()) flags |= F_HAS_BLOCK_ENTITY;
            if (Block.isShapeFullBlock(collision)) flags |= F_COLLISION_FULL_BLOCK;
            boolean large = false;
            for (Direction.Axis axis : Direction.Axis.values()) {
               if (!collision.isEmpty() && (collision.min(axis) < 0.0 || collision.max(axis) > 1.0)) large = true;
            }
            if (!block.hasDynamicShape() && large != state.hasLargeCollisionShape()) throw new IllegalStateException("large collision mismatch " + state);
            if (large) flags |= F_LARGE_COLLISION;
            if ((dyn[0] & D_CTX) != 0) flags |= F_COLLISION_CTX;
            if ((dyn[0] & D_LEVEL) != 0) flags |= F_COLLISION_LEVEL;
            if ((dyn[0] & D_POS) != 0) flags |= F_COLLISION_POS;
            if ((dyn[1] & D_CTX) != 0) flags |= F_OUTLINE_CTX;
            if ((dyn[1] & D_LEVEL) != 0) flags |= F_OUTLINE_LEVEL;
            if ((dyn[1] & D_POS) != 0) flags |= F_OUTLINE_POS;
            if (offsetFn != null) flags |= F_HAS_OFFSET;
            if (block.hasDynamicShape()) flags |= F_DYNAMIC_SHAPE;
            if (state.useShapeForLightOcclusion()) flags |= F_USE_SHAPE_FOR_LIGHT_OCCLUSION;
            if (state.propagatesSkylightDown()) flags |= F_PROPAGATES_SKYLIGHT;
            if (state.ignitedByLava()) flags |= F_IGNITED_BY_LAVA;
            if (state.isRandomlyTicking()) flags |= F_RANDOMLY_TICKING;
            if (state.isSignalSource()) flags |= F_SIGNAL_SOURCE;
            if (hasCollision) flags |= F_HAS_COLLISION;
            if (fluid.isEmpty()) flags |= F_EMPTY_FLUID;

            // hot record, 32 bytes
            hot.u32(flags);
            hot.u16(b);
            hot.u16(shapeIds[0]);
            hot.u16(shapeIds[1]);
            hot.u8(Fluid.FLUID_STATE_REGISTRY.getId(fluid));
            hot.u8(state.getLightEmission());
            hot.f32(block.getFriction());
            hot.f32(block.getSpeedFactor());
            hot.f32(block.getJumpFactor());
            hot.f32(state.getDestroySpeed(EmptyBlockGetter.INSTANCE, BlockPos.ZERO));
            hot.u8(state.getPistonPushReaction().ordinal());
            hot.u8(state.getLightDampening());
            Integer ruleId = tagRules.get(rule);
            if (ruleId == null) {
               ruleId = tagRules.size();
               tagRules.put(rule, ruleId);
            }
            hot.u16(ruleId);

            // cold record, 16 bytes
            int sturdy = 0;
            for (Direction dir : Direction.values()) {
               for (SupportType type : SupportType.values()) {
                  if (state.isFaceSturdy(EmptyBlockGetter.INSTANCE, BlockPos.ZERO, dir, type)) {
                     sturdy |= 1 << (dir.ordinal() * SupportType.values().length + type.ordinal());
                  }
               }
            }
            cold.u16(shapeIds[2]);
            cold.u16(shapeIds[3]);
            cold.u16(shapeIds[4]);
            cold.u16(shapeId(state.getOcclusionShape()));
            cold.u32(sturdy);
            cold.u16(dyn[0] | dyn[1] << 3 | dyn[2] << 6 | dyn[3] << 9 | dyn[4] << 12);
            cold.u16(0);
         }
         if (b % 200 == 0) System.err.println("blocks " + b + "/" + reg.size());
      }
      if (nextState != nStates) throw new IllegalStateException("state count mismatch");
      SECTIONS.put("BLKS", blk.toByteArray());
      SECTIONS.put("SPRP", pv.toByteArray());
      SECTIONS.put("STAT", hot.toByteArray());
      Out tr = new Out();
      tr.u32(tagRules.size());
      log("");
      log("== tag rules: state flag bits that are set iff the block is in a block tag ==");
      for (TreeMap<String, Integer> rule : tagRules.keySet()) {
         tr.u32(rule.size());
         for (Map.Entry<String, Integer> e : rule.entrySet()) {
            tr.u32(S(e.getKey()));
            tr.u32(e.getValue());
         }
         if (!rule.isEmpty()) log("rule " + tagRules.get(rule) + ": " + rule);
      }
      SECTIONS.put("TRUL", tr.toByteArray());
      SECTIONS.put("STCD", cold.toByteArray());
      Out sh = new Out();
      sh.u32(shapeCount);
      sh.bytes(SHAPE_OUT.toByteArray());
      SECTIONS.put("SHAP", sh.toByteArray());
      log("blocks " + reg.size() + " states " + nStates + " shapes " + shapeCount);
      log("");
      log("== dynamic shapes (probe ∪ bytecode analysis), by shape function and dependence ==");
      flagged.forEach((k, v) -> log(k + " (" + v.size() + "): " + String.join(", ", v)));
      log("");
      log("== flagged by bytecode analysis only (probes saw no difference) ==");
      staticOnly.forEach(Extract::log);
   }

   static String depName(int bits) {
      List<String> l = new ArrayList<>();
      if ((bits & D_CTX) != 0) l.add("ctx");
      if ((bits & D_LEVEL) != 0) l.add("level");
      if ((bits & D_POS) != 0) l.add("pos");
      return String.join("+", l);
   }

   static void fluids() {
      Registry<Fluid> reg = BuiltInRegistries.FLUID;
      Out o = new Out();
      o.u32(reg.size());
      for (int i = 0; i < reg.size(); i++) {
         Fluid f = reg.byId(i);
         Fluid source = f instanceof FlowingFluid ff ? ff.getSource() : f;
         Fluid flowing = f instanceof FlowingFluid ff ? ff.getFlowing() : f;
         List<FluidState> states = f.getStateDefinition().getPossibleStates();
         int first = Fluid.FLUID_STATE_REGISTRY.getId(states.get(0));
         for (int s = 0; s < states.size(); s++) {
            if (Fluid.FLUID_STATE_REGISTRY.getId(states.get(s)) != first + s) throw new IllegalStateException("fluid states not contiguous");
         }
         o.u32(classId(f.getClass()));
         o.u32(idOf(reg, source));
         o.u32(idOf(reg, flowing));
         o.u32(first);
         o.u32(states.size());
         o.u32(Fluid.FLUID_STATE_REGISTRY.getId(f.defaultFluidState()));
         Item bucket = f.getBucket();
         o.u32(bucket == Items.AIR ? -1 : idOf(BuiltInRegistries.ITEM, bucket));
         o.f32(f.defaultFluidState().getExplosionResistance());
      }
      int n = Fluid.FLUID_STATE_REGISTRY.size();
      if (n > 256) throw new IllegalStateException("fluid state ids exceed u8");
      o.u32(n);
      for (int i = 0; i < n; i++) {
         FluidState s = Fluid.FLUID_STATE_REGISTRY.byId(i);
         if (s == null || Fluid.FLUID_STATE_REGISTRY.getId(s) != i) throw new IllegalStateException("fluid state ids not dense");
         boolean falling = s.hasProperty(FlowingFluid.FALLING) && s.getValue(FlowingFluid.FALLING);
         o.u16(idOf(reg, s.getType()));
         o.u8(s.getAmount());
         o.u8((s.isSource() ? 1 : 0) | (falling ? 2 : 0) | (s.isEmpty() ? 4 : 0));
         o.f32(s.getOwnHeight());
         o.u32(Block.BLOCK_STATE_REGISTRY.getId(s.createLegacyBlock()));
      }
      SECTIONS.put("FLUD", o.toByteArray());
      log("fluids " + reg.size() + " fluid states " + n);
   }

   static void items() {
      Registry<Item> reg = BuiltInRegistries.ITEM;
      // Default components are data driven in 26.x: build them against the vanilla registries, exactly as
      // the game's own "Default Components" report does.
      Map<Item, DataComponentMap> components = new HashMap<>();
      BuiltInRegistries.DATA_COMPONENT_INITIALIZERS.build(vanillaLookup()).forEach(pending -> {
         if (pending.key().equals(Registries.ITEM)) {
            pending.forEach((holder, map) -> components.put((Item)((Holder)holder).value(), map));
         }
      });
      RegistryAccess staticAccess = RegistryAccess.fromRegistryOfRegistries(BuiltInRegistries.REGISTRY);
      TreeMap<String, Integer> unencodable = new TreeMap<>();
      Out o = new Out();
      o.u32(reg.size());
      long total = 0;
      for (int i = 0; i < reg.size(); i++) {
         Item item = reg.byId(i);
         DataComponentMap map = components.get(item);
         if (map == null) throw new IllegalStateException("no default components for " + reg.getKey(item));
         o.u32(classId(item.getClass()));
         o.u32(item instanceof BlockItem bi ? idOf(BuiltInRegistries.BLOCK, bi.getBlock()) : -1);
         o.u32(map.getOrDefault(DataComponents.MAX_STACK_SIZE, 1));
         o.u32(map.getOrDefault(DataComponents.MAX_DAMAGE, 0));
         TreeMap<Integer, TypedDataComponent<?>> sorted = new TreeMap<>();
         for (TypedDataComponent<?> c : map) sorted.put(idOf(BuiltInRegistries.DATA_COMPONENT_TYPE, c.type()), c);
         o.u32(sorted.size());
         for (Map.Entry<Integer, TypedDataComponent<?>> e : sorted.entrySet()) {
            DataComponentType type = e.getValue().type();
            byte[] bytes = null;
            // Network form. Values that reference data-driven registries (enchantments, jukebox songs, ...)
            // have no session-independent network id; those are marked unencodable rather than guessed.
            try {
               ByteBuf raw = Unpooled.buffer();
               RegistryFriendlyByteBuf buf = new RegistryFriendlyByteBuf(raw, staticAccess);
               ((StreamCodec)type.streamCodec()).encode(buf, e.getValue().value());
               bytes = new byte[raw.readableBytes()];
               raw.readBytes(bytes);
            } catch (RuntimeException ex) {
               unencodable.merge(BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(type).toString(), 1, Integer::sum);
            }
            o.u32(e.getKey());
            o.u8(bytes != null ? 1 : 0);
            o.u32(bytes != null ? bytes.length : 0);
            if (bytes != null) {
               o.bytes(bytes);
               total += bytes.length;
            }
         }
      }
      SECTIONS.put("ITEM", o.toByteArray());
      log("");
      log("items " + reg.size() + ", encoded default component bytes " + total);
      log("== item default components with no static network encoding (count of items) ==");
      unencodable.forEach((k, v) -> log(k + ": " + v));
   }

   /**
    * EntityType -> entity class, from the generic type of the game's own constant declarations
    * (`EntityType<Zombie> ZOMBIE`; declared in EntityType up to 26.1, EntityTypes from 26.2).
    * EntityType.getBaseClass() is always Entity.class, so it is no use here.
    */
   static Map<EntityType<?>, Class<?>> entityClasses() throws Exception {
      Map<EntityType<?>, Class<?>> out = new java.util.IdentityHashMap<>();
      for (String holder : new String[]{"net.minecraft.world.entity.EntityType", "net.minecraft.world.entity.EntityTypes"}) {
         Class<?> c;
         try {
            c = Class.forName(holder);
         } catch (ClassNotFoundException e) {
            continue;
         }
         for (Field f : c.getDeclaredFields()) {
            if (!java.lang.reflect.Modifier.isStatic(f.getModifiers()) || f.getType() != EntityType.class) continue;
            f.setAccessible(true);
            Object value = f.get(null);
            if (value == null) continue;
            if (!(f.getGenericType() instanceof java.lang.reflect.ParameterizedType pt)) throw new IllegalStateException("raw EntityType field " + f);
            java.lang.reflect.Type arg = pt.getActualTypeArguments()[0];
            Class<?> k = arg instanceof Class<?> k1 ? k1 : arg instanceof java.lang.reflect.ParameterizedType p2 ? (Class<?>)p2.getRawType() : null;
            if (k == null || !Entity.class.isAssignableFrom(k)) throw new IllegalStateException("cannot read entity class of " + f);
            out.put((EntityType<?>)value, k);
         }
      }
      return out;
   }

   static void entities() throws Exception {
      Map<EntityType<?>, Class<?>> classes = entityClasses();
      Registry<EntityType<?>> reg = BuiltInRegistries.ENTITY_TYPE;
      Out o = new Out();
      o.u32(reg.size());
      for (int i = 0; i < reg.size(); i++) {
         EntityType<?> t = reg.byId(i);
         EntityDimensions d = t.getDimensions();
         Class<?> cls = classes.get(t);
         if (cls == null) throw new IllegalStateException("no entity class known for " + reg.getKey(t));
         boolean living = LivingEntity.class.isAssignableFrom(cls);
         if (living != DefaultAttributes.hasSupplier(t)) throw new IllegalStateException("living/attribute mismatch for " + reg.getKey(t));
         if (d.width() != t.getWidth() || d.height() != t.getHeight()) throw new IllegalStateException();
         o.f32(d.width());
         o.f32(d.height());
         o.f32(d.eyeHeight());
         o.u8(
            (d.fixed() ? 1 : 0)
               | (t.fireImmune() ? 2 : 0)
               | (t.canSummon() ? 4 : 0)
               | (t.canSerialize() ? 8 : 0)
               | (t.trackDeltas() ? 16 : 0)
               | (t.canSpawnFarFromPlayer() ? 32 : 0)
               | (living ? 64 : 0)
         );
         o.u8(t.getCategory().ordinal());
         o.u32(t.clientTrackingRange());
         o.u32(t.updateInterval());
         o.u32(classId(cls));
      }
      SECTIONS.put("ENTT", o.toByteArray());
      log("entity types " + reg.size());
   }

   /** Version shim: spelled isInstantenous() in 26.1, isInstantaneous() from 26.2. */
   static boolean isInstantaneous(MobEffect effect) {
      for (String name : new String[]{"isInstantaneous", "isInstantenous"}) {
         try {
            return (Boolean)MobEffect.class.getMethod(name).invoke(effect);
         } catch (NoSuchMethodException e) {
            // try the other spelling
         } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
         }
      }
      throw new IllegalStateException("MobEffect has no isInstantaneous()");
   }

   static void effectsAndAttributes() {
      Registry<Attribute> attrs = BuiltInRegistries.ATTRIBUTE;
      Out a = new Out();
      a.u32(attrs.size());
      for (int i = 0; i < attrs.size(); i++) {
         Attribute at = attrs.byId(i);
         if (!(at instanceof RangedAttribute ra)) throw new IllegalStateException("non-ranged attribute " + attrs.getKey(at));
         a.f64(at.getDefaultValue());
         a.f64(ra.getMinValue());
         a.f64(ra.getMaxValue());
         a.u8(at.isClientSyncable() ? 1 : 0);
         Attribute.Sentiment sentiment = null;
         try {
            Field f = Attribute.class.getDeclaredField("sentiment");
            f.setAccessible(true);
            sentiment = (Attribute.Sentiment)f.get(at);
         } catch (ReflectiveOperationException e) {
            throw new IllegalStateException(e);
         }
         a.u8(sentiment.ordinal());
      }
      SECTIONS.put("ATTR", a.toByteArray());

      Registry<MobEffect> effects = BuiltInRegistries.MOB_EFFECT;
      Out e = new Out();
      e.u32(effects.size());
      for (int i = 0; i < effects.size(); i++) {
         MobEffect ef = effects.byId(i);
         e.u32(classId(ef.getClass()));
         e.u8(ef.getCategory().ordinal());
         e.u8(isInstantaneous(ef) ? 1 : 0);
         e.u32(ef.getColor());
         // modifiers at amplifier 0 and 1: vanilla scales linearly, amount(amp) = base * (amp + 1); verified here
         List<Object[]> mods0 = new ArrayList<>(), mods1 = new ArrayList<>();
         ef.createModifiers(0, (h, m) -> mods0.add(new Object[]{h, m}));
         ef.createModifiers(1, (h, m) -> mods1.add(new Object[]{h, m}));
         if (mods0.size() != mods1.size()) throw new IllegalStateException();
         e.u32(mods0.size());
         for (int k = 0; k < mods0.size(); k++) {
            AttributeModifier m0 = (AttributeModifier)mods0.get(k)[1], m1 = (AttributeModifier)mods1.get(k)[1];
            if (m1.amount() != m0.amount() * 2 || !m0.id().equals(m1.id())) {
               throw new IllegalStateException("effect modifier is not linear in amplifier: " + effects.getKey(ef));
            }
            e.u32(idOf(attrs, ((Holder<Attribute>)mods0.get(k)[0]).value()));
            e.u32(S(m0.id().toString()));
            e.f64(m0.amount());
            e.u8(m0.operation().ordinal());
         }
      }
      SECTIONS.put("EFCT", e.toByteArray());

      Out d = new Out();
      Registry<EntityType<?>> types = BuiltInRegistries.ENTITY_TYPE;
      List<Integer> with = new ArrayList<>();
      for (int i = 0; i < types.size(); i++) if (DefaultAttributes.hasSupplier(types.byId(i))) with.add(i);
      d.u32(with.size());
      for (int i : with) {
         AttributeSupplier sup = DefaultAttributes.getSupplier((EntityType<? extends LivingEntity>)types.byId(i));
         List<Integer> has = new ArrayList<>();
         for (int k = 0; k < attrs.size(); k++) if (sup.hasAttribute(attrs.wrapAsHolder(attrs.byId(k)))) has.add(k);
         d.u32(i);
         d.u32(has.size());
         for (int k : has) {
            d.u32(k);
            d.f64(sup.getBaseValue(attrs.wrapAsHolder(attrs.byId(k))));
         }
      }
      EntityType<?> player = BuiltInRegistries.ENTITY_TYPE.getValue(Identifier.withDefaultNamespace("player"));
      if (player == null || !with.contains(types.getId(player))) throw new IllegalStateException("no player attributes");
      SECTIONS.put("DATT", d.toByteArray());
      log("attributes " + attrs.size() + " effects " + effects.size() + " default attribute sets " + with.size());
   }

   static void tags() {
      // The vanilla datapack's tags, resolved by the game's own TagLoader. The server re-sends tags at
      // runtime; this is the fallback / test fixture.
      Out o = new Out();
      int nReg = 0;
      Out body = new Out();
      try (MultiPackResourceManager manager = new MultiPackResourceManager(PackType.SERVER_DATA, vanillaPacks())) {
         Registry<Registry<?>> root = (Registry<Registry<?>>)BuiltInRegistries.REGISTRY;
         for (int r = 0; r < root.size(); r++) {
            Registry reg = root.byId(r);
            TagLoader loader = new TagLoader(TagLoader.ElementLookup.fromFrozenRegistry(reg), Registries.tagsDirPath(reg.key()));
            Map<Identifier, List<Holder>> tags = new TreeMap<>((Map<Identifier, List<Holder>>)loader.build(loader.load(manager)));
            if (tags.isEmpty()) continue;
            nReg++;
            body.u32(S(reg.key().identifier().toString()));
            body.u32(tags.size());
            for (Map.Entry<Identifier, List<Holder>> t : tags.entrySet()) {
               body.u32(S(t.getKey().toString()));
               body.u32(t.getValue().size());
               for (Holder h : t.getValue()) body.u32(idOf(reg, h.value()));
               if (reg == BuiltInRegistries.BLOCK) {
                  TagKey<Block> key = TagKey.create(Registries.BLOCK, t.getKey());
                  BLOCK_TAG_UNIVERSE.add(key);
                  for (Holder h : t.getValue()) VANILLA_BLOCK_TAGS.computeIfAbsent((Block)h.value(), k -> new HashSet<>()).add(key);
               }
            }
            log("tags " + reg.key().identifier() + " " + tags.size());
         }
      }
      if (nReg == 0) throw new IllegalStateException("no vanilla tags found");
      o.u32(nReg);
      o.bytes(body.toByteArray());
      SECTIONS.put("TAGS", o.toByteArray());
   }

   static void finish(Path outFile) throws Exception {
      Out cls = new Out();
      cls.u32(CLASSES.size());
      for (int[] c : CLASSES) {
         cls.u32(c[0]);
         cls.u32(c[1]);
      }
      SECTIONS.put("CLSS", cls.toByteArray());

      // string table last: everything above may intern
      Out strs = new Out();
      strs.u32(STRS.size());
      ByteArrayOutputStream blob = new ByteArrayOutputStream();
      for (String s : STRS) {
         strs.u32(blob.size());
         blob.write(s.getBytes(StandardCharsets.UTF_8));
      }
      strs.u32(blob.size());
      strs.bytes(blob.toByteArray());
      SECTIONS.put("STRS", strs.toByteArray());

      Out file = new Out();
      file.bytes("GOLEMDAT".getBytes(StandardCharsets.US_ASCII));
      file.u32(FORMAT_VERSION);
      file.u32(SECTIONS.size());
      int offset = 16 + SECTIONS.size() * 12;
      for (Map.Entry<String, byte[]> e : SECTIONS.entrySet()) {
         offset = (offset + 7) & ~7;
         file.bytes(e.getKey().getBytes(StandardCharsets.US_ASCII));
         file.u32(offset);
         file.u32(e.getValue().length);
         offset += e.getValue().length;
      }
      for (Map.Entry<String, byte[]> e : SECTIONS.entrySet()) {
         while ((file.size() & 7) != 0) file.u8(0);
         file.bytes(e.getValue());
         log("section " + e.getKey() + " " + e.getValue().length + " bytes");
      }
      Files.createDirectories(outFile.toAbsolutePath().getParent());
      Files.write(outFile, file.toByteArray());
      log("wrote " + outFile + " " + file.size() + " bytes");
   }

   public static void main(String[] args) throws Exception {
      if (args.length != 3) {
         System.err.println("usage: Extract <version> <out.bin> <summary.txt>");
         System.exit(2);
      }
      Path summary = Path.of(args[2]);
      Files.createDirectories(summary.toAbsolutePath().getParent());
      try (PrintWriter log = new PrintWriter(Files.newBufferedWriter(summary))) {
         LOG = log;
         SharedConstants.tryDetectVersion();
         Bootstrap.bootStrap();
         Bootstrap.validate();
         initProbeContexts();
         meta(args[0]);
         registries();
         enums();
         tags();
         unbindAllTags();
         blocks();
         fluids();
         items();
         entities();
         effectsAndAttributes();
         finish(Path.of(args[1]));
      }
      System.err.println("done " + args[0]);
      System.exit(0);
   }
}
