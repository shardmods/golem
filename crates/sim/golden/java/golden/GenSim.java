package golden;

import java.lang.reflect.Field;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.EnumSet;
import java.util.List;
import java.util.Random;
import java.util.Set;
import java.util.function.BiConsumer;
import java.util.function.Consumer;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundPlayerPositionPacket;
import net.minecraft.network.protocol.game.ServerboundAcceptTeleportationPacket;
import net.minecraft.network.protocol.game.ServerboundMovePlayerPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerAbilitiesPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerCommandPacket;
import net.minecraft.network.protocol.game.ServerboundPlayerInputPacket;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.resources.Identifier;
import net.minecraft.world.effect.MobEffect;
import net.minecraft.world.effect.MobEffectInstance;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.PositionMoveRotation;
import net.minecraft.world.entity.Relative;
import net.minecraft.world.entity.ai.attributes.Attribute;
import net.minecraft.world.entity.ai.attributes.AttributeInstance;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.entity.player.Abilities;
import net.minecraft.world.entity.player.Input;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.GameType;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.BlockStateProperties;
import net.minecraft.world.level.block.state.properties.Half;
import net.minecraft.world.level.block.state.properties.SlabType;
import net.minecraft.world.phys.Vec3;

/**
 * Drives the real LocalPlayer through scripted scenarios on small synthetic worlds and records,
 * per tick, the inputs/events, the resulting player state and the packets it sent. golem-sim must
 * reproduce every tick bit for bit (crates/sim/tests/golden_traces.rs).
 */
public final class GenSim {
   static EntityDataAccessor<Byte> SHARED_FLAGS;

   /** World + initial conditions of a scenario. */
   static final class W {
      final Rig rig;
      final StateTable table;
      final List<int[]> blocks = new ArrayList<>();
      double x = 0.5, y = 64.0, z = 0.5;
      float yRot = 0.0F, xRot = 0.0F;
      GameType mode = GameType.SURVIVAL;
      boolean autoJump = false;
      final List<net.minecraft.world.phys.AABB> colliders = new ArrayList<>();

      void border(final double centerX, final double centerZ, final double size) {
         this.rig.level.getWorldBorder().setCenter(centerX, centerZ);
         this.rig.level.getWorldBorder().setSize(size);
      }

      /** A stationary entity with hard collision (a boat) at the given position. */
      void boat(final double x, final double y, final double z) {
         net.minecraft.world.entity.Entity e = net.minecraft.core.registries.BuiltInRegistries.ENTITY_TYPE
            .getValue(Identifier.withDefaultNamespace("oak_boat"))
            .create(this.rig.level, net.minecraft.world.entity.EntitySpawnReason.LOAD);
         e.setId(100 + this.colliders.size());
         e.setPos(x, y, z);
         this.rig.level.addEntity(e);
         this.colliders.add(e.getBoundingBox());
      }

      W(final Rig rig, final StateTable table) {
         this.rig = rig;
         this.table = table;
      }

      void set(final int x, final int y, final int z, final BlockState s) {
         this.fill(x, y, z, x, y, z, s);
      }

      void fill(final int x0, final int y0, final int z0, final int x1, final int y1, final int z1, final BlockState s) {
         for (int x = x0; x <= x1; x++) {
            for (int y = y0; y <= y1; y++) {
               for (int z = z0; z <= z1; z++) {
                  this.rig.setBlock(x, y, z, s);
               }
            }
         }
         this.blocks.add(new int[]{x0, y0, z0, x1, y1, z1, s.isAir() ? 0 : this.table.id(s)});
      }

      /** A stone floor with its top at y=64. */
      void floor(final int r) {
         this.fill(-r, 63, -r, r, 63, r, Blocks.STONE.defaultBlockState());
      }

      void start(final double x, final double y, final double z, final float yRot, final float xRot) {
         this.x = x;
         this.y = y;
         this.z = z;
         this.yRot = yRot;
         this.xRot = xRot;
      }
   }

