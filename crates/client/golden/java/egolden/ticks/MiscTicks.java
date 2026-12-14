package egolden.ticks;

import java.lang.reflect.Field;
import java.util.List;
import net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket;
import net.minecraft.network.syncher.EntityDataAccessor;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.entity.projectile.FireworkRocketEntity;
import net.minecraft.world.entity.projectile.FishingHook;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.item.Items;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.phys.Vec3;

/**
 * Client ticks of FireworkRocketEntity (not attached), EyeOfEnder, FishingHook and ExperienceOrb.
 * The orb cases stay out of lava (the client's random); the hook cases out of its bobbing ticks
 * (the entity's own random, unseeded in vanilla): a water case ends on the tick it enters the water.
 * See golem's remote/misc.rs.
 */
public final class MiscTicks implements Scenarios {
   /** The local player's entity id (Rig.newPlayer: setId(1)): the owner of the hooks. */
   static final int PLAYER_ID = 1;

   @Override
   public void cases(final Cases c) throws Exception {
      // an eye of ender flies on and keeps its height
      c.begin("eye-flight", 40);
      c.spawn(0, at(c.create("EYE_OF_ENDER"), 0.5, 70.0, 0.5, new Vec3(0.3, 0.1, 0.2)), 0);
      c.run();
      // into still water with a downward heading: the water pushes it (fluid interaction)
      c.begin("eye-water", 30);
      c.fill(-3, 60, -3, 6, 60, 3, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 6, 64, 3, Blocks.WATER.defaultBlockState());
      c.spawn(0, at(c.create("EYE_OF_ENDER"), 0.5, 66.0, 0.5, new Vec3(0.1, -0.3, 0.05)), 0);
      c.run();
      // a rocket flying up and across, not shot at an angle: it accelerates every tick
      c.begin("rocket-flight", 40);
      c.spawn(0, at(c.create("FIREWORK_ROCKET"), 0.5, 70.0, 0.5, new Vec3(0.02, 0.05, 0.01)), 0);
      c.run();
      // shot at an angle: no acceleration, the velocity only turns towards its movement
      c.begin("rocket-angle", 30);
      FireworkRocketEntity angled = new FireworkRocketEntity(c.rig().level, new ItemStack(Items.FIREWORK_ROCKET), 0.5, 70.0, 0.5, true);
      angled.setId(c.create("ITEM").getId());
      angled.setDeltaMovement(new Vec3(0.4, 0.1, 0.2));
      c.spawn(0, angled, 0);
      c.run();
      // flying into a stone wall: horizontal collision, then the full acceleration against it
      c.begin("rocket-wall", 30);
      c.fill(6, 62, -4, 6, 75, 4, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("FIREWORK_ROCKET"), 0.5, 70.0, 0.5, new Vec3(0.5, 0.0, 0.05)), 0);
      c.run();
      // into a honey block: the block it hits runs its entityInside on the rocket (the hit test)
      c.begin("rocket-honey", 30);
      c.fill(6, 62, -4, 6, 75, 4, Blocks.HONEY_BLOCK.defaultBlockState());
      c.spawn(0, at(c.create("FIREWORK_ROCKET"), 0.5, 70.0, 0.5, new Vec3(0.5, 0.0, 0.05)), 0);
      c.run();
      // through a water column
      c.begin("rocket-water", 30);
      c.fill(-3, 60, -3, 12, 60, 3, Blocks.STONE.defaultBlockState());
      c.fill(3, 61, -3, 12, 64, 3, Blocks.WATER.defaultBlockState());
      c.spawn(0, at(c.create("FIREWORK_ROCKET"), 0.5, 62.0, 0.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.run();
      // an experience orb falls onto stone, bounces (the velocity flips at 0.4) and comes to rest
      c.begin("orb-fall", 60);
      c.fill(-3, 63, -3, 6, 63, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("EXPERIENCE_ORB"), 0.5, 70.0, 0.5, new Vec3(0.1, 0.0, 0.05)), 0);
      c.run();
      // falls into a pool: the underwater movement, then floats on the surface
      c.begin("orb-water", 60);
      c.fill(-3, 60, -3, 6, 60, 3, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 6, 64, 3, Blocks.WATER.defaultBlockState());
      c.spawn(0, at(c.create("EXPERIENCE_ORB"), 0.5, 68.0, 0.5, new Vec3(0.05, 0.0, 0.0)), 0);
      c.run();
      // slides on ice (the block friction of the block below)
      c.begin("orb-ice", 60);
      c.fill(-3, 63, -3, 6, 63, 3, Blocks.ICE.defaultBlockState());
      c.spawn(0, at(c.create("EXPERIENCE_ORB"), -2.5, 64.0, 0.5, new Vec3(0.3, 0.0, 0.0)), 0);
      c.run();
      // the local player is in the level: a nearby orb follows it (followNearbyPlayer)
      c.begin("orb-follow", 60);
      c.fill(-30, 99, -30, -18, 99, -18, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("EXPERIENCE_ORB"), -20.5, 101.5, -24.5, new Vec3(0.0, 0.0, 0.0)), 0);
      c.run();
      // an orb that rests on the ground until its lifetime (6000 ticks of age) runs out
      c.begin("orb-lifetime", 6003);
      c.fill(-3, 63, -3, 6, 63, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("EXPERIENCE_ORB"), 0.5, 64.5, 0.5, Vec3.ZERO), 0);
      c.run();
      // a hook thrown by the local player flies on, drops and lands on stone
      c.begin("hook-flight", 100);
      c.fill(-3, 62, -3, 12, 62, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("FISHING_BOBBER"), 0.5, 70.0, 0.5, new Vec3(0.4, 0.2, 0.1)), PLAYER_ID);
      c.run();
      // a hook into a stone wall: the flight stops at the wall (the move is normalized to the distance)
      c.begin("hook-wall", 60);
      c.fill(6, 62, -4, 6, 75, 4, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("FISHING_BOBBER"), 0.5, 70.0, 0.5, new Vec3(0.8, 0.1, 0.0)), PLAYER_ID);
      c.run();
      // a hook that lands and stays: its ground ticks count to the 1200 that discard it
      c.begin("hook-ground", 1210);
      c.fill(-3, 62, -3, 6, 62, 3, Blocks.STONE.defaultBlockState());
      c.spawn(0, at(c.create("FISHING_BOBBER"), 0.5, 66.0, 0.5, new Vec3(0.1, -0.2, 0.0)), PLAYER_ID);
      c.run();
      // a hook that gets a bite in the air: the synched biting drops it (syncronizedRandom, seeded per tick)
      c.begin("hook-bite-air", 40);
      c.fill(-3, 62, -3, 12, 62, 3, Blocks.STONE.defaultBlockState());
      FishingHook bite = (FishingHook) at(c.create("FISHING_BOBBER"), 0.5, 70.0, 0.5, new Vec3(0.2, 0.0, 0.1));
      c.spawn(0, bite, PLAYER_ID);
      // the bite arrives after tick 0, whose seed (game time 0 on both sides: the harness advances no level
      // time) is the one the bite draws from; later ticks reseed from the level time, which golem advances
      setData(c, 1, bite, "DATA_BITING", true);
      c.run();
      // a hook that is hooked to an item (synched DATA_HOOKED_ENTITY = id + 1 from tick 6): it stops, then
      // stays at the item's getY(0.8)
      c.begin("hook-hooked", 60);
      c.fill(-3, 62, -3, 12, 62, 3, Blocks.STONE.defaultBlockState());
      ItemEntity item = (ItemEntity) at(c.create("ITEM"), 3.5, 63.0, 0.5, Vec3.ZERO);
      item.setItem(new ItemStack(Items.COBBLESTONE, 3));
      c.spawn(0, item, 0);
      FishingHook hooked = (FishingHook) at(c.create("FISHING_BOBBER"), 0.5, 70.0, 0.5, new Vec3(0.15, -0.1, 0.0));
      c.spawn(0, hooked, PLAYER_ID);
      setData(c, 6, hooked, "DATA_HOOKED_ENTITY", item.getId() + 1);
      c.run();
      // a hook into a water pool: the tick it enters the water (no bobbing ticks: see the class comment)
      c.begin("hook-enter-water", WATER_ENTRY_TICKS);
      c.fill(-3, 60, -3, 6, 60, 3, Blocks.STONE.defaultBlockState());
      c.fill(-3, 61, -3, 6, 64, 3, Blocks.WATER.defaultBlockState());
      c.spawn(0, at(c.create("FISHING_BOBBER"), 0.5, 70.0, 0.5, new Vec3(0.0, 0.0, 0.0)), PLAYER_ID);
      c.run();
   }

   /** The tick count of the water entry case (the hook enters at a tick, the case ends on the next). */
   static final int WATER_ENTRY_TICKS = 25;

   /** The template entity moved to a position with a delta movement (the server's add packet carries both). */
   static Entity at(final Entity e, final double x, final double y, final double z, final Vec3 delta) {
      e.snapTo(x, y, z, 0.0F, 0.0F);
      e.setDeltaMovement(delta);
      return e;
    }

   /** A synched-data update of one hook field, handled before tick TICK (a clientbound SetEntityData). */
   @SuppressWarnings("unchecked")
   static void setData(final Cases c, final int tick, final Entity e, final String field, final Object value) throws Exception {
      Field f = FishingHook.class.getDeclaredField(field);
      f.setAccessible(true);
      EntityDataAccessor<Object> acc = (EntityDataAccessor<Object>) f.get(null);
      c.frame(tick, new ClientboundSetEntityDataPacket(e.getId(), List.of(SynchedEntityData.DataValue.create(acc, value))));
   }
}
