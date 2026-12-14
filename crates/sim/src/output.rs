//! Things the simulation wants sent, in the exact order vanilla calls `connection.send`.
//! The integration layer turns these into packets.

use crate::input::Input;

/// `ServerboundPlayerCommandPacket.Action`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    StopSleeping,
    StartSprinting,
    StopSprinting,
    StartRidingJump,
    StopRidingJump,
    OpenInventory,
    StartFallFlying,
}

/// One outbound packet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Out {
    /// `ServerboundMovePlayerPacket.Pos`
    MovePos { x: f64, y: f64, z: f64, on_ground: bool, horizontal_collision: bool },
    /// `ServerboundMovePlayerPacket.PosRot`
    MovePosRot { x: f64, y: f64, z: f64, y_rot: f32, x_rot: f32, on_ground: bool, horizontal_collision: bool },
    /// `ServerboundMovePlayerPacket.Rot`
    MoveRot { y_rot: f32, x_rot: f32, on_ground: bool, horizontal_collision: bool },
    /// `ServerboundMovePlayerPacket.StatusOnly`
    MoveStatusOnly { on_ground: bool, horizontal_collision: bool },
    /// `ServerboundPlayerInputPacket`
    PlayerInput(Input),
    /// `ServerboundPlayerCommandPacket(player, action, data)`
    PlayerCommand { action: PlayerCommand, data: i32 },
    /// `ServerboundAcceptTeleportationPacket` (26.1.x / 26.2: id only, followed by a `MovePosRot`)
    AcceptTeleportation { id: i32 },
    /// `ServerboundAcceptTeleportationPacket` as of 26.3, which carries the resulting position
    /// and rotation itself (no separate move packet is sent).
    AcceptTeleportationAt { id: i32, x: f64, y: f64, z: f64, y_rot: f32, x_rot: f32 },
    /// `ServerboundPlayerAbilitiesPacket` (only the flying flag is encoded)
    PlayerAbilities { flying: bool },
    /// `ServerboundMoveVehiclePacket`
    MoveVehicle { x: f64, y: f64, z: f64, y_rot: f32, x_rot: f32, on_ground: bool },
    /// `ServerboundPaddleBoatPacket`
    PaddleBoat { left: bool, right: bool },
}