   /** One tick's inputs: key state plus events applied (in order) before the tick. */
   static final class T {
      final Rig rig;
      final StateTable table;
      final Out ev;
      int nEvents;
      boolean f, b, l, r, jump, shift, sprint;

      T(final Rig rig, final StateTable table, final Out ev) {
         this.rig = rig;
         this.table = table;
         this.ev = ev;
      }

      void keys(final String k) {
         this.f = k.indexOf('w') >= 0;
         this.b = k.indexOf('s') >= 0;
         this.l = k.indexOf('a') >= 0;
         this.r = k.indexOf('d') >= 0;
         this.jump = k.indexOf(' ') >= 0;
         this.shift = k.indexOf('^') >= 0;
         this.sprint = k.indexOf('c') >= 0;
      }

      /** MouseHandler.turnPlayer -> player.turn(xo, yo) with already scaled deltas. */
      void turn(final double xo, final double yo) {
         this.rig.player.turn(xo, yo);
         this.ev.u8(1);
         this.ev.f64(xo);
         this.ev.f64(yo);
         this.nEvents++;
      }

      void teleport(final int id, final Vec3 pos, final Vec3 delta, final float yRot, final float xRot, final Relative... rel) {
         Set<Relative> set = EnumSet.noneOf(Relative.class);
         int mask = 0;
         for (Relative x : rel) {
            set.add(x);
            mask |= 1 << x.ordinal();
         }
         this.rig.listener.handleMovePlayer(new ClientboundPlayerPositionPacket(id, new PositionMoveRotation(pos, delta, yRot, xRot), set));
         this.ev.u8(2);
         this.ev.i32(id);
         vec(this.ev, pos);
         vec(this.ev, delta);
         this.ev.f32(yRot);
         this.ev.f32(xRot);
         this.ev.i32(mask);
         this.nEvents++;
      }

      void motion(final Vec3 v) {
         this.rig.player.lerpMotion(v);
         this.ev.u8(3);
         vec(this.ev, v);
         this.nEvents++;
      }

      void abilities(final boolean invulnerable, final boolean flying, final boolean canFly, final boolean instabuild, final float flySpeed, final float walkSpeed) {
         Abilities a = this.rig.player.getAbilities();
         a.flying = flying;
         a.instabuild = instabuild;
         a.invulnerable = invulnerable;
         a.mayfly = canFly;
         a.setFlyingSpeed(flySpeed);
         a.setWalkingSpeed(walkSpeed);
         this.ev.u8(4);
         this.ev.u8((invulnerable ? 1 : 0) | (flying ? 2 : 0) | (canFly ? 4 : 0) | (instabuild ? 8 : 0));
         this.ev.f32(flySpeed);
         this.ev.f32(walkSpeed);
         this.nEvents++;
      }

      void gameMode(final GameType mode) {
         this.rig.setGameMode(mode);
         this.ev.u8(5);
         this.ev.u8(mode.getId());
         this.nEvents++;
      }

      /** ClientPacketListener.handleUpdateAttributes for one snapshot. */
      /** By registry path; ignored when this version has no such attribute. */
      void attribute(final String path, final double base, final Object... mods) {
         var holder = net.minecraft.core.registries.BuiltInRegistries.ATTRIBUTE.get(Identifier.withDefaultNamespace(path));
         if (holder.isPresent() && this.rig.player.getAttributes().getInstance(holder.get()) != null) {
            this.attribute(holder.get(), base, mods);
         }
      }

      void attribute(final Holder<Attribute> attr, final double base, final Object... mods) {
         AttributeInstance inst = this.rig.player.getAttributes().getInstance(attr);
         inst.setBaseValue(base);
         inst.removeModifiers();
         this.ev.u8(6);
         this.ev.str(attr.unwrapKey().orElseThrow().identifier().getPath());
         this.ev.f64(base);
         this.ev.i32(mods.length / 3);
         for (int i = 0; i < mods.length; i += 3) {
            Identifier id = Identifier.parse((String)mods[i]);
            double amount = ((Number)mods[i + 1]).doubleValue();
            AttributeModifier.Operation op = (AttributeModifier.Operation)mods[i + 2];
            inst.addTransientModifier(new AttributeModifier(id, amount, op));
            this.ev.str(id.toString());
            this.ev.f64(amount);
            this.ev.u8(op.ordinal());
         }
         this.nEvents++;
      }

