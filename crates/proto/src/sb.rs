//! Serverbound (client → server) packets for every protocol state.
//!
//! Each struct mirrors the vanilla packet class; `encode` writes exactly the bytes the
//! vanilla `STREAM_CODEC` writes. `decode` exists so recorded real-client traffic can be
//! pretty-printed and diffed.

use crate::codec::*;
use crate::item::{HashedStack, UntrustedOptStack};
use crate::types::*;
use crate::{dispatch, en, pk};
use golem::version::*;
use golem::wire::{BlockPos, Rd, Res, Wr};

// ───────────────────────────── handshake / status / login ─────────────────────────────

en!(ClientIntent { Status = 1, Login = 2, Transfer = 3 });
pk!(
    /// `ClientIntentionPacket`.
    Intention { protocol_version: VarInt, host_name: String, port: U16AsI32, intention: ClientIntent }
);
pk!(StatusRequest {});
pk!(PingRequest { time: i64 });

pk!(
    /// `ServerboundHelloPacket`.
    Hello { name: String, profile_id: Uuid }
);
pk!(
    /// `ServerboundKeyPacket`.
    Key { key_bytes: Bytes, encrypted_challenge: Bytes }
);
/// `ServerboundCustomQueryAnswerPacket`: `None` = "not understood" (what vanilla always sends).
#[derive(Clone, Debug, PartialEq)]
pub struct CustomQueryAnswer {
    pub transaction_id: i32,
    pub payload: Option<Vec<u8>>,
}
impl C for CustomQueryAnswer {
    type T = Self;
    fn dec(r: &mut Rd, _v: Version) -> Res<Self> {
        let transaction_id = r.varint()?;
        let payload = if r.bool()? { Some(r.rest().to_vec()) } else { None };
        Ok(CustomQueryAnswer { transaction_id, payload })
    }
    fn enc(t: &Self, w: &mut Wr, _v: Version) {
        w.varint(t.transaction_id);
        match &t.payload {
            Some(p) => {
                w.bool(true);
                w.raw(p)
            }
            None => w.bool(false),
        }
    }
}
pk!(LoginAcknowledged {});
pk!(
    /// `ServerboundCookieResponsePacket`.
    CookieResponse { key: String, payload: Opt<Bytes> }
);

// ───────────────────────────── common (configuration + play) ─────────────────────────────

pk!(
    /// `ServerboundClientInformationPacket`.
    ClientInformationPacket { information: ClientInformation }
);

/// `ServerboundCustomPayloadPacket`. Vanilla only knows `minecraft:brand`; everything else
/// is a discarded payload (whose bytes vanilla never writes, but mods do).
#[derive(Clone, Debug, PartialEq)]
pub enum CustomPayload {
    Brand(String),
    Other { id: String, data: Vec<u8> },
}
impl CustomPayload {
    pub const BRAND_ID: &'static str = "minecraft:brand";
    pub fn id(&self) -> &str {
        match self {
            CustomPayload::Brand(_) => Self::BRAND_ID,
            CustomPayload::Other { id, .. } => id,
        }
    }
}
impl C for CustomPayload {
    type T = Self;
    fn dec(r: &mut Rd, _v: Version) -> Res<Self> {
        let id = r.str()?;
        if id == Self::BRAND_ID {
            Ok(CustomPayload::Brand(r.str()?.to_owned()))
        } else {
            Ok(CustomPayload::Other { id: id.to_owned(), data: r.rest().to_vec() })
        }
    }
    fn enc(t: &Self, w: &mut Wr, _v: Version) {
        match t {
            CustomPayload::Brand(b) => {
                w.str(Self::BRAND_ID);
                w.str(b)
            }
            CustomPayload::Other { id, data } => {
                w.str(id);
                w.raw(data)
            }
        }
    }
}

pk!(KeepAlive { id: i64 });
pk!(Pong { id: I32 });
en!(ResourcePackAction {
    SuccessfullyLoaded = 0, Declined = 1, FailedDownload = 2, Accepted = 3,
    Downloaded = 4, InvalidUrl = 5, FailedReload = 6, Discarded = 7,
});
pk!(ResourcePack { id: Uuid, action: ResourcePackAction });
pk!(
    /// `ServerboundCustomClickActionPacket`: the payload is a length-prefixed optional tag.
    CustomClickAction { id: String, payload: LenPrefixed<OptNbt> }
);

