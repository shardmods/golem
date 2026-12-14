package igolden;

import igolden.GenInteract.Case;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.UUID;
import java.util.function.BiConsumer;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientboundSetPassengersPacket;
import net.minecraft.server.level.ServerEntity;
import net.minecraft.util.Mth;
import net.minecraft.world.entity.AgeableMob;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.entity.EquipmentSlot;
import net.minecraft.world.entity.Leashable;
import net.minecraft.world.entity.LivingEntity;
import net.minecraft.world.entity.Mob;
import net.minecraft.world.entity.TamableAnimal;
import net.minecraft.world.entity.animal.Animal;
import net.minecraft.world.entity.decoration.ArmorStand;
import net.minecraft.world.entity.decoration.ItemFrame;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.DyeColor;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.EntityHitResult;
import net.minecraft.world.phys.Vec3;

/**
 * Entity interaction cases (kind 2 = right-click with an EntityHitResult, kind 3 = left-click).
 *
 * Every case builds its entities the way a server sends them: a "server" copy of each entity is
 * created and configured (tamed, saddled, baby, leashed to the rig player, ...), its pairing packets
 * come from the real {@code ServerEntity.sendPairingData} (add entity, entity data, attributes,
 * equipment, passengers, leash link), and those packets are handled by the real
 * {@code ClientPacketListener}, which creates the client's entity. The same frames go into the golden
 * file so the Rust replay builds its entity from them.
 */
final class EntityCases {
   static final double EX = GenInteract.TX + 0.5, EY = GenInteract.TY, EZ = GenInteract.TZ + 0.5;
   static final int FIRST_ID = 100;

   /** One entity of a case. */
   static final class Ent {
      final EntityType<?> type;
      final String label;
      final BiConsumer<Entity, Player> cfg;
      /** Index of the entity this one rides (-1: none). */
      int rides = -1;
      /** Index of the entity holding this one's lead (-1: none). */
      int leashedTo = -1;

      Ent(final EntityType<?> type, final String label, final BiConsumer<Entity, Player> cfg) {
         this.type = type;
         this.label = label;
         this.cfg = cfg;
      }
   }

   /** A configuration of the target entity. */
   /** `rider`: a second entity riding the target, or (`leashedToTarget`) standing next to it on the target's lead. */
   record Variant(String label, BiConsumer<Entity, Player> cfg, EntityType<?> rider, boolean leashedToTarget) {
      Variant(final String label, final BiConsumer<Entity, Player> cfg) {
         this(label, cfg, null, false);
      }

      Variant(final String label, final BiConsumer<Entity, Player> cfg, final EntityType<?> rider) {
         this(label, cfg, rider, false);
      }
   }

   static final List<Entity> live = new ArrayList<>();

   // ---- the client side of a case ----

   static Entity create(final EntityType<?> type) {
      if (type == etype("item_frame") || type == etype("glow_item_frame")) {
         BlockPos pos = new BlockPos(GenInteract.TX, GenInteract.TY, GenInteract.TZ);
         return type == etype("item_frame")
            ? new ItemFrame(GenInteract.level, pos, Direction.NORTH)
            : new net.minecraft.world.entity.decoration.GlowItemFrame(GenInteract.level, pos, Direction.NORTH);
      }
      if (type == etype("leash_knot")) {
         return new net.minecraft.world.entity.decoration.LeashFenceKnotEntity(GenInteract.level, new BlockPos(GenInteract.TX, GenInteract.TY, GenInteract.TZ));
      }
      Entity e = type.create(GenInteract.level, EntitySpawnReason.LOAD);
      if (e == null) {
         throw new IllegalStateException("cannot create " + type);
      }
      e.snapTo(EX, EY, EZ, 180.0F, 0.0F);
      e.setYHeadRot(180.0F);
      if (e instanceof LivingEntity le) {
         le.setYBodyRot(180.0F);
      }
      return e;
   }