      static final List<Holder<MobEffect>> EFFECTS = List.of(
         MobEffects.JUMP_BOOST, MobEffects.SLOW_FALLING, MobEffects.LEVITATION, MobEffects.DOLPHINS_GRACE, MobEffects.BLINDNESS, MobEffects.WEAVING
      );
      static final String VERSION = System.getProperty("golden.ver", "26.2");

      void effect(final Holder<MobEffect> effect, final int amplifier) {
         this.rig.player.forceAddEffect(new MobEffectInstance(effect, 100000, amplifier), null);
         this.ev.u8(7);
         this.ev.u8(EFFECTS.indexOf(effect));
         this.ev.i32(amplifier);
         this.nEvents++;
      }

      void removeEffect(final Holder<MobEffect> effect) {
         this.rig.player.removeEffectNoUpdate(effect);
         this.ev.u8(8);
         this.ev.u8(EFFECTS.indexOf(effect));
         this.nEvents++;
      }

      void setBlock(final int x, final int y, final int z, final BlockState s) {
         this.rig.setBlock(x, y, z, s);
         this.ev.u8(9);
         this.ev.i32(x);
         this.ev.i32(y);
         this.ev.i32(z);
         this.ev.i32(s.isAir() ? 0 : this.table.id(s));
         this.nEvents++;
      }

      void equip(final boolean elytra, final boolean leatherBoots) {
         this.rig.player.setItemSlot(EquipmentSlot.CHEST, elytra ? new ItemStack(Items.ELYTRA) : ItemStack.EMPTY);
         this.rig.player.setItemSlot(EquipmentSlot.FEET, leatherBoots ? new ItemStack(Items.LEATHER_BOOTS) : ItemStack.EMPTY);
         this.ev.u8(10);
         this.ev.u8((elytra ? 1 : 0) | (leatherBoots ? 2 : 0));
         this.nEvents++;
      }

      void push(final Vec3 v) {
         this.rig.player.addDeltaMovement(v);
         this.ev.u8(11);
         vec(this.ev, v);
         this.nEvents++;
      }

      void autoJump(final boolean on) {
         this.rig.options.autoJump().set(on);
         this.ev.u8(12);
         this.ev.bool(on);
         this.nEvents++;
      }

      /** Puts the item in the main hand and starts using it (LocalPlayer.startUsingItem). */
      void use(final String item) {
         ItemStack stack = new ItemStack(net.minecraft.core.registries.BuiltInRegistries.ITEM.getValue(Identifier.withDefaultNamespace(item)));
         this.rig.player.setItemInHand(net.minecraft.world.InteractionHand.MAIN_HAND, stack);
         this.rig.player.startUsingItem(net.minecraft.world.InteractionHand.MAIN_HAND);
         net.minecraft.world.item.component.UseEffects fx = stack.getOrDefault(
            net.minecraft.core.component.DataComponents.USE_EFFECTS, net.minecraft.world.item.component.UseEffects.DEFAULT
         );
         this.ev.u8(13);
         this.ev.bool(this.rig.player.isUsingItem());
         this.ev.bool(fx.canSprint());
         this.ev.f32(fx.speedMultiplier());
         this.nEvents++;
      }

      void stopUsing() {
         this.rig.player.stopUsingItem();
         this.ev.u8(14);
         this.nEvents++;
      }

      void food(final int level) {
         this.rig.player.getFoodData().setFoodLevel(level);
         this.ev.u8(15);
         this.ev.i32(level);
         this.nEvents++;
      }
   }

   static void vec(final Out o, final Vec3 v) {
      o.f64(v.x);
      o.f64(v.y);
      o.f64(v.z);
   }

   record Sc(String name, int ticks, Consumer<W> build, BiConsumer<Integer, T> script) {
   }