// ───────────────────────────── configuration ─────────────────────────────

pk!(FinishConfiguration {});
pk!(SelectKnownPacks { known_packs: List<KnownPack> });
pk!(AcceptCodeOfConduct {});

// ───────────────────────────── play ─────────────────────────────

/// `ServerboundAcceptTeleportationPacket`. 26.3 echoes the accepted position and rotation.
#[derive(Clone, Debug, PartialEq)]
pub struct AcceptTeleportation {
    pub id: i32,
    /// 26.3+ only (ignored before): x, y, z, yRot, xRot.
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub y_rot: f32,
    pub x_rot: f32,
}
impl AcceptTeleportation {
    pub fn new(id: i32) -> Self {
        AcceptTeleportation { id, x: 0.0, y: 0.0, z: 0.0, y_rot: 0.0, x_rot: 0.0 }
    }
}
impl C for AcceptTeleportation {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let mut p = Self::new(r.varint()?);
        if v >= Version::V26_3 {
            p.x = r.f64()?;
            p.y = r.f64()?;
            p.z = r.f64()?;
            p.y_rot = r.f32()?;
            p.x_rot = r.f32()?;
        }
        Ok(p)
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.varint(t.id);
        if v >= Version::V26_3 {
            w.f64(t.x);
            w.f64(t.y);
            w.f64(t.z);
            w.f32(t.y_rot);
            w.f32(t.x_rot);
        }
    }
}

pk!(Attack { entity_id: VarInt });
pk!(BlockEntityTagQuery { transaction_id: VarInt, pos: BlockPos });
pk!(
    /// `ServerboundSelectBundleItemPacket`.
    BundleItemSelected { slot_id: VarInt, selected_item_index: VarInt }
);
pk!(ChangeDifficulty { difficulty: Difficulty });
pk!(ChangeGameMode { mode: GameMode });
pk!(ChatAck { offset: VarInt });
pk!(ChatCommand { command: String });
pk!(ChatCommandSigned {
    command: String,
    timestamp: i64,
    salt: i64,
    argument_signatures: List<ArgumentSignature>,
    last_seen: LastSeenUpdate,
});
pk!(Chat { message: String, timestamp: i64, salt: i64, signature: Opt<MessageSignature>, last_seen: LastSeenUpdate });
pk!(ChatSessionUpdate { chat_session: ChatSessionData });
pk!(ChunkBatchReceived { desired_chunks_per_tick: f32 });
en!(ClientCommandAction { PerformRespawn = 0, RequestStats = 1, RequestGameruleValues = 2 });
pk!(ClientCommand { action: ClientCommandAction });
pk!(ClientTickEnd {});
pk!(CommandSuggestion { id: VarInt, command: String });
pk!(ConfigurationAcknowledged {});
pk!(ContainerButtonClick { container_id: VarInt, button_id: VarInt });
en!(ContainerInput { Pickup = 0, QuickMove = 1, Swap = 2, Clone = 3, Throw = 4, QuickCraft = 5, PickupAll = 6 });
pk!(ChangedSlot { slot: i16, stack: HashedStack });
pk!(ContainerClick {
    container_id: VarInt,
    state_id: VarInt,
    slot_num: i16,
    button_num: i8,
    input: ContainerInput,
    /// Wire order is the vanilla client's `Int2ObjectOpenHashMap` iteration order.
    changed_slots: List<ChangedSlot>,
    carried_item: HashedStack,
});
pk!(ContainerClose { container_id: VarInt });
pk!(ContainerSlotStateChanged { slot_id: VarInt, container_id: VarInt, new_state: bool });
pk!(
    /// Ids into `minecraft:debug_subscription`.
    DebugSubscriptionRequest { subscriptions: List<VarInt> }
);
pk!(EditBook { slot: VarInt, pages: List<String>, title: Opt<String> });
pk!(EntityTagQuery { transaction_id: VarInt, entity_id: VarInt });
pk!(
    /// `ServerboundInteractPacket`: `location` is relative to the entity and LP-quantised.
    Interact { entity_id: VarInt, hand: Hand, location: LpVec3, using_secondary_action: bool }
);
pk!(JigsawGenerate { pos: BlockPos, levels: VarInt, keep_jigsaws: bool });
pk!(LockDifficulty { locked: bool });