   static void startRiding(final Entity passenger, final Entity vehicle) {
      for (Method m : Entity.class.getMethods()) {
         if (m.getName().equals("startRiding") && m.getParameterCount() >= 2 && m.getParameterTypes()[0] == Entity.class) {
            Object[] args = new Object[m.getParameterCount()];
            args[0] = vehicle;
            for (int i = 1; i < args.length; i++) {
               args[i] = i == 1;
            }
            try {
               m.invoke(passenger, args);
               return;
            } catch (ReflectiveOperationException e) {
               throw new RuntimeException(e);
            }
         }
      }
      throw new IllegalStateException("no startRiding");
   }

   /** What a server sends for an entity: ServerEntity.sendPairingData on an allocated ServerEntity. */
   static void pairing(final Entity e, final List<Packet<?>> out) throws Exception {
      ServerEntity se = IRig.alloc(ServerEntity.class);
      IRig.set(se, ServerEntity.class, "entity", e);
      net.minecraft.network.protocol.game.VecDeltaCodec codec = new net.minecraft.network.protocol.game.VecDeltaCodec();
      codec.setBase(e.trackingPosition());
      IRig.set(se, ServerEntity.class, "positionCodec", codec);
      IRig.set(se, ServerEntity.class, "lastSentMovement", e.getDeltaMovement());
      IRig.set(se, ServerEntity.class, "lastSentYRot", (Object)Mth.packDegrees(e.getYRot()));
      IRig.set(se, ServerEntity.class, "lastSentXRot", (Object)Mth.packDegrees(e.getXRot()));
      IRig.set(se, ServerEntity.class, "lastSentYHeadRot", (Object)Mth.packDegrees(e.getYHeadRot()));
      IRig.set(se, ServerEntity.class, "trackedDataValues", e.getEntityData().getNonDefaultValues());
      IRig.set(se, ServerEntity.class, "lastPassengers", java.util.Collections.emptyList());
      Method send = null;
      for (Method m : ServerEntity.class.getMethods()) {
         if (m.getName().equals("sendPairingData")) {
            send = m;
         }
      }
      java.util.function.Consumer<Packet<?>> sink = out::add;
      send.invoke(se, null, sink);
   }

   /** Removes the previous case's entities and builds this case's; returns the frames the client handled. */
   @SuppressWarnings({"unchecked", "rawtypes"})
   static void reset(final Case c) throws Exception {
      for (Entity e : live) {
         GenInteract.level.removeEntity(e.getId(), Entity.RemovalReason.DISCARDED);
      }
      live.clear();
      c.entFrames.clear();
      if (c.ents.isEmpty()) {
         return;
      }
      // ClientPacketListener fields the entity handlers read (the rig allocates the listener)
      IRig.setOpt(GenInteract.rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "removedPlayerVehicleId", java.util.OptionalInt.empty());
      IRig.setOpt(GenInteract.rig.listener, net.minecraft.client.multiplayer.ClientPacketListener.class, "seenPlayers", new java.util.HashMap<>());
      // the "server" entities
      List<Entity> server = new ArrayList<>();
      for (int i = 0; i < c.ents.size(); i++) {
         Ent spec = c.ents.get(i);
         Entity e = create(spec.type);
         e.setId(FIRST_ID + i);
         e.setUUID(new UUID(0x656E74697479L, FIRST_ID + i));
         server.add(e);
      }
      for (int i = 0; i < c.ents.size(); i++) {
         Ent spec = c.ents.get(i);
         if (spec.rides >= 0) {
            startRiding(server.get(i), server.get(spec.rides));
         }
      }
      for (int i = 0; i < c.ents.size(); i++) {
         c.ents.get(i).cfg.accept(server.get(i), GenInteract.player);
      }
      for (int i = 0; i < c.ents.size(); i++) {
         Ent spec = c.ents.get(i);
         if (spec.leashedTo >= 0) {
            Entity e = server.get(i);
            e.snapTo(EX + 1.5, EY, EZ + 0.5, 180.0F, 0.0F);
            ((Leashable)e).setLeashedTo(server.get(spec.leashedTo), false);
         }
      }
      List<Packet<?>> packets = new ArrayList<>();
      for (Entity e : server) {
         pairing(e, packets);
      }
      for (Entity e : server) {
         if (!e.getPassengers().isEmpty()) {
            packets.add(new ClientboundSetPassengersPacket(e));
         }
      }
      for (Entity e : server) {
         // the server copy only existed to produce packets
         for (Entity p : new ArrayList<>(e.getPassengers())) {
            p.stopRiding();
         }
      }
      for (Packet<?> p : packets) {
         ((Packet)p).handle(GenInteract.rig.listener);
         c.entFrames.add(GenInteract.encodeClientbound(p));
      }
      for (int i = 0; i < c.ents.size(); i++) {
         Entity e = GenInteract.level.getEntity(FIRST_ID + i);
         if (e == null) {
            throw new IllegalStateException("client did not add " + c.ents.get(i).type);
         }
         live.add(e);
      }
      // aim: the player stands in front of the target's north face, looking south at it
      Entity target = live.get(0);
      AABB bb = target.getBoundingBox();
      double hx = c.hitFracX, hy = bb.minY + (bb.maxY - bb.minY) * c.hitFrac;
      c.lx = bb.minX + (bb.maxX - bb.minX) * hx;
      c.ly = hy;
      c.lz = bb.minZ;
      c.x = target.getX();
      c.y = EY;
      c.z = bb.minZ - 1.2;
      c.yRot = 0.0F;
      c.xRot = 0.0F;
      c.targetId = target.getId();
   }

