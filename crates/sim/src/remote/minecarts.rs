//! Sim side of `crates/client/src/entities/remote/minecarts.rs`: `AbstractMinecart` and subclasses (`Minecart`, chest / furnace / hopper / TNT / spawner / command block minecarts) while no local player controls them.

#[allow(unused_imports)]
use crate::player::{Body, LocalPlayer, MoverType, RemoteTraits};
#[allow(unused_imports)]
use crate::world::World;

impl RemoteTraits {
    /// `AbstractMinecart` on the client. Only `pushed_by_fluid` (`Entity.isPushedByFluid()`: true, not overridden) is read by the
    /// client tick; `getAirDrag()` is 0.95F, `getDefaultGravity()` is only used by the server's `applyGravity`.
    pub const MINECART: RemoteTraits = RemoteTraits { gravity: 0.04, air_drag: 0.95, server_and_client: false, falling_block: false, pushed_by_fluid: true, bubble: crate::player::BubbleRule::Entity };
}

impl LocalPlayer {
    /// The end of `AbstractMinecart.tick()` on the client, after `behavior.tick()`: `updateFluidInteraction()`, then `isInLava()`
    /// (`lavaIgnite()`: fire is not modelled client side; `lavaHurt()` runs on the server only) with `fallDistance *= 0.5`, and
    /// `firstTick = false`. `isInLava()` reads the `firstTick` of before this tick.
    pub fn minecart_tick_tail<W: World>(&mut self, w: &W) {
        debug_assert!(self.body == Body::Remote);
        self.update_fluid_interaction(w);
        if self.is_in_lava() {
            self.fall_distance *= 0.5;
        }
        self.first_tick = false;
    }
}