/// Flag bits of the `ServerboundMovePlayerPacket` family.
pub mod move_flags {
    pub const ON_GROUND: u8 = 1;
    pub const HORIZONTAL_COLLISION: u8 = 2;
    #[inline]
    pub fn pack(on_ground: bool, horizontal_collision: bool) -> u8 {
        on_ground as u8 | (horizontal_collision as u8) << 1
    }
}
pk!(MovePlayerPos { x: f64, y: f64, z: f64, flags: u8 });
pk!(MovePlayerPosRot { x: f64, y: f64, z: f64, y_rot: f32, x_rot: f32, flags: u8 });
pk!(MovePlayerRot { y_rot: f32, x_rot: f32, flags: u8 });
pk!(MovePlayerStatusOnly { flags: u8 });
pk!(MoveVehicle { position: Vec3, y_rot: f32, x_rot: f32, on_ground: bool });
pk!(PaddleBoat { left: bool, right: bool });
pk!(PickItemFromBlock { pos: BlockPos, include_data: bool });
pk!(PickItemFromEntity { id: VarInt, include_data: bool });
pk!(PlaceRecipe { container_id: VarInt, recipe: VarInt, use_max_items: bool });
pk!(
    /// `ServerboundPlayerAbilitiesPacket`: bit 1 (value 2) = flying.
    PlayerAbilities { flags: i8 }
);
impl PlayerAbilities {
    pub fn new(flying: bool) -> Self {
        PlayerAbilities { flags: if flying { 2 } else { 0 } }
    }
    pub fn is_flying(&self) -> bool {
        self.flags & 2 != 0
    }
}