   static EntityHitResult hit(final Case c) {
      return new EntityHitResult(live.get(0), new Vec3(c.lx, c.ly, c.lz));
   }

   // ---- the case set ----

   static Item item(final String path) {
      return Cases.item(path);
   }

   /** Calls the first method named `name` taking `args.length` parameters, declared anywhere up the class chain. */
   static Object callAny(final Object o, final String name, final Object... args) {
      for (Class<?> k = o.getClass(); k != null; k = k.getSuperclass()) {
         for (Method m : k.getDeclaredMethods()) {
            if (m.getName().equals(name) && m.getParameterCount() == args.length) {
               try {
                  m.setAccessible(true);
                  return m.invoke(o, args);
               } catch (ReflectiveOperationException e) {
                  throw new RuntimeException(e);
               }
            }
         }
      }
      throw new IllegalStateException("no method " + name + " on " + o.getClass());
   }

   /** The enum constant `name` of a nested enum type `owner$enumName`. */
   @SuppressWarnings({"unchecked", "rawtypes"})
   static Object enumConst(final Class<?> owner, final String enumName, final String name) {
      for (Class<?> c : owner.getDeclaredClasses()) {
         if (c.getSimpleName().equals(enumName)) {
            return Enum.valueOf((Class)c, name);
         }
      }
      throw new IllegalStateException("no enum " + enumName);
   }

   static EntityType<?> etype(final String path) {
      return BuiltInRegistries.ENTITY_TYPE.getValue(net.minecraft.resources.Identifier.withDefaultNamespace(path));
   }

   static ItemStack stack(final String path) {
      Item i = item(path);
      return i == null ? ItemStack.EMPTY : new ItemStack(i);
   }

   static boolean wantType(final EntityType<?> type, final Entity e) {
      String only = Cases.ONLY;
      if (only == null) {
         return true;
      }
      for (Class<?> k = e.getClass(); k != null; k = k.getSuperclass()) {
         if (k.getSimpleName().equals(only)) {
            return true;
         }
      }
      return false;
   }