   static final List<Sc> ALL = new ArrayList<>();
   /** Coverage: ticks spent inside / standing on each block. */
   static final java.util.TreeMap<String, Integer> INSIDE = new java.util.TreeMap<>();
   static final java.util.TreeMap<String, Integer> ON = new java.util.TreeMap<>();

   static void sc(final String name, final int ticks, final Consumer<W> build, final BiConsumer<Integer, T> script) {
      ALL.add(new Sc(name, ticks, build, script));
   }

   static void writePacket(final Out o, final Packet<?> p) {
      if (p instanceof ServerboundMovePlayerPacket m) {
         int type = m.hasPosition() && m.hasRotation() ? 2 : m.hasPosition() ? 1 : m.hasRotation() ? 3 : 4;
         o.u8(type);
         if (m.hasPosition()) {
            o.f64(m.getX(Double.NaN));
            o.f64(m.getY(Double.NaN));
            o.f64(m.getZ(Double.NaN));
         }
         if (m.hasRotation()) {
            o.f32(m.getYRot(Float.NaN));
            o.f32(m.getXRot(Float.NaN));
         }
         o.u8((m.isOnGround() ? 1 : 0) | (m.horizontalCollision() ? 2 : 0));
      } else if (p instanceof ServerboundPlayerInputPacket in) {
         Input i = in.input();
         o.u8(5);
         o.u8((i.forward() ? 1 : 0) | (i.backward() ? 2 : 0) | (i.left() ? 4 : 0) | (i.right() ? 8 : 0) | (i.jump() ? 16 : 0) | (i.shift() ? 32 : 0) | (i.sprint() ? 64 : 0));
      } else if (p instanceof ServerboundPlayerCommandPacket c) {
         o.u8(6);
         o.u8(c.getAction().ordinal());
         o.i32(c.getData());
      } else if (p instanceof ServerboundAcceptTeleportationPacket a) {
         // 26.3 folded the confirming position/rotation into this packet.
         try {
            java.lang.reflect.Method x = a.getClass().getMethod("x");
            o.u8(9);
            o.i32((Integer)a.getClass().getMethod("id").invoke(a));
            o.f64((Double)x.invoke(a));
            o.f64((Double)a.getClass().getMethod("y").invoke(a));
            o.f64((Double)a.getClass().getMethod("z").invoke(a));
            o.f32((Float)a.getClass().getMethod("yRot").invoke(a));
            o.f32((Float)a.getClass().getMethod("xRot").invoke(a));
         } catch (NoSuchMethodException e) {
            o.u8(7);
            try {
               o.i32((Integer)a.getClass().getMethod("getId").invoke(a));
            } catch (ReflectiveOperationException e2) {
               throw new RuntimeException(e2);
            }
         } catch (ReflectiveOperationException e) {
            throw new RuntimeException(e);
         }
      } else if (p instanceof ServerboundPlayerAbilitiesPacket a) {
         o.u8(8);
         o.bool(a.isFlying());
      } else {
         throw new IllegalStateException("unexpected packet " + p);
      }
   }