/// `ServerboundPlayerActionPacket.Action`. 26.3 inserted `ChangeDestroyDirection` at ordinal 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlayerActionKind {
    StartDestroyBlock,
    /// 26.3+ only.
    ChangeDestroyDirection,
    AbortDestroyBlock,
    StopDestroyBlock,
    DropAllItems,
    DropItem,
    ReleaseUseItem,
    SwapItemWithOffhand,
    Stab,
}
impl PlayerActionKind {
    const NEW: [PlayerActionKind; 9] = [
        Self::StartDestroyBlock,
        Self::ChangeDestroyDirection,
        Self::AbortDestroyBlock,
        Self::StopDestroyBlock,
        Self::DropAllItems,
        Self::DropItem,
        Self::ReleaseUseItem,
        Self::SwapItemWithOffhand,
        Self::Stab,
    ];
    pub fn id(self, v: Version) -> Option<i32> {
        let i = Self::NEW.iter().position(|k| *k == self).unwrap() as i32;
        if v >= Version::V26_3 {
            Some(i)
        } else if self == Self::ChangeDestroyDirection {
            None
        } else if i == 0 {
            Some(0)
        } else {
            Some(i - 1)
        }
    }
    pub fn from_id(v: Version, id: i32) -> Option<Self> {
        let i = if v >= Version::V26_3 || id == 0 { id } else { id + 1 };
        Self::NEW.get(usize::try_from(i).ok()?).copied()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerAction {
    pub action: PlayerActionKind,
    pub pos: BlockPos,
    pub direction: Direction,
    pub sequence: i32,
}
impl C for PlayerAction {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let action = PlayerActionKind::from_id(v, r.varint()?).ok_or(golem::wire::WireError::Bad("bad player action"))?;
        let pos = r.block_pos()?;
        let direction = Direction::from_id(r.u8()? as i32).ok_or(golem::wire::WireError::Bad("bad direction"))?;
        Ok(PlayerAction { action, pos, direction, sequence: r.varint()? })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        // An action that does not exist in this version has no encoding; vanilla could never
        // produce it. Fall back to id 0 rather than panic.
        w.varint(t.action.id(v).unwrap_or(0));
        w.block_pos(t.pos);
        w.u8(t.direction as u8);
        w.varint(t.sequence);
    }
}

en!(PlayerCommandAction {
    StopSleeping = 0, StartSprinting = 1, StopSprinting = 2, StartRidingJump = 3,
    StopRidingJump = 4, OpenInventory = 5, StartFallFlying = 6,
});
pk!(PlayerCommand { id: VarInt, action: PlayerCommandAction, data: VarInt });

/// Bits of `Input` (`ServerboundPlayerInputPacket`).
pub mod input_flags {
    pub const FORWARD: u8 = 1;
    pub const BACKWARD: u8 = 2;
    pub const LEFT: u8 = 4;
    pub const RIGHT: u8 = 8;
    pub const JUMP: u8 = 16;
    pub const SHIFT: u8 = 32;
    pub const SPRINT: u8 = 64;
}
pk!(PlayerInput { flags: u8 });
pk!(PlayerLoaded {});
en!(RecipeBookType { Crafting = 0, Furnace = 1, BlastFurnace = 2, Smoker = 3 });
pk!(RecipeBookChangeSettings { book_type: RecipeBookType, is_open: bool, is_filtering: bool });
pk!(RecipeBookSeenRecipe { recipe: VarInt });
pk!(RenameItem { name: String });

/// `ServerboundSeenAdvancementsPacket`.
#[derive(Clone, Debug, PartialEq)]
pub enum SeenAdvancements {
    OpenedTab(String),
    ClosedScreen,
}
impl C for SeenAdvancements {
    type T = Self;
    fn dec(r: &mut Rd, _v: Version) -> Res<Self> {
        match r.varint()? {
            0 => Ok(SeenAdvancements::OpenedTab(r.str()?.to_owned())),
            1 => Ok(SeenAdvancements::ClosedScreen),
            _ => bad("bad seen advancements action"),
        }
    }
    fn enc(t: &Self, w: &mut Wr, _v: Version) {
        match t {
            SeenAdvancements::OpenedTab(tab) => {
                w.varint(0);
                w.str(tab)
            }
            SeenAdvancements::ClosedScreen => w.varint(1),
        }
    }
}

pk!(SelectTrade { item: VarInt });
pk!(
    /// Ids into `minecraft:mob_effect`.
    SetBeacon { primary: Opt<VarInt>, secondary: Opt<VarInt> }
);
pk!(SetCarriedItem { slot: i16 });
en!(CommandBlockMode { Sequence = 0, Auto = 1, Redstone = 2 });
pk!(
    /// `flags`: 1 track output, 2 conditional, 4 automatic.
    SetCommandBlock { pos: BlockPos, command: String, mode: CommandBlockMode, flags: i8 }
);
pk!(SetCommandMinecart { entity: VarInt, command: String, track_output: bool });
pk!(SetCreativeModeSlot { slot_num: i16, item_stack: UntrustedOptStack });
pk!(GameRuleEntry { game_rule: String, value: String });
pk!(SetGameRule { entries: List<GameRuleEntry> });
pk!(SetJigsawBlock {
    pos: BlockPos,
    name: String,
    target: String,
    pool: String,
    final_state: String,
    /// `rollable` or `aligned`.
    joint: String,
    selection_priority: VarInt,
    placement_priority: VarInt,
});
en!(StructureUpdateType { UpdateData = 0, SaveArea = 1, LoadArea = 2, ScanArea = 3 });
en!(StructureMode { Save = 0, Load = 1, Corner = 2, Data = 3 });
pk!(
    /// `flags`: 1 ignore entities, 2 show air, 4 show bounding box, 8 strict.
    SetStructureBlock {
        pos: BlockPos,
        update_type: StructureUpdateType,
        mode: StructureMode,
        name: String,
        offset: Fixed<3>,
        size: Fixed<3>,
        mirror: Mirror,
        rotation: Rotation,
        data: String,
        integrity: f32,
        seed: VarLong,
        flags: i8,
    }
);
en!(TestBlockMode { Start = 0, Log = 1, Fail = 2, Accept = 3 });
pk!(SetTestBlock { position: BlockPos, mode: TestBlockMode, message: String });

/// `ServerboundSignUpdatePacket`. Up to 26.2: pos, front flag, 4 lines. 26.3: pos, 4 lines,
/// slot id (1 = front).
#[derive(Clone, Debug, PartialEq)]
pub struct SignUpdate {
    pub pos: BlockPos,
    pub is_front_text: bool,
    pub lines: [String; 4],
}
impl C for SignUpdate {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let pos = r.block_pos()?;
        let lines = |r: &mut Rd| -> Res<[String; 4]> { Ok([r.string()?, r.string()?, r.string()?, r.string()?]) };
        if v >= Version::V26_3 {
            let lines = lines(r)?;
            let is_front_text = match r.varint()? {
                0 => false,
                1 => true,
                _ => return bad("bad sign text slot"),
            };
            Ok(SignUpdate { pos, is_front_text, lines })
        } else {
            let is_front_text = r.bool()?;
            Ok(SignUpdate { pos, is_front_text, lines: lines(r)? })
        }
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        w.block_pos(t.pos);
        if v < Version::V26_3 {
            w.bool(t.is_front_text);
        }
        for l in &t.lines {
            w.str(l);
        }
        if v >= Version::V26_3 {
            w.varint(t.is_front_text as i32);
        }
    }
}