   static List<Variant> variants(final Entity probe) {
      List<Variant> out = new ArrayList<>();
      out.add(new Variant("plain", (e, p) -> {}));
      if (probe instanceof Mob m) {
         m.setBaby(true);
         if (m.isBaby()) {
            out.add(new Variant("baby", (e, p) -> ((Mob)e).setBaby(true)));
         }
         m.setBaby(false);
      }
      if (probe instanceof TamableAnimal) {
         out.add(new Variant("tamed_mine", (e, p) -> {
            ((TamableAnimal)e).setTame(true, false);
            ((TamableAnimal)e).setOwner(p);
         }));
         out.add(new Variant("tamed_other", (e, p) -> {
            ((TamableAnimal)e).setTame(true, false);
            ((TamableAnimal)e).setOwnerReference(net.minecraft.world.entity.EntityReference.of(new UUID(0x6F74686572L, 7L)));
         }));
         out.add(new Variant("sitting_mine", (e, p) -> {
            ((TamableAnimal)e).setTame(true, false);
            ((TamableAnimal)e).setOwner(p);
            ((TamableAnimal)e).setOrderedToSit(true);
            ((TamableAnimal)e).setInSittingPose(true);
         }));
         out.add(new Variant("tamed_mine_hurt", (e, p) -> {
            ((TamableAnimal)e).setTame(true, false);
            ((TamableAnimal)e).setOwner(p);
            ((LivingEntity)e).setHealth(1.0F);
         }));
      }
      if (probe instanceof net.minecraft.world.entity.animal.equine.AbstractHorse) {
         out.add(new Variant("tamed", (e, p) -> ((net.minecraft.world.entity.animal.equine.AbstractHorse)e).setTamed(true)));
         out.add(new Variant("tamed_saddled", (e, p) -> {
            ((net.minecraft.world.entity.animal.equine.AbstractHorse)e).setTamed(true);
            ((Mob)e).setItemSlot(EquipmentSlot.SADDLE, new ItemStack(item("saddle")));
         }));
         out.add(new Variant("saddled", (e, p) -> ((Mob)e).setItemSlot(EquipmentSlot.SADDLE, new ItemStack(item("saddle")))));
         out.add(new Variant("tamed_ridden", (e, p) -> ((net.minecraft.world.entity.animal.equine.AbstractHorse)e).setTamed(true), etype("zombie")));
         if (probe instanceof net.minecraft.world.entity.animal.equine.AbstractChestedHorse) {
            out.add(new Variant("tamed_chested", (e, p) -> {
               ((net.minecraft.world.entity.animal.equine.AbstractHorse)e).setTamed(true);
               ((net.minecraft.world.entity.animal.equine.AbstractChestedHorse)e).setChest(true);
            }));
         }
         out.add(new Variant("tamed_armoured", (e, p) -> {
            ((net.minecraft.world.entity.animal.equine.AbstractHorse)e).setTamed(true);
            ItemStack armour = probe instanceof net.minecraft.world.entity.animal.equine.Llama ? new ItemStack(item("red_carpet")) : new ItemStack(item("iron_horse_armor"));
            ((Mob)e).setItemSlot(EquipmentSlot.BODY, armour);
         }));
      } else if (probe instanceof Mob m && m.isEquippableInSlot(new ItemStack(item("saddle")), EquipmentSlot.SADDLE)) {
         out.add(new Variant("saddled", (e, p) -> ((Mob)e).setItemSlot(EquipmentSlot.SADDLE, new ItemStack(item("saddle")))));
         out.add(new Variant("saddled_ridden", (e, p) -> ((Mob)e).setItemSlot(EquipmentSlot.SADDLE, new ItemStack(item("saddle"))), etype("zombie")));
      }
      if (probe.getClass().getSimpleName().equals("HappyGhast")) {
         out.add(new Variant("harnessed", (e, p) -> ((Mob)e).setItemSlot(EquipmentSlot.BODY, stack("white_harness"))));
      }
      if (probe instanceof net.minecraft.world.entity.animal.wolf.Wolf) {
         out.add(new Variant("tamed_mine_armoured", (e, p) -> {
            ((TamableAnimal)e).setTame(true, false);
            ((TamableAnimal)e).setOwner(p);
            ((Mob)e).setItemSlot(EquipmentSlot.BODY, new ItemStack(item("wolf_armor")));
         }));
      }
      if (probe instanceof net.minecraft.world.entity.animal.sheep.Sheep) {
         out.add(new Variant("sheared", (e, p) -> ((net.minecraft.world.entity.animal.sheep.Sheep)e).setSheared(true)));
         out.add(new Variant("red", (e, p) -> ((net.minecraft.world.entity.animal.sheep.Sheep)e).setColor(DyeColor.RED)));
      }
      if (probe instanceof Leashable l && probe instanceof Mob && l.canBeLeashed()) {
         out.add(new Variant("leashed", (e, p) -> ((Leashable)e).setLeashedTo(p, false)));
      }
      if (probe instanceof net.minecraft.world.entity.vehicle.boat.AbstractBoat || probe instanceof net.minecraft.world.entity.vehicle.minecart.AbstractMinecart) {
         out.add(new Variant("ridden", (e, p) -> {}, etype("zombie")));
      }
      if (probe instanceof ArmorStand) {
         out.add(new Variant("dressed", (e, p) -> {
            LivingEntity le = (LivingEntity)e;
            le.setItemSlot(EquipmentSlot.HEAD, new ItemStack(item("iron_helmet")));
            le.setItemSlot(EquipmentSlot.CHEST, new ItemStack(item("iron_chestplate")));
            le.setItemSlot(EquipmentSlot.LEGS, new ItemStack(item("iron_leggings")));
            le.setItemSlot(EquipmentSlot.FEET, new ItemStack(item("iron_boots")));
         }));
         out.add(new Variant("arms", (e, p) -> {
            ((ArmorStand)e).setShowArms(true);
            ((LivingEntity)e).setItemSlot(EquipmentSlot.MAINHAND, new ItemStack(item("iron_sword")));
         }));
         out.add(new Variant("small", (e, p) -> {
            IRig.call(e, ArmorStand.class, "setSmall", new Class<?>[]{boolean.class}, true);
            ((LivingEntity)e).setItemSlot(EquipmentSlot.HEAD, new ItemStack(item("iron_helmet")));
         }));
      }
      if (probe instanceof ItemFrame) {
         out.add(new Variant("holding", (e, p) -> ((ItemFrame)e).setItem(new ItemStack(item("diamond")), false)));
      }
      if (probe instanceof LivingEntity le && !(probe instanceof ArmorStand)) {
         // hurt: half its health (feeding, healing)
         out.add(new Variant("hurt", (e, p) -> ((LivingEntity)e).setHealth(Math.max(1.0F, ((LivingEntity)e).getMaxHealth() / 2.0F))));
      }
      if (probe instanceof net.minecraft.world.entity.vehicle.boat.AbstractBoat) {
         out.add(new Variant("leashed", (e, p) -> ((Leashable)e).setLeashedTo(p, false)));
      }
      if (probe instanceof Mob && probe instanceof Leashable) {
         // holds the lead of a pig standing next to it (shears cut it)
         out.add(new Variant("leash_holder", (e, p) -> {}, etype("pig"), true));
      }
      switch (probe.getClass().getSimpleName()) {
         case "MushroomCow" -> {
            out.add(new Variant("brown", (e, p) -> callAny(e, "setVariant", enumConst(net.minecraft.world.entity.animal.cow.MushroomCow.class, "Variant", "BROWN"))));
         }
         case "Allay" -> {
            out.add(new Variant("holding", (e, p) -> ((LivingEntity)e).setItemSlot(EquipmentSlot.MAINHAND, new ItemStack(item("diamond")))));
            out.add(new Variant("dancing", (e, p) -> callAny(e, "setDancing", true)));
         }
         case "Panda" -> out.add(new Variant("on_back", (e, p) -> callAny(e, "setOnBack", true)));
         case "Armadillo" -> out.add(new Variant("scared", (e, p) -> callAny(e, "switchToState", enumConst(net.minecraft.world.entity.animal.armadillo.Armadillo.class, "ArmadilloState", "SCARED"))));
         case "Piglin" -> {
            out.add(new Variant("dancing", (e, p) -> callAny(e, "setDancing", true)));
            out.add(new Variant("admiring", (e, p) -> ((LivingEntity)e).setItemSlot(EquipmentSlot.OFFHAND, new ItemStack(item("gold_ingot")))));
         }
         case "SnowGolem" -> out.add(new Variant("no_pumpkin", (e, p) -> callAny(e, "setPumpkin", false)));
         case "Bogged" -> out.add(new Variant("sheared", (e, p) -> callAny(e, "setSheared", true)));
         case "Ocelot" -> out.add(new Variant("trusting", (e, p) -> callAny(e, "setTrusting", true)));
         case "Interaction" -> out.add(new Variant("response", (e, p) -> callAny(e, "setResponse", true)));
         case "Wolf" -> {
            out.add(new Variant("tamed_mine_blue", (e, p) -> {
               ((TamableAnimal)e).setTame(true, false);
               ((TamableAnimal)e).setOwner(p);
               callAny(e, "setCollarColor", DyeColor.BLUE);
            }));
            out.add(new Variant("sitting_mine_damaged_armour", (e, p) -> {
               ((TamableAnimal)e).setTame(true, false);
               ((TamableAnimal)e).setOwner(p);
               ((TamableAnimal)e).setInSittingPose(true);
               ItemStack armour = new ItemStack(item("wolf_armor"));
               armour.setDamageValue(10);
               ((Mob)e).setItemSlot(EquipmentSlot.BODY, armour);
            }));
         }
         case "CopperGolem" -> out.add(new Variant("holding", (e, p) -> ((LivingEntity)e).setItemSlot(EquipmentSlot.MAINHAND, new ItemStack(item("diamond")))));
         case "Sheep" -> out.add(new Variant("sheared_red", (e, p) -> {
            ((net.minecraft.world.entity.animal.sheep.Sheep)e).setSheared(true);
            ((net.minecraft.world.entity.animal.sheep.Sheep)e).setColor(DyeColor.RED);
         }));
         default -> {
         }
      }
      return out;
   }