   @SuppressWarnings("unchecked")
   static void run(final Sc sc, final Out out) throws Exception {
      Rig rig = new Rig();
      StateTable table = new StateTable();
      W w = new W(rig, table);
      rig.loadChunks(-80, -80, 80, 80);
      sc.build.accept(w);
      rig.options.autoJump().set(w.autoJump);
      rig.setGameMode(w.mode);
      rig.player.snapTo(w.x, w.y, w.z, w.yRot, w.xRot);
      rig.connection.sent.clear();

      // Ticks are buffered so the state table (which grows with setBlock events) can precede them.
      java.io.ByteArrayOutputStream tickBytes = new java.io.ByteArrayOutputStream();
      Path tmp = java.nio.file.Files.createTempFile("golem-ticks", ".bin");
      try (Out ticks = new Out(tmp)) {
         for (int t = 0; t < sc.ticks; t++) {
            java.io.ByteArrayOutputStream evBytes = new java.io.ByteArrayOutputStream();
            T tick;
            try (Out ev = new Out(evBytes)) {
               tick = new T(rig, table, ev);
               sc.script.accept(t, tick);
            }
            ticks.i32(tick.nEvents);
            for (byte b : evBytes.toByteArray()) {
               ticks.u8(b);
            }
            // packets produced by events (teleport confirmations) belong before the tick's own
            ticks.i32(rig.connection.sent.size());
            for (Packet<?> p : rig.connection.sent) {
               writePacket(ticks, p);
            }
            rig.connection.sent.clear();
            rig.keys(tick.f, tick.b, tick.l, tick.r, tick.jump, tick.shift, tick.sprint);
            ticks.u8((tick.f ? 1 : 0) | (tick.b ? 2 : 0) | (tick.l ? 4 : 0) | (tick.r ? 8 : 0) | (tick.jump ? 16 : 0) | (tick.shift ? 32 : 0) | (tick.sprint ? 64 : 0));
            rig.tick();
            var p = rig.player;
            vec(ticks, p.position());
            vec(ticks, p.getDeltaMovement());
            ticks.f32(p.getYRot());
            ticks.f32(p.getXRot());
            ticks.u8(
               (p.onGround() ? 1 : 0) | (p.horizontalCollision ? 2 : 0) | (p.verticalCollision ? 4 : 0) | (p.minorHorizontalCollision ? 8 : 0)
                  | (p.getAbilities().flying ? 16 : 0) | (p.isInWater() ? 32 : 0) | (p.isInLava() ? 64 : 0) | (p.isCrouching() ? 128 : 0)
            );
            ticks.u8(p.getEntityData().get(SHARED_FLAGS));
            ticks.u8(p.getPose().ordinal());
            ticks.f64(p.fallDistance);
            INSIDE.merge(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(p.getInBlockState().getBlock()).getPath(), 1, Integer::sum);
            if (p.onGround()) {
               ON.merge(net.minecraft.core.registries.BuiltInRegistries.BLOCK.getKey(rig.level.getBlockState(p.getOnPos()).getBlock()).getPath(), 1, Integer::sum);
            }
            ticks.i32(rig.connection.sent.size());
            for (Packet<?> pk : rig.connection.sent) {
               writePacket(ticks, pk);
            }
            rig.connection.sent.clear();
         }
      }

      out.str(sc.name);
      out.i32(rig.level.getMinY());
      out.i32(rig.level.getMaxY());
      out.f64(rig.level.getWorldBorder().getMinX());
      out.f64(rig.level.getWorldBorder().getMinZ());
      out.f64(rig.level.getWorldBorder().getMaxX());
      out.f64(rig.level.getWorldBorder().getMaxZ());
      out.i32(w.colliders.size());
      for (net.minecraft.world.phys.AABB c : w.colliders) {
         out.f64(c.minX);
         out.f64(c.minY);
         out.f64(c.minZ);
         out.f64(c.maxX);
         out.f64(c.maxY);
         out.f64(c.maxZ);
      }
      table.dump(out);
      out.i32(w.blocks.size());
      for (int[] b : w.blocks) {
         for (int v : b) {
            out.i32(v);
         }
      }
      out.f64(w.x);
      out.f64(w.y);
      out.f64(w.z);
      out.f32(w.yRot);
      out.f32(w.xRot);
      out.u8(w.mode.getId());
      out.bool(w.autoJump);
      out.i32(rig.options.sprintWindow().get());
      out.i32(sc.ticks);
      for (byte b : java.nio.file.Files.readAllBytes(tmp)) {
         out.u8(b);
      }
      java.nio.file.Files.delete(tmp);
      tickBytes.close();
   }