pk!(
    /// 26.1 only (`ServerboundSpectateEntityPacket`).
    SpectateEntity { entity_id: VarInt }
);
pk!(
    /// 26.2+ (`ServerboundSpectatorActionPacket`).
    SpectatorAction { spectate_entity_id: OptVarInt }
);
pk!(
    /// Up to 26.2 (`ServerboundSwingPacket`).
    Swing { hand: Hand }
);
pk!(
    /// 26.3+ (`ServerboundPunchPacket`).
    Punch {}
);
pk!(TeleportToEntity { uuid: Uuid });
en!(TestInstanceAction { Init = 0, Query = 1, Set = 2, Reset = 3, Save = 4, Export = 5, Run = 6 });
pk!(TestInstanceBlockAction { pos: BlockPos, action: TestInstanceAction, data: TestInstanceData });
pk!(UseItemOn { hand: Hand, block_hit: BlockHit, sequence: VarInt });
pk!(UseItem { hand: Hand, sequence: VarInt, y_rot: f32, x_rot: f32 });

// ───────────────────────────── per-state dispatch ─────────────────────────────

dispatch!(
    /// Handshake state.
    SbHandshakePacket, SbHandshake { Intention(Intention) }
);
dispatch!(
    /// Status state.
    SbStatusPacket, SbStatus { StatusRequest(StatusRequest), PingRequest(PingRequest) }
);
dispatch!(
    /// Login state.
    SbLoginPacket, SbLogin {
        Hello(Hello),
        Key(Key),
        CustomQueryAnswer(CustomQueryAnswer),
        LoginAcknowledged(LoginAcknowledged),
        CookieResponse(CookieResponse),
    }
);
dispatch!(
    /// Configuration state.
    SbConfigurationPacket, SbConfiguration {
        ClientInformation(ClientInformationPacket),
        CookieResponse(CookieResponse),
        CustomPayload(CustomPayload),
        FinishConfiguration(FinishConfiguration),
        KeepAlive(KeepAlive),
        Pong(Pong),
        ResourcePack(ResourcePack),
        SelectKnownPacks(SelectKnownPacks),
        CustomClickAction(CustomClickAction),
        AcceptCodeOfConduct(AcceptCodeOfConduct),
    }
);
dispatch!(
    /// Play state.
    SbPlayPacket, SbPlay {
        AcceptTeleportation(AcceptTeleportation),
        Attack(Attack),
        BlockEntityTagQuery(BlockEntityTagQuery),
        BundleItemSelected(BundleItemSelected),
        ChangeDifficulty(ChangeDifficulty),
        ChangeGameMode(ChangeGameMode),
        ChatAck(ChatAck),
        ChatCommand(ChatCommand),
        ChatCommandSigned(ChatCommandSigned),
        Chat(Chat),
        ChatSessionUpdate(ChatSessionUpdate),
        ChunkBatchReceived(ChunkBatchReceived),
        ClientCommand(ClientCommand),
        ClientTickEnd(ClientTickEnd),
        ClientInformation(ClientInformationPacket),
        CommandSuggestion(CommandSuggestion),
        ConfigurationAcknowledged(ConfigurationAcknowledged),
        ContainerButtonClick(ContainerButtonClick),
        ContainerClick(ContainerClick),
        ContainerClose(ContainerClose),
        ContainerSlotStateChanged(ContainerSlotStateChanged),
        CookieResponse(CookieResponse),
        CustomPayload(CustomPayload),
        DebugSubscriptionRequest(DebugSubscriptionRequest),
        EditBook(EditBook),
        EntityTagQuery(EntityTagQuery),
        Interact(Interact),
        JigsawGenerate(JigsawGenerate),
        KeepAlive(KeepAlive),
        LockDifficulty(LockDifficulty),
        MovePlayerPos(MovePlayerPos),
        MovePlayerPosRot(MovePlayerPosRot),
        MovePlayerRot(MovePlayerRot),
        MovePlayerStatusOnly(MovePlayerStatusOnly),
        MoveVehicle(MoveVehicle),
        PaddleBoat(PaddleBoat),
        PickItemFromBlock(PickItemFromBlock),
        PickItemFromEntity(PickItemFromEntity),
        PingRequest(PingRequest),
        PlaceRecipe(PlaceRecipe),
        PlayerAbilities(PlayerAbilities),
        PlayerAction(PlayerAction),
        PlayerCommand(PlayerCommand),
        PlayerInput(PlayerInput),
        PlayerLoaded(PlayerLoaded),
        Pong(Pong),
        RecipeBookChangeSettings(RecipeBookChangeSettings),
        RecipeBookSeenRecipe(RecipeBookSeenRecipe),
        RenameItem(RenameItem),
        ResourcePack(ResourcePack),
        SeenAdvancements(SeenAdvancements),
        SelectTrade(SelectTrade),
        SetBeacon(SetBeacon),
        SetCarriedItem(SetCarriedItem),
        SetCommandBlock(SetCommandBlock),
        SetCommandMinecart(SetCommandMinecart),
        SetCreativeModeSlot(SetCreativeModeSlot),
        SetGameRule(SetGameRule),
        SetJigsawBlock(SetJigsawBlock),
        SetStructureBlock(SetStructureBlock),
        SetTestBlock(SetTestBlock),
        SignUpdate(SignUpdate),
        SpectateEntity(SpectateEntity),
        Swing(Swing),
        TeleportToEntity(TeleportToEntity),
        TestInstanceBlockAction(TestInstanceBlockAction),
        UseItemOn(UseItemOn),
        UseItem(UseItem),
        CustomClickAction(CustomClickAction),
        SpectatorAction(SpectatorAction),
        Punch(Punch),
    }
);

