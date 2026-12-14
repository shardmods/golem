package egolden.ticks;

import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.Holder;
import net.minecraft.core.component.DataComponents;
import net.minecraft.core.registries.Registries;
import net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket;
import net.minecraft.network.protocol.game.ClientboundTeleportEntityPacket;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.PositionMoveRotation;
import net.minecraft.world.entity.decoration.GlowItemFrame;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.entity.decoration.LeashFenceKnotEntity;
import net.minecraft.world.entity.decoration.painting.Painting;
import net.minecraft.world.entity.decoration.painting.PaintingVariant;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.saveddata.maps.MapId;
import net.minecraft.world.phys.Vec3;

/**
 * Box rules of the classes whose box comes from their synched data or a client animation:
 * cube mobs (slime, magma cube, sulfur cube), pufferfish, phantom, armor stand, interaction,
 * area effect cloud, shulker (attach face, peek animation, teleports), and the block-attached entities (item frames,
 * glow item frames, paintings, leash knots, cushion on 26.3). Data changes mid-case are sent as
 * ClientboundSetEntityDataPacket frames of the template's dirty values.
 */
public final class ShapeTicks implements Scenarios {
   @Override
   public void cases(final Cases c) throws Exception {
      slimes(c);
      magmaAndSulfur(c);
      puffers(c);
      phantoms(c);
      armorStands(c);
      interactions(c);
      clouds(c);
      shulkers(c);
      shulkerPeek(c);
      shulkerTeleport(c);
      itemFrames(c);
      paintings(c);
      knots(c);
      if (has("CUSHION")) {
         cushions(c);
      }
   }

   /** Stone from x -12..12 and z -12..12 at y 63: the mobs stand at y 64. */
   private static void floor(final Cases c) {
      c.fill(-12, 63, -12, 12, 63, 12, Blocks.STONE.defaultBlockState());
   }

   /** A mob on the floor, with its non-default data (a template: packets are encoded at spawn). */
   private static Entity mob(final Cases c, final String field, final double x, final double y, final double z, final Object... data) throws Exception {
      Entity e = c.create(field);
      e.snapTo(x, y, z, 0.0F, 0.0F);
      for (int i = 0; i < data.length; i += 2) {
         set(e, (String)data[i], data[i + 1]);
      }
      return e;
   }

   private static void slimes(final Cases c) throws Exception {
      // sizes 1 (default), 4, 2 (changed to 3, then 1 mid-case) and 6
      c.begin("slime-sizes", 40);
      floor(c);
      c.spawn(0, mob(c, "SLIME", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "SLIME", -4.5, 64.0, -10.5, "ID_SIZE", 4), 0);
      Entity grows = mob(c, "SLIME", 2.5, 64.0, -10.5, "ID_SIZE", 2);
      c.spawn(0, grows, 0);
      c.spawn(0, mob(c, "SLIME", 4.5, 64.0, 6.5, "ID_SIZE", 6), 0);
      set(grows, "ID_SIZE", 3);
      sync(c, 12, grows);
      set(grows, "ID_SIZE", 1);
      sync(c, 24, grows);
      c.run();
   }

   private static void magmaAndSulfur(final Cases c) throws Exception {
      c.begin("magma-sulfur", 35);
      floor(c);
      c.spawn(0, mob(c, "MAGMA_CUBE", -10.5, 64.0, -10.5), 0);
      Entity magma = mob(c, "MAGMA_CUBE", -4.5, 64.0, -10.5, "ID_SIZE", 4);
      c.spawn(0, magma, 0);
      set(magma, "ID_SIZE", 2);
      sync(c, 15, magma);
      if (has("SULFUR_CUBE")) {
         Entity sulfur = mob(c, "SULFUR_CUBE", 2.5, 64.0, -10.5, "ID_SIZE", 2);
         c.spawn(0, sulfur, 0);
         set(sulfur, "ID_SIZE", 1);
         sync(c, 15, sulfur);
      }
      c.run();
   }