   public static void main(final String[] args) throws Exception {
      Rig.boot();
      Field f = Entity.class.getDeclaredField("DATA_SHARED_FLAGS_ID");
      f.setAccessible(true);
      SHARED_FLAGS = (EntityDataAccessor<Byte>)f.get(null);
      Scenarios.register();
      Path dir = Path.of(args[1]);
      String only = System.getProperty("golden.only");
      int ok = 0;
      List<Sc> list = new ArrayList<>();
      for (Sc sc : ALL) {
         if (only == null || sc.name.contains(only)) {
            list.add(sc);
         }
      }
      // Each scenario is written to its own buffer so one that the rig cannot run (a block that
      // needs client rendering objects, ...) is skipped instead of truncating the file.
      List<byte[]> done = new ArrayList<>();
      int failed = 0;
      for (Sc sc : list) {
         Path tmp = java.nio.file.Files.createTempFile("golem-sc", ".bin");
         try {
            try (Out out = new Out(tmp)) {
               run(sc, out);
            }
            done.add(java.nio.file.Files.readAllBytes(tmp));
            ok++;
         } catch (Throwable t) {
            failed++;
            Throwable root = t;
            while (root.getCause() != null) {
               root = root.getCause();
            }
            System.out.println("SCENARIO SKIPPED: " + sc.name + ": " + root);
         } finally {
            java.nio.file.Files.deleteIfExists(tmp);
         }
      }
      // golden.out: output file (GenFuzz writes fuzz.bin.gz); a .gz name is gzip-compressed
      String outName = System.getProperty("golden.out", "traces.bin");
      try (Out out = new Out(dir.resolve(outName), outName.endsWith(".gz"))) {
         out.i32(done.size());
         for (byte[] b : done) {
            for (byte x : b) {
               out.u8(x);
            }
         }
      }
      if (failed > 0 && System.getProperty("golden.allowSkips") == null) {
         throw new IllegalStateException(failed + " scenarios could not be generated");
      }
      System.out.println("GenSim: " + ok + " scenarios");
      System.out.println("COVERAGE inside: " + INSIDE);
      System.out.println("COVERAGE on: " + ON);
      String cov = outName.substring(0, outName.indexOf('.')) + "_coverage.txt";
      java.nio.file.Files.writeString(dir.resolve(outName.equals("traces.bin") ? "traces_coverage.txt" : cov), "scenarios=" + ok + "\nticks inside block: " + INSIDE + "\nticks standing on block: " + ON + "\n");
   }

   // helpers for scenario scripts
   static BlockState slab(final SlabType type) {
      return Blocks.STONE_SLAB.defaultBlockState().setValue(BlockStateProperties.SLAB_TYPE, type);
   }

   static BlockState stairs(final Direction facing, final Half half) {
      return Blocks.STONE_STAIRS.defaultBlockState().setValue(BlockStateProperties.HORIZONTAL_FACING, facing).setValue(BlockStateProperties.HALF, half);
   }

   /** Default state of a block by registry path (robust against field renames between versions). */
   static BlockState block(final String path) {
      return net.minecraft.core.registries.BuiltInRegistries.BLOCK.getValue(Identifier.withDefaultNamespace(path)).defaultBlockState();
   }

   /** A block state from "name" or "name[prop=value,...]"; null when the block does not exist in this version. */
   @SuppressWarnings({"unchecked", "rawtypes"})
   static BlockState st(final String spec) {
      int i = spec.indexOf('[');
      String name = i < 0 ? spec : spec.substring(0, i);
      var key = Identifier.withDefaultNamespace(name);
      if (!net.minecraft.core.registries.BuiltInRegistries.BLOCK.containsKey(key)) {
         return null;
      }
      net.minecraft.world.level.block.Block block = net.minecraft.core.registries.BuiltInRegistries.BLOCK.getValue(key);
      BlockState state = block.defaultBlockState();
      if (i >= 0) {
         for (String kv : spec.substring(i + 1, spec.length() - 1).split(",")) {
            String[] p = kv.split("=");
            net.minecraft.world.level.block.state.properties.Property prop = block.getStateDefinition().getProperty(p[0]);
            if (prop == null) {
               return null;
            }
            java.util.Optional<Comparable> v = prop.getValue(p[1]);
            if (v.isEmpty()) {
               return null;
            }
            state = state.setValue(prop, v.get());
         }
      }
      return state;
   }

   static Random rnd(final String name) {
      return new Random(name.hashCode() * 31L + 7L);
   }
}