   /** The items a type reacts to: its first food items plus per-class extras. */
   static List<Item> typeItems(final EntityType<?> type, final Entity probe) {
      LinkedHashSet<Item> out = new LinkedHashSet<>();
      if (probe instanceof Animal a) {
         int n = 0;
         for (Item i : BuiltInRegistries.ITEM) {
            if (n < 2 && a.isFood(new ItemStack(i))) {
               out.add(i);
               n++;
            }
         }
      }
      java.util.Optional<?> egg = net.minecraft.world.item.SpawnEggItem.byId(type);
      if (egg.isPresent()) {
         out.add((Item)((net.minecraft.core.Holder<?>)egg.get()).value());
      }
      String[] extra = switch (probe.getClass().getSimpleName()) {
         case "Parrot" -> new String[]{"wheat_seeds", "cookie"};
         case "Wolf" -> new String[]{"beef", "red_dye"};
         case "Cat", "Ocelot" -> new String[]{"cod", "red_dye"};
         case "Fox" -> new String[]{"sweet_berries"};
         case "Panda" -> new String[]{"bamboo"};
         case "Turtle" -> new String[]{"seagrass"};
         case "Allay" -> new String[]{"diamond", "amethyst_shard"};
         case "Piglin" -> new String[]{"gold_ingot"};
         case "Goat", "Cow" -> new String[]{"bucket", "bowl", "flower_pot"};
         case "Frog" -> new String[]{"slime_ball"};
         case "Tadpole", "Axolotl" -> new String[]{"water_bucket", "tropical_fish_bucket"};
         case "IronGolem" -> new String[]{"iron_ingot"};
         case "SnowGolem" -> new String[]{"shears"};
         case "Creeper" -> new String[]{"flint_and_steel", "fire_charge"};
         case "Armadillo" -> new String[]{"brush", "spider_eye"};
         case "Sniffer" -> new String[]{"torchflower_seeds"};
         case "Llama", "TraderLlama" -> new String[]{"hay_block", "red_carpet", "chest"};
         case "Horse", "Donkey", "Mule", "SkeletonHorse", "ZombieHorse", "Camel", "CamelHusk" -> new String[]{"golden_apple", "sugar", "hay_block", "golden_carrot", "apple", "chest", "iron_horse_armor"};
         case "Strider" -> new String[]{"warped_fungus"};
         case "Hoglin" -> new String[]{"crimson_fungus"};
         case "Villager", "WanderingTrader" -> new String[]{"emerald"};
         case "ZombieVillager" -> new String[]{"golden_apple"};

         case "Chicken" -> new String[]{"wheat_seeds"};
         case "Dolphin" -> new String[]{"cod"};
         case "HappyGhast" -> new String[]{"snowball", "white_harness"};
         case "CopperGolem" -> new String[]{"honeycomb", "iron_axe"};
         case "Bogged" -> new String[]{"shears"};
         case "ArmorStand" -> new String[]{"iron_helmet", "iron_chestplate", "iron_sword", "carved_pumpkin", "elytra"};
         case "ItemFrame", "GlowItemFrame" -> new String[]{"diamond", "filled_map"};
         case "MinecartFurnace" -> new String[]{"coal", "charcoal"};
         case "Sheep" -> new String[]{"blue_dye", "white_dye"};
         case "MushroomCow" -> new String[]{"bowl", "dandelion", "shears", "bucket"};
         case "Bee" -> new String[]{"wither_rose", "open_eyeblossom", "dandelion"};
         case "SulfurCube" -> new String[]{"cobblestone", "bucket", "slime_ball"};
         case "Nautilus", "ZombieNautilus" -> new String[]{"pufferfish_bucket", "cod", "saddle"};
         default -> new String[0];
      };
      for (String s : extra) {
         Item i = item(s);
         if (i != null) {
            out.add(i);
         }
      }
      out.remove(null);
      return new ArrayList<>(out);
   }