/// A serverbound packet of any state.
#[derive(Clone, Debug, PartialEq)]
pub enum Serverbound {
    Handshake(SbHandshakePacket),
    Status(SbStatusPacket),
    Login(SbLoginPacket),
    Configuration(SbConfigurationPacket),
    Play(SbPlayPacket),
}

/// Decode one serverbound frame (varint packet id + body), requiring full consumption.
pub fn decode_serverbound(state: crate::State, v: Version, frame: &[u8]) -> Res<Serverbound> {
    Ok(match state {
        crate::State::Handshake => Serverbound::Handshake(SbHandshakePacket::decode(v, frame)?),
        crate::State::Status => Serverbound::Status(SbStatusPacket::decode(v, frame)?),
        crate::State::Login => Serverbound::Login(SbLoginPacket::decode(v, frame)?),
        crate::State::Configuration => Serverbound::Configuration(SbConfigurationPacket::decode(v, frame)?),
        crate::State::Play => Serverbound::Play(SbPlayPacket::decode(v, frame)?),
    })
}

impl Serverbound {
    /// Append the frame (varint packet id + body) to `w`.
    pub fn encode(&self, v: Version, w: &mut Wr) -> Res<()> {
        match self {
            Serverbound::Handshake(p) => p.encode(v, w),
            Serverbound::Status(p) => p.encode(v, w),
            Serverbound::Login(p) => p.encode(v, w),
            Serverbound::Configuration(p) => p.encode(v, w),
            Serverbound::Play(p) => p.encode(v, w),
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Serverbound::Handshake(p) => p.kind().name(),
            Serverbound::Status(p) => p.kind().name(),
            Serverbound::Login(p) => p.kind().name(),
            Serverbound::Configuration(p) => p.kind().name(),
            Serverbound::Play(p) => p.kind().name(),
        }
    }
}