   private static void puffers(final Cases c) throws Exception {
      // state 0 (default), 1, 2, and one changed 0 -> 2 -> 1 -> 0 mid-case
      c.begin("pufferfish", 40);
      floor(c);
      c.spawn(0, mob(c, "PUFFERFISH", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "PUFFERFISH", -6.5, 64.0, -10.5, "PUFF_STATE", 1), 0);
      c.spawn(0, mob(c, "PUFFERFISH", -2.5, 64.0, -10.5, "PUFF_STATE", 2), 0);
      Entity puffs = mob(c, "PUFFERFISH", 2.5, 64.0, -10.5);
      c.spawn(0, puffs, 0);
      set(puffs, "PUFF_STATE", 2);
      sync(c, 10, puffs);
      set(puffs, "PUFF_STATE", 1);
      sync(c, 20, puffs);
      set(puffs, "PUFF_STATE", 0);
      sync(c, 30, puffs);
      c.run();
      // in a pool from the first tick: the eye height of the fluid test is the constructor's (state 0)
      c.begin("pufferfish-pool", 25);
      floor(c);
      c.fill(8, 64, 8, 11, 66, 11, Blocks.WATER.defaultBlockState());
      c.spawn(0, mob(c, "PUFFERFISH", 9.5, 64.6, 9.5), 0);
      c.spawn(0, mob(c, "PUFFERFISH", 10.5, 65.9, 10.5, "PUFF_STATE", 2), 0);
      c.run();
   }

   private static void phantoms(final Cases c) throws Exception {
      // sizes 0 (default), 3, 64 (the largest) and one changed 0 -> 5 -> 0 mid-case
      c.begin("phantom", 35);
      floor(c);
      c.spawn(0, mob(c, "PHANTOM", -10.5, 70.0, -10.5), 0);
      c.spawn(0, mob(c, "PHANTOM", -4.5, 70.0, -10.5, "ID_SIZE", 3), 0);
      c.spawn(0, mob(c, "PHANTOM", 8.5, 72.0, -8.5, "ID_SIZE", 64), 0);
      Entity sizes = mob(c, "PHANTOM", 0.5, 70.0, -10.5);
      c.spawn(0, sizes, 0);
      set(sizes, "ID_SIZE", 5);
      sync(c, 10, sizes);
      set(sizes, "ID_SIZE", 0);
      sync(c, 20, sizes);
      c.run();
   }

   private static void armorStands(final Cases c) throws Exception {
      // flags: 0 (default), 1 small, 16 marker, 17 small marker, 8 no base plate; one changed 0 -> 1 -> 16 -> 0
      c.begin("armor-stand", 40);
      floor(c);
      c.spawn(0, mob(c, "ARMOR_STAND", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "ARMOR_STAND", -6.5, 64.0, -10.5, "DATA_CLIENT_FLAGS", (byte)1), 0);
      c.spawn(0, mob(c, "ARMOR_STAND", -2.5, 64.0, -10.5, "DATA_CLIENT_FLAGS", (byte)16), 0);
      c.spawn(0, mob(c, "ARMOR_STAND", 1.5, 64.0, -10.5, "DATA_CLIENT_FLAGS", (byte)17), 0);
      c.spawn(0, mob(c, "ARMOR_STAND", 5.5, 64.0, -10.5, "DATA_CLIENT_FLAGS", (byte)8), 0);
      Entity flags = mob(c, "ARMOR_STAND", 9.5, 64.0, -10.5);
      c.spawn(0, flags, 0);
      set(flags, "DATA_CLIENT_FLAGS", (byte)1);
      sync(c, 10, flags);
      set(flags, "DATA_CLIENT_FLAGS", (byte)16);
      sync(c, 20, flags);
      set(flags, "DATA_CLIENT_FLAGS", (byte)0);
      sync(c, 30, flags);
      c.run();
   }