   static final String[] GENERIC = {
      "name_tag", "lead", "shears", "bucket", "water_bucket", "saddle", "iron_horse_armor", "white_carpet", "chest", "bone", "wheat", "red_dye",
      "glass_bottle", "bowl", "brush", "pig_spawn_egg", "flint_and_steel", "iron_ingot", "golden_apple", "stone", "wolf_armor", "white_harness",
      "diamond_helmet", "iron_sword", "milk_bucket", "carrot_on_a_stick", "honeycomb", "apple", "golden_dandelion", "blue_dye", "armadillo_scute",
      "wheat_seeds", "hay_block", "gold_ingot"
   };

   static Case base(final int kind, final int mode, final EntityType<?> type, final Variant v) {
      Case c = new Case();
      c.kind = kind;
      c.mode = mode;
      c.block(0, -1, 0, Blocks.STONE.defaultBlockState());
      if (type == etype("leash_knot")) {
         c.block(0, 0, 0, Blocks.OAK_FENCE.defaultBlockState());
      }
      if (type == etype("item_frame") || type == etype("glow_item_frame")) {
         // the frame hangs on the north face of the block south of it
         c.block(0, 0, 1, Blocks.STONE.defaultBlockState());
      }
      Ent target = new Ent(type, v.label(), v.cfg());
      c.ents.add(target);
      if (v.rider() != null) {
         Ent rider = new Ent(v.rider(), v.leashedToTarget() ? "leashed" : "rider", (e, p) -> {});
         if (v.leashedToTarget()) {
            rider.leashedTo = 0;
         } else {
            rider.rides = 0;
         }
         c.ents.add(rider);
      }
      c.label = BuiltInRegistries.ENTITY_TYPE.getKey(type).getPath() + "/" + v.label();
      return c;
   }

