# golem-proto

Every packet of Minecraft 26.1.2 / 26.2 / 26.3 (protocols 775 / 776 / 777), read from the
unobfuscated sources (`STREAM_CODEC`s and every nested type), not from memory of older versions.

## API

```rust
use golem_proto::{decode_clientbound, decode_serverbound, Clientbound, Serverbound, State, Version, Wr};
use golem_proto::{cb, sb};

// server -> client: frame = varint packet id + body, exactly as the framing layer yields it
match decode_clientbound(State::Play, Version::V26_2, frame)? {
    Clientbound::Play(cb::CbPlayPacket::KeepAlive(p)) => {
        let mut w = Wr::new();
        Serverbound::Play(sb::SbPlayPacket::KeepAlive(sb::KeepAlive { id: p.id })).encode(Version::V26_2, &mut w)?;
        // w.buf is the serverbound frame
    }
    _ => {}
}
```

* `sb` — serverbound packets, one struct per vanilla packet class, fields mirroring the Java
  record; per-state enums `SbHandshakePacket`, `SbStatusPacket`, `SbLoginPacket`,
  `SbConfigurationPacket`, `SbPlayPacket` and the umbrella `Serverbound`. `encode` is byte-exact;
  `decode` exists for diffing recordings.
* `cb` — clientbound packets: `CbStatusPacket`, `CbLoginPacket`, `CbConfigurationPacket`,
  `CbPlayPacket<'a>` and `Clientbound<'a>`. Decoding is strict (an unconsumed byte is an error).
  Every clientbound packet also has `encode`.
  * `cb::chunk` — `LevelChunkWithLight`, `LightUpdate`, `ChunksBiomes` borrow from the frame;
    `sections(PaletteLayout)` walks paletted containers without copying (`Paletted::unpack`).
  * `cb::entity_data` — all `EntityDataSerializer`s in each version's id order.
  * `cb::commands` — the command tree with every argument parser and its properties.
* `codec` — the `StreamCodec` twin: trait `C` plus `VarInt`, `Opt`, `List`, `Map`, `HolderC`, ...
  and the `pk!` / `en!` / `dispatch!` macros all packets are built from.
* `types` — nested values (`Vec3`, `LpVec3`, `GameProfile`, chat signatures, `BlockHit`, ...).
* `item` — item stacks/components from `golem-item`; particles, slot and recipe displays.
* `audit` — strict decode + re-encode audit over tapes / live traffic.

Registry-backed values are raw network ids (`i32`); text components are NBT (`golem::nbt::Tag`).
The enum variant sets are checked at compile time against `golem::version`'s generated id enums.

## Verification

* `cargo test -p golem-proto` — needs no Java:
  * `tests/golden.rs`: `golden/<ver>.txt` (see `golden/README.md`) — every packet of every
    version, round-tripped through the real game's codecs; plus `golden/<ver>.txt.constructed`,
    packets the game built with its own constructors from raw doubles.
  * `tests/tapes.rs`: every frame of every tape under `lab/tapes` (recorded vanilla client).
* `golden/regen.sh` — regenerate the golden files with the real game (Java, via `heavy`).
* `golden/live.sh <ver>` — start the vanilla server, log in with `examples/live_session.rs`
  (our own codecs end to end), stay 30 s, audit every frame, stop the server.
* `examples/tape_audit.rs` — per-packet report over tapes.

`COVERAGE.md` lists every packet with its golden / real-traffic counts.

## Layout differences between versions

26.1.2 → 26.2
* `login_finished` (login) gains a session UUID.
* `login` (play) gains `onlineMode` before `enforcesSecureChat`.
* `set_player_team` parameters reordered (names first; visibility, collision, optional team
  color, options last); the color was a `ChatFormatting` ordinal, now an optional `TeamColor`.
* serverbound `spectate_entity` (entity id) replaced by `spectator_action` (optional id).
* New geyser particles; `command_argument_type` id 16 renamed `color` → `team_color`.

26.2 → 26.3
* Bit sets in composite codecs are byte arrays instead of long arrays: light masks
  (`level_chunk_with_light`, `light_update`) and the partial `FilterMask` of `player_chat`.
* `move_entity_pos` / `_pos_rot`: varint "properties" (on-ground bit + step count) followed by a
  linear or stepped `VecDelta`; `move_entity_rot`: on-ground flag moved before the rotations.
* `entity_position_sync`: `PositionPath` (linear or stepped) + rotations, no delta movement.
* `level_particles`: particle first, per-axis max speed, varint count, randomization type.
* `explode` gains `playSound`. `update_advancements`: tree position moved out of `DisplayInfo`
  to after each advancement (always present).
* Spawn info (`login`, `respawn`): game type as varint, previous game type as optional varint
  (was two bytes, -1 = none).
* serverbound `accept_teleportation` echoes position and rotation; `sign_update` sends the lines
  before the text slot; `player_action` gains `CHANGE_DESTROY_DIRECTION` at ordinal 1 (later
  ordinals shift); `swing` replaced by parameterless `punch`.
* Slot display `tag` is a holder set instead of a tag name. `animate` action ids renumbered.
* New: `add_transient_block`, `post_effects` (configuration + play), `swing_animation`, entity
  data serializer `dye_color`, command argument types `context_float_provider`,
  `context_int_provider`, `slot_source`, `feature`, `swing_animation`.
* The global block-state palette is 16 bits wide (35 723 states); it was 15 bits before.