   private static void interactions(final Cases c) throws Exception {
      // width and height from data: defaults 1 x 1, 2 x 0.5, 0.25 x 3; one width 1 -> 3 and height 1 -> 0.5
      c.begin("interaction", 30);
      floor(c);
      c.spawn(0, mob(c, "INTERACTION", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "INTERACTION", -7.5, 64.0, -10.5, "DATA_WIDTH_ID", 2.0F, "DATA_HEIGHT_ID", 0.5F), 0);
      c.spawn(0, mob(c, "INTERACTION", -4.5, 64.0, -10.5, "DATA_WIDTH_ID", 0.25F, "DATA_HEIGHT_ID", 3.0F), 0);
      Entity sized = mob(c, "INTERACTION", -1.5, 64.0, -10.5);
      c.spawn(0, sized, 0);
      set(sized, "DATA_WIDTH_ID", 3.0F);
      sync(c, 10, sized);
      set(sized, "DATA_HEIGHT_ID", 0.5F);
      sync(c, 20, sized);
      c.run();
   }

   private static void clouds(final Cases c) throws Exception {
      // radius 3 (default), 0.5, 8, 16; one radius 3 -> 1.5 -> 0.25 mid-case
      c.begin("area-effect-cloud", 30);
      floor(c);
      c.spawn(0, mob(c, "AREA_EFFECT_CLOUD", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "AREA_EFFECT_CLOUD", -4.5, 64.0, -10.5, "DATA_RADIUS", 0.5F), 0);
      c.spawn(0, mob(c, "AREA_EFFECT_CLOUD", 2.5, 64.0, -10.5, "DATA_RADIUS", 8.0F), 0);
      c.spawn(0, mob(c, "AREA_EFFECT_CLOUD", 8.5, 64.0, 8.5, "DATA_RADIUS", 16.0F), 0);
      Entity radius = mob(c, "AREA_EFFECT_CLOUD", -1.5, 64.0, 4.5);
      c.spawn(0, radius, 0);
      set(radius, "DATA_RADIUS", 1.5F);
      sync(c, 10, radius);
      set(radius, "DATA_RADIUS", 0.25F);
      sync(c, 20, radius);
      c.run();
   }

   private static void shulkers(final Cases c) throws Exception {
      // attach faces down (default), north, up; one changed north -> east -> down mid-case (peek 0)
      c.begin("shulker", 30);
      floor(c);
      c.spawn(0, mob(c, "SHULKER", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "SHULKER", -6.5, 64.0, -10.5, "DATA_ATTACH_FACE_ID", Direction.NORTH), 0);
      c.spawn(0, mob(c, "SHULKER", -2.5, 64.0, -10.5, "DATA_ATTACH_FACE_ID", Direction.UP), 0);
      Entity face = mob(c, "SHULKER", 1.5, 64.0, -10.5, "DATA_ATTACH_FACE_ID", Direction.NORTH);
      c.spawn(0, face, 0);
      set(face, "DATA_ATTACH_FACE_ID", Direction.EAST);
      sync(c, 10, face);
      set(face, "DATA_ATTACH_FACE_ID", Direction.DOWN);
      sync(c, 20, face);
      c.run();
   }

   /** The lid animated by the synched peek: open, half open, closed (down); open at spawn (up and down,
    * down also gets a half-open lid mid-case); a north lid opened and turned east while open. */
   private static void shulkerPeek(final Cases c) throws Exception {
      c.begin("shulker-peek", 70);
      floor(c);
      Entity down = mob(c, "SHULKER", -10.5, 64.0, -10.5);
      c.spawn(0, down, 0);
      set(down, "DATA_PEEK_ID", (byte)100);
      sync(c, 5, down);
      set(down, "DATA_PEEK_ID", (byte)30);
      sync(c, 30, down);
      set(down, "DATA_PEEK_ID", (byte)0);
      sync(c, 45, down);
      c.spawn(0, mob(c, "SHULKER", -6.5, 64.0, -10.5, "DATA_ATTACH_FACE_ID", Direction.UP, "DATA_PEEK_ID", (byte)100), 0);
      Entity open = mob(c, "SHULKER", -2.5, 64.0, -10.5, "DATA_PEEK_ID", (byte)100);
      c.spawn(0, open, 0);
      set(open, "DATA_PEEK_ID", (byte)50);
      sync(c, 20, open);
      Entity turns = mob(c, "SHULKER", 1.5, 64.0, -10.5, "DATA_ATTACH_FACE_ID", Direction.NORTH);
      c.spawn(0, turns, 0);
      set(turns, "DATA_PEEK_ID", (byte)100);
      sync(c, 10, turns);
      set(turns, "DATA_ATTACH_FACE_ID", Direction.EAST);
      sync(c, 25, turns);
      set(turns, "DATA_PEEK_ID", (byte)0);
      sync(c, 40, turns);
      c.run();
   }