   static void entities(final List<Case> out) {
      for (EntityType<?> type : BuiltInRegistries.ENTITY_TYPE) {
         if (type == etype("player") || type == etype("painting")) {
            continue;
         }
         Entity probe;
         try {
            probe = create(type);
         } catch (Throwable t) {
            continue;
         }
         if (!probe.isPickable() && !(probe instanceof net.minecraft.world.entity.Interaction)) {
            continue;
         }
         if (!wantType(type, probe)) {
            continue;
         }
         List<Variant> variants = variants(probe);
         List<Item> own = typeItems(type, probe);
         List<Item> all = new ArrayList<>();
         all.add(null);
         all.addAll(own);
         for (String g : GENERIC) {
            Item i = item(g);
            if (i != null && !all.contains(i)) {
               all.add(i);
            }
         }
         Item food0 = own.isEmpty() ? item("wheat") : own.get(0);
         List<Item> small = new ArrayList<>(java.util.Arrays.asList(null, food0, item("lead"), item("shears"), item("saddle"), item("name_tag"), item("bucket"), item("chest")));
         boolean stand = probe instanceof ArmorStand;
         double[] heights = stand ? new double[]{0.05, 0.3, 0.55, 0.75, 0.95} : new double[]{0.5};
         for (Variant v : variants) {
            for (double h : heights) {
               // survival, main hand: every item (the name tag both plain and named)
               for (Item i : all) {
                  Case c = base(2, 0, type, v);
                  c.main = i;
                  c.hitFrac = h;
                  out.add(c);
                  if (i == item("name_tag")) {
                     Case n = base(2, 0, type, v);
                     n.main = i;
                     n.mainNamed = true;
                     n.hitFrac = h;
                     out.add(n);
                  }
               }
               if (stand) {
                  continue;
               }
               // sneaking
               for (Item i : small) {
                  Case c = base(2, 0, type, v);
                  c.main = i;
                  c.shift = true;
                  out.add(c);
               }
               // creative
               for (Item i : all) {
                  if (i == null || own.contains(i) || i == item("lead") || i == item("name_tag") || i == item("bucket") || i == item("water_bucket") || i == item("shears") || i == item("saddle") || i == item("bone")) {
                     Case c = base(2, 1, type, v);
                     c.main = i;
                     c.mainNamed = i == item("name_tag");
                     out.add(c);
                  }
               }
               // off hand only; a block in the main hand with the item in the off hand
               for (Item i : small) {
                  if (i == null) {
                     continue;
                  }
                  Case c = base(2, 0, type, v);
                  c.off = i;
                  out.add(c);
                  Case d = base(2, 0, type, v);
                  d.main = item("stone");
                  d.off = i;
                  out.add(d);
               }
               // a stack of two of the food
               Case two = base(2, 0, type, v);
               two.main = food0;
               two.mainCount = 2;
               out.add(two);
               // adventure, spectator
               for (Item i : new Item[]{null, food0, item("lead")}) {
                  Case c = base(2, 2, type, v);
                  c.main = i;
                  out.add(c);
               }
               for (Item i : new Item[]{null, food0}) {
                  Case c = base(2, 3, type, v);
                  c.main = i;
                  out.add(c);
               }
               // attack it (empty hand and a sword), survival and creative
               if (v.label().equals("plain")) {
                  for (int mode : new int[]{0, 1}) {
                     for (Item i : new Item[]{null, item("iron_sword")}) {
                        Case c = base(3, mode, type, v);
                        c.main = i;
                        out.add(c);
                     }
                  }
               }
            }
         }
         // the probe is not in any level; nothing to clean up
      }
   }
}