   /** A shulker teleported to another block while open (its lid resets; the box follows it), one to an
    * off-centre position, which the client's setPos snaps to the block centre. */
   private static void shulkerTeleport(final Cases c) throws Exception {
      c.begin("shulker-teleport", 50);
      floor(c);
      Entity moved = mob(c, "SHULKER", -6.5, 64.0, -6.5, "DATA_PEEK_ID", (byte)100);
      c.spawn(0, moved, 0);
      c.frame(20, ClientboundTeleportEntityPacket.teleport(moved.getId(), new PositionMoveRotation(new Vec3(1.5, 64.0, -6.5), Vec3.ZERO, 0.0F, 0.0F), Set.of(), false));
      Entity snapped = mob(c, "SHULKER", -10.5, 64.0, 6.5, "DATA_ATTACH_FACE_ID", Direction.NORTH);
      c.spawn(0, snapped, 0);
      set(snapped, "DATA_PEEK_ID", (byte)100);
      sync(c, 10, snapped);
      c.frame(25, ClientboundTeleportEntityPacket.teleport(snapped.getId(), new PositionMoveRotation(new Vec3(6.3, 64.0, -2.2), Vec3.ZERO, 0.0F, 0.0F), Set.of(), false));
      c.run();
   }

   /** The hanging entity of TYPE on the block POS facing D, with the add packet's direction data. */
   private static Entity hanging(final Cases c, final String field, final BlockPos pos, final Direction d) throws Exception {
      // the id comes from a template of the type (Cases hands out ids); the entity is built as the server does
      Entity id = c.create(field);
      Entity e;
      if (field.equals("GLOW_ITEM_FRAME")) {
         e = new GlowItemFrame(c.rig().level, pos, d);
      } else {
         e = new ItemFrame(c.rig().level, pos, d);
      }
      e.setId(id.getId());
      return e;
   }

   private static void itemFrames(final Cases c) throws Exception {
      // six facings without and with a map (ItemFrame and GlowItemFrame); the first frame gets a map
      // at tick 10 and loses it at 20; a north frame turns up at 15
      c.begin("item-frames", 30);
      floor(c);
      Direction[] dirs = Direction.values();
      List<Entity> frames = new ArrayList<>();
      for (int i = 0; i < dirs.length; i++) {
         Entity bare = hanging(c, "ITEM_FRAME", new BlockPos(-10 + 3 * i, 66, -10), dirs[i]);
         frames.add(bare);
         c.spawn(0, bare, dirs[i].get3DDataValue());
         Entity mapped = hanging(c, "ITEM_FRAME", new BlockPos(-10 + 3 * i, 66, -4), dirs[i]);
         set(mapped, "DATA_ITEM", map(1 + i));
         c.spawn(0, mapped, dirs[i].get3DDataValue());
         Entity glow = hanging(c, "GLOW_ITEM_FRAME", new BlockPos(-10 + 3 * i, 66, 2), dirs[i]);
         if (i % 2 == 0) {
            set(glow, "DATA_ITEM", map(10 + i));
         }
         c.spawn(0, glow, dirs[i].get3DDataValue());
      }
      Entity first = frames.get(0);
      set(first, "DATA_ITEM", map(20));
      sync(c, 10, first);
      set(first, "DATA_ITEM", ItemStack.EMPTY);
      sync(c, 20, first);
      Entity north = frames.get(2);
      set(north, "DATA_DIRECTION", Direction.UP);
      sync(c, 15, north);
      c.run();
   }

   private static void paintings(final Cases c) throws Exception {
      // one painting per distinct size among the variants (up to eight), facings cycling through the
      // four horizontal ones; the first one turns and changes its variant mid-case
      c.begin("painting", 30);
      floor(c);
      List<Holder<PaintingVariant>> variants = new ArrayList<>(c.rig().level.registryAccess().lookupOrThrow(Registries.PAINTING_VARIANT).listElements().toList());
      Set<String> sizes = new HashSet<>();
      List<Holder<PaintingVariant>> chosen = new ArrayList<>();
      for (Holder<PaintingVariant> v : variants) {
         if (sizes.add(v.value().width() + "x" + v.value().height()) && chosen.size() < 8) {
            chosen.add(v);
         }
      }
      Direction[] horizontal = {Direction.NORTH, Direction.EAST, Direction.SOUTH, Direction.WEST};
      List<Entity> paintings = new ArrayList<>();
      for (int k = 0; k < chosen.size(); k++) {
         Direction d = horizontal[k % 4];
         BlockPos pos = new BlockPos(-12 + 5 * (k % 5), 66, k < 5 ? -6 : 6);
         Entity p = new Painting(c.rig().level, pos, d, chosen.get(k));
         p.setId(c.create("PAINTING").getId());
         paintings.add(p);
         c.spawn(0, p, d.get3DDataValue());
      }
      Entity turns = paintings.get(0);
      set(turns, "DATA_DIRECTION", Direction.EAST);
      sync(c, 10, turns);
      set(turns, "DATA_PAINTING_VARIANT_ID", variants.get(variants.size() - 1));
      sync(c, 20, turns);
      c.run();
   }

   private static void knots(final Cases c) throws Exception {
      c.begin("leash-knot", 20);
      floor(c);
      for (int i = 0; i < 3; i++) {
         Entity knot = new LeashFenceKnotEntity(c.rig().level, new BlockPos(-8 + 4 * i, 64, -8));
         knot.setId(c.create("LEASH_KNOT").getId());
         c.spawn(0, knot, 0);
      }
      c.run();
   }

   private static void cushions(final Cases c) throws Exception {
      // 26.3: centred on a block, off the block centre, at a fractional height; the colour changes mid-case
      c.begin("cushion", 25);
      floor(c);
      c.spawn(0, mob(c, "CUSHION", -10.5, 64.0, -10.5), 0);
      c.spawn(0, mob(c, "CUSHION", 2.25, 64.0, -1.5), 0);
      Entity colour = mob(c, "CUSHION", 6.0, 64.9, 3.7);
      c.spawn(0, colour, 0);
      set(colour, "DATA_COLOR", DyeColor.RED);
      sync(c, 10, colour);
      c.run();
   }

   private static boolean has(final String field) {
      try {
         Cases.entityType(field);
         return true;
      } catch (Exception e) {
         return false;
      }
   }

   private static ItemStack map(final int id) {
      ItemStack stack = new ItemStack(Items.FILLED_MAP);
      stack.set(DataComponents.MAP_ID, new MapId(id));
      return stack;
   }

   /** Sets a synched value of the entity (the field of its class or a superclass). */
   @SuppressWarnings("unchecked")
   private static void set(final Entity e, final String field, final Object value) throws Exception {
      for (Class<?> c = e.getClass(); c != null; c = c.getSuperclass()) {
         try {
            Field f = c.getDeclaredField(field);
            f.setAccessible(true);
            e.getEntityData().set((EntityDataAccessor<Object>)f.get(null), value);
            return;
         } catch (NoSuchFieldException x) {
         }
      }
      throw new IllegalStateException("no synched field " + field + " in " + e.getClass());
   }

   /** The entity's changed values as a frame at TICK (nothing when none changed). */
   private static void sync(final Cases c, final int tick, final Entity e) {
      List<SynchedEntityData.DataValue<?>> dirty = e.getEntityData().packDirty();
      if (dirty != null) {
         c.frame(tick, new ClientboundSetEntityDataPacket(e.getId(), dirty));
      }
   }
}
