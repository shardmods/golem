//! Sample instances of every packet, used to produce and check the golden files
//! (`golden/*.txt`): the samples are encoded here, pushed through the real game's codecs by
//! `golden/Oracle.java`, and the game's re-encoding plus field dump is what gets checked in.
#![doc(hidden)]

use crate::cb::{self, chunk, commands, entity_data as ed, CbConfigurationPacket as CC, CbLoginPacket as CL, CbPlayPacket as CP, CbStatusPacket as CS};
use crate::codec::{Either, Holder, HolderSet};
use crate::item::{HashedItem, HashedPatch, ItemCostValue, ItemStack, ItemStackTemplate, ParticleData, ParticleValue, PositionSource, RecipeDisplayValue as RD, SlotDisplayValue as SD, TrimPatternDirect};
use golem_item::{Component as DC, Kind, Patch, Value};
use crate::sb::{self, SbConfigurationPacket as SC, SbHandshakePacket as SH, SbLoginPacket as SL, SbPlayPacket as SP, SbStatusPacket as SS};
use crate::types::*;
use crate::{Clientbound, Serverbound, State};
use golem::nbt::Tag;
use golem::version::Version;
use golem::wire::{BlockPos, Wr};

/// One golden candidate.
pub struct Sample {
    pub state: State,
    /// `true` = serverbound (c2s).
    pub serverbound: bool,
    pub label: String,
    /// The encoded frame (varint id + body).
    pub frame: Vec<u8>,
}

pub fn state_name(s: State) -> &'static str {
    match s {
        State::Handshake => "handshake",
        State::Status => "status",
        State::Login => "login",
        State::Configuration => "configuration",
        State::Play => "play",
    }
}
pub fn parse_state(s: &str) -> Option<State> {
    Some(match s {
        "handshake" => State::Handshake,
        "status" => State::Status,
        "login" => State::Login,
        "configuration" => State::Configuration,
        "play" => State::Play,
        _ => return None,
    })
}

struct B {
    v: Version,
    out: Vec<Sample>,
    counts: std::collections::HashMap<String, usize>,
}
impl B {
    fn push(&mut self, state: State, serverbound: bool, name: &str, frame: Vec<u8>) {
        let n = self.counts.entry(format!("{}{}{}", state_name(state), serverbound, name)).or_insert(0);
        *n += 1;
        let label = format!("{}#{}", name.trim_start_matches("minecraft:"), n);
        self.out.push(Sample { state, serverbound, label, frame });
    }
    fn sb(&mut self, state: State, p: Serverbound) {
        let mut w = Wr::new();
        if p.encode(self.v, &mut w).is_ok() {
            self.push(state, true, p.name(), w.buf);
        }
    }
    fn cb(&mut self, state: State, p: Clientbound) {
        let mut w = Wr::new();
        if p.encode(self.v, &mut w).is_ok() {
            self.push(state, false, p.name(), w.buf);
        }
    }
    fn sp(&mut self, p: SP) {
        self.sb(State::Play, Serverbound::Play(p))
    }
    fn sc(&mut self, p: SC) {
        self.sb(State::Configuration, Serverbound::Configuration(p))
    }
    fn cp(&mut self, p: CP) {
        self.cb(State::Play, Clientbound::Play(p))
    }
    fn cc(&mut self, p: CC) {
        self.cb(State::Configuration, Clientbound::Configuration(p))
    }
    /// A clientbound play packet given as a hand-built body (for the borrowing packet types).
    fn cp_raw(&mut self, kind: golem::version::CbPlay, body: impl FnOnce(&mut Wr)) {
        if let Some(id) = kind.id(self.v.idx()) {
            let mut w = Wr::new();
            w.varint(id);
            body(&mut w);
            self.push(State::Play, false, kind.name(), w.buf);
        }
    }
}

fn s(x: &str) -> String {
    x.to_owned()
}
fn text(x: &str) -> Tag {
    Tag::String(x.to_owned())
}
fn styled(x: &str, color: &str) -> Tag {
    // Key order as the game's (hash-ordered) CompoundTag writes it.
    Tag::Compound(vec![(s("color"), Tag::String(s(color))), (s("text"), Tag::String(s(x)))])
}
fn style(color: &str) -> Tag {
    Tag::Compound(vec![(s("color"), Tag::String(s(color)))])
}
fn sig(seed: u8) -> MessageSignature {
    let mut a = Box::new([0u8; 256]);
    for (i, b) in a.iter_mut().enumerate() {
        *b = (i as u8).wrapping_mul(31).wrapping_add(seed);
    }
    MessageSignature(a)
}
/// A real 1024-bit RSA public key (X.509 DER); the game parses the key on decode.
pub fn rsa_public_key() -> Vec<u8> {
    let hex = "30819f300d06092a864886f70d010101050003818d0030818902818100b8290a575184e676d92fedd759b1b7d5f8ef837b59172f0f014fb36bd612962d1e2ce42515d840d15810b00ef954fcf2445293192e97ce18a8a2e22788915632c042d15bdbd6cb3e4ef473124073eed8d7f61a57a74ea207ac36d4c7ec51be8e625e34cda11668667f18772f6ac83ca6fd58e2788b9a56069c1e19147e62282d0203010001";
    (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect()
}
fn session() -> ChatSessionData {
    ChatSessionData {
        session_id: 0x0102030405060708_090a0b0c0d0e0f10,
        expires_at: 1_790_000_000_123,
        public_key: rsa_public_key(),
        key_signature: (0..64u8).collect(),
    }
}
fn last_seen() -> LastSeenUpdate {
    LastSeenUpdate { offset: 3, acknowledged: [0b1010_0101, 0xff, 0x0f], checksum: 42 }
}
fn info() -> ClientInformation {
    ClientInformation {
        language: s("en_us"),
        view_distance: 12,
        chat_visibility: ChatVisibility::Full,
        chat_colors: true,
        model_customisation: 0x7f,
        main_hand: HumanoidArm::Right,
        text_filtering_enabled: false,
        allows_listing: true,
        particle_status: ParticleStatus::All,
    }
}
fn props() -> Vec<ProfileProperty> {
    vec![
        ProfileProperty { name: s("textures"), value: s("ewogICJ0aW1lc3RhbXAiIDogMTIzCn0="), signature: Some(s("c2lnbmF0dXJl")) },
        ProfileProperty { name: s("other"), value: s("v"), signature: None },
    ]
}
fn profile() -> GameProfile {
    GameProfile { id: 0x11112222333344445555666677778888, name: s("Golem"), properties: props() }
}
fn hashed() -> Option<HashedItem> {
    Some(HashedItem { item: 1, count: 64, components: HashedPatch { added: vec![(1, 0x1234_5678)], removed: vec![5] } })
}
fn pmr() -> PositionMoveRotation {
    PositionMoveRotation { position: Vec3::new(10.5, 64.0, -3.25), delta_movement: Vec3::new(0.25, -0.5, 0.125), y_rot: 90.0, x_rot: -45.0 }
}
fn spawn_info(v: Version) -> cb::SpawnInfo {
    let _ = v;
    cb::SpawnInfo {
        dimension_type: 0,
        dimension: s("minecraft:overworld"),
        seed: -0x1234_5678_9abc_def0,
        game_type: GameMode::Creative,
        previous_game_type: Some(GameMode::Survival),
        is_debug: false,
        is_flat: true,
        last_death_location: Some(GlobalPos { dimension: s("minecraft:the_nether"), pos: BlockPos::new(1, 70, -2) }),
        portal_cooldown: 7,
        sea_level: 63,
    }
}
fn chat_bound() -> cb::ChatTypeBound {
    cb::ChatTypeBound { chat_type: Holder::Ref(0), name: text("Steve"), target_name: Some(text("Alex")) }
}
fn chat_bound_direct() -> cb::ChatTypeBound {
    let deco = |key: &str| cb::ChatTypeDecoration { translation_key: s(key), parameters: vec![0, 2], style: style("gray") };
    cb::ChatTypeBound {
        chat_type: Holder::Direct(cb::ChatTypeDirect { chat: deco("chat.type.text"), narration: deco("chat.type.text.narrate") }),
        name: text("Steve"),
        target_name: None,
    }
}

fn plain_stack() -> ItemStack {
    ItemStack { item: 1, count: 3, patch: None }
}
fn patched_stack() -> ItemStack {
    ItemStack {
        item: 2,
        count: 1,
        patch: Some(Box::new(Patch {
            added: vec![DC { kind: Kind::RepairCost, value: Value::Int(3) }, DC { kind: Kind::Unbreakable, value: Value::Unit }],
            removed: vec![Kind::MaxStackSize],
        })),
    }
}
fn empty_stack() -> ItemStack {
    ItemStack { item: 0, count: 0, patch: None }
}

/// A particle by registry name with the given parameters.
fn particle(v: Version, name: &str, data: ParticleData) -> Option<ParticleValue> {
    let kind = crate::gen::PARTICLE_TYPE[v.idx()].iter().position(|n| *n == name)? as i32;
    Some(ParticleValue { kind, data })
}
/// One particle of every parameter shape that exists in `v`.
fn particles(v: Version) -> Vec<ParticleValue> {
    let template = ItemStackTemplate { item: 1, count: 1, patch: Patch::default() };
    [
        particle(v, "minecraft:flame", ParticleData::None),
        particle(v, "minecraft:block", ParticleData::BlockState(9)),
        particle(v, "minecraft:falling_dust", ParticleData::BlockState(1)),
        particle(v, "minecraft:dust", ParticleData::Dust { color: 0xff0000, scale: 1.5 }),
        particle(v, "minecraft:dust_color_transition", ParticleData::DustColorTransition { from_color: 0x39d7e0, to_color: 0xff0000, scale: 0.5 }),
        particle(v, "minecraft:effect", ParticleData::Spell { color: 0x112233, power: 2.5 }),
        particle(v, "minecraft:entity_effect", ParticleData::Color(0x7f102030)),
        particle(v, "minecraft:dragon_breath", ParticleData::Power(0.75)),
        particle(v, "minecraft:sculk_charge", ParticleData::SculkCharge { roll: 3.5 }),
        particle(v, "minecraft:item", ParticleData::Item(template)),
        particle(v, "minecraft:vibration", ParticleData::Vibration { destination: PositionSource::Block(BlockPos::new(1, 2, 3)), arrival_in_ticks: 20 }),
        particle(v, "minecraft:vibration", ParticleData::Vibration { destination: PositionSource::Entity { id: 77, y_offset: 1.5 }, arrival_in_ticks: 5 }),
        particle(v, "minecraft:trail", ParticleData::Trail { target: [1.5, 2.5, 3.5], color: 0xabcdef, duration: 40 }),
        particle(v, "minecraft:shriek", ParticleData::Shriek { delay: 10 }),
        particle(v, "minecraft:geyser", ParticleData::Geyser { water_blocks: 4 }),
        particle(v, "minecraft:geyser_base", ParticleData::GeyserBase { water_blocks: 3, burst_impulse_base: 0.5 }),
    ]
    .into_iter()
    .flatten()
    .collect()
}
fn slot_displays(v: Version) -> Vec<SD> {
    let item = || Box::new(SD::Item(1));
    vec![
        SD::Empty,
        SD::AnyFuel,
        SD::WithAnyPotion(item()),
        SD::OnlyWithComponent(item(), 3),
        SD::Item(5),
        SD::ItemStack(ItemStackTemplate { item: 2, count: 4, patch: Patch::default() }),
        SD::Tag(HolderSet::Tag(s("minecraft:planks"))),
        SD::Tag(if v >= Version::V26_3 { HolderSet::Ids(vec![1, 2, 3]) } else { HolderSet::Tag(s("minecraft:logs")) }),
        SD::Dyed { dye: item(), target: Box::new(SD::Item(2)) },
        SD::SmithingTrim { base: item(), material: Box::new(SD::Item(3)), pattern: Holder::Ref(0) },
        SD::SmithingTrim { base: item(), material: item(), pattern: Holder::Direct(TrimPatternDirect { asset_id: s("golem:pattern"), description: text("Pattern"), decal: true }) },
        SD::WithRemainder { input: item(), remainder: Box::new(SD::Item(4)) },
        SD::Composite(vec![SD::Item(1), SD::Empty, SD::Composite(vec![SD::AnyFuel])]),
    ]
}
fn recipe_displays(v: Version) -> Vec<RD> {
    let all = slot_displays(v);
    vec![
        RD::CraftingShapeless { ingredients: all.clone(), result: SD::Item(9), crafting_station: SD::Item(10) },
        RD::CraftingShaped { width: 2, height: 2, ingredients: vec![SD::Item(1), SD::Empty, SD::Item(2), SD::Item(3)], result: SD::Item(9), crafting_station: SD::Item(10) },
        RD::Furnace { ingredient: SD::Item(1), fuel: SD::AnyFuel, result: SD::Item(2), crafting_station: SD::Item(3), duration: 200, experience: 0.35 },
        RD::Stonecutter { input: SD::Item(1), result: SD::Item(2), crafting_station: SD::Item(3) },
        RD::Smithing { template: SD::Item(1), base: SD::Item(2), addition: SD::Item(3), result: SD::Item(4), crafting_station: SD::Item(5) },
    ]
}

/// Every sample for `v`, in a stable order.
pub fn samples(v: Version) -> Vec<Sample> {
    let mut b = B { v, out: Vec::new(), counts: Default::default() };
    serverbound(&mut b);
    clientbound_small_states(&mut b);
    clientbound_play(&mut b);
    b.out
}

fn serverbound(b: &mut B) {
    let v = b.v;
    for (intent, port) in [(sb::ClientIntent::Status, 25565), (sb::ClientIntent::Login, 1), (sb::ClientIntent::Transfer, 65535)] {
        b.sb(
            State::Handshake,
            Serverbound::Handshake(SH::Intention(sb::Intention { protocol_version: v.protocol(), host_name: s("mc.example.org"), port, intention: intent })),
        );
    }
    b.sb(State::Status, Serverbound::Status(SS::StatusRequest(sb::StatusRequest {})));
    b.sb(State::Status, Serverbound::Status(SS::PingRequest(sb::PingRequest { time: 0x0123_4567_89ab_cdef })));
    b.sb(State::Login, Serverbound::Login(SL::Hello(sb::Hello { name: s("Golem"), profile_id: 0xfeedfacecafebeef_0011223344556677 })));
    b.sb(State::Login, Serverbound::Login(SL::Key(sb::Key { key_bytes: (0..128u8).collect(), encrypted_challenge: (100..228u8).collect() })));
    b.sb(State::Login, Serverbound::Login(SL::CustomQueryAnswer(sb::CustomQueryAnswer { transaction_id: 7, payload: None })));
    b.sb(State::Login, Serverbound::Login(SL::LoginAcknowledged(sb::LoginAcknowledged {})));
    b.sb(State::Login, Serverbound::Login(SL::CookieResponse(sb::CookieResponse { key: s("minecraft:cookie"), payload: Some(vec![1, 2, 3]) })));
    b.sb(State::Login, Serverbound::Login(SL::CookieResponse(sb::CookieResponse { key: s("golem:none"), payload: None })));

    // configuration
    b.sc(SC::ClientInformation(sb::ClientInformationPacket { information: info() }));
    b.sc(SC::CookieResponse(sb::CookieResponse { key: s("minecraft:cookie"), payload: None }));
    b.sc(SC::CustomPayload(sb::CustomPayload::Brand(s("vanilla"))));
    b.sc(SC::FinishConfiguration(sb::FinishConfiguration {}));
    b.sc(SC::KeepAlive(sb::KeepAlive { id: -5 }));
    b.sc(SC::Pong(sb::Pong { id: 0x7fff_0001 }));
    b.sc(SC::ResourcePack(sb::ResourcePack { id: 0xaabb, action: sb::ResourcePackAction::Accepted }));
    b.sc(SC::SelectKnownPacks(sb::SelectKnownPacks { known_packs: vec![KnownPack { namespace: s("minecraft"), id: s("core"), version: s(v.name()) }] }));
    b.sc(SC::SelectKnownPacks(sb::SelectKnownPacks { known_packs: vec![] }));
    b.sc(SC::CustomClickAction(sb::CustomClickAction { id: s("golem:click"), payload: Some(Tag::Compound(vec![(s("a"), Tag::Int(5))])) }));
    b.sc(SC::CustomClickAction(sb::CustomClickAction { id: s("golem:click"), payload: None }));
    b.sc(SC::AcceptCodeOfConduct(sb::AcceptCodeOfConduct {}));

    // play
    b.sp(SP::AcceptTeleportation(sb::AcceptTeleportation { id: 77, x: 1.5, y: 64.25, z: -8.75, y_rot: 12.5, x_rot: -30.25 }));
    b.sp(SP::AcceptTeleportation(sb::AcceptTeleportation::new(300)));
    b.sp(SP::Attack(sb::Attack { entity_id: 1234 }));
    b.sp(SP::BlockEntityTagQuery(sb::BlockEntityTagQuery { transaction_id: 9, pos: BlockPos::new(-30_000_000, -64, 29_999_999) }));
    b.sp(SP::BundleItemSelected(sb::BundleItemSelected { slot_id: 36, selected_item_index: 2 }));
    b.sp(SP::BundleItemSelected(sb::BundleItemSelected { slot_id: 5, selected_item_index: -1 }));
    b.sp(SP::ChangeDifficulty(sb::ChangeDifficulty { difficulty: Difficulty::Hard }));
    b.sp(SP::ChangeGameMode(sb::ChangeGameMode { mode: GameMode::Spectator }));
    b.sp(SP::ChatAck(sb::ChatAck { offset: 19 }));
    b.sp(SP::ChatCommand(sb::ChatCommand { command: s("time set day") }));
    b.sp(SP::ChatCommandSigned(sb::ChatCommandSigned {
        command: s("msg Alex hello"),
        timestamp: 1_760_000_000_555,
        salt: -77,
        argument_signatures: vec![ArgumentSignature { name: s("message"), signature: sig(1) }],
        last_seen: last_seen(),
    }));
    b.sp(SP::ChatCommandSigned(sb::ChatCommandSigned { command: s("say hi"), timestamp: 1, salt: 2, argument_signatures: vec![], last_seen: LastSeenUpdate { offset: 0, acknowledged: [0; 3], checksum: 0 } }));
    b.sp(SP::Chat(sb::Chat { message: s("hello wörld ✓"), timestamp: 1_760_000_000_001, salt: 0x55aa, signature: Some(sig(9)), last_seen: last_seen() }));
    b.sp(SP::Chat(sb::Chat { message: s("unsigned"), timestamp: 5, salt: 0, signature: None, last_seen: LastSeenUpdate { offset: 0, acknowledged: [0; 3], checksum: 0 } }));
    b.sp(SP::ChatSessionUpdate(sb::ChatSessionUpdate { chat_session: session() }));
    b.sp(SP::ChunkBatchReceived(sb::ChunkBatchReceived { desired_chunks_per_tick: 12.5 }));
    for a in [sb::ClientCommandAction::PerformRespawn, sb::ClientCommandAction::RequestStats, sb::ClientCommandAction::RequestGameruleValues] {
        b.sp(SP::ClientCommand(sb::ClientCommand { action: a }));
    }
    b.sp(SP::ClientTickEnd(sb::ClientTickEnd {}));
    b.sp(SP::ClientInformation(sb::ClientInformationPacket { information: ClientInformation { chat_visibility: ChatVisibility::Hidden, main_hand: HumanoidArm::Left, particle_status: ParticleStatus::Minimal, view_distance: 2, ..info() } }));
    b.sp(SP::CommandSuggestion(sb::CommandSuggestion { id: 4, command: s("/gamemode c") }));
    b.sp(SP::ConfigurationAcknowledged(sb::ConfigurationAcknowledged {}));
    b.sp(SP::ContainerButtonClick(sb::ContainerButtonClick { container_id: 3, button_id: 1 }));
    b.sp(SP::ContainerClick(sb::ContainerClick {
        container_id: 2,
        state_id: 17,
        slot_num: 36,
        button_num: 1,
        input: sb::ContainerInput::QuickMove,
        changed_slots: vec![sb::ChangedSlot { slot: 36, stack: None }],
        carried_item: hashed(),
    }));
    b.sp(SP::ContainerClick(sb::ContainerClick {
        container_id: 0,
        state_id: 1,
        slot_num: -999,
        button_num: 0,
        input: sb::ContainerInput::Pickup,
        changed_slots: vec![],
        carried_item: None,
    }));
    b.sp(SP::ContainerClick(sb::ContainerClick {
        container_id: 1,
        state_id: 300,
        slot_num: 5,
        button_num: 40,
        input: sb::ContainerInput::Swap,
        changed_slots: vec![sb::ChangedSlot { slot: 5, stack: hashed() }],
        carried_item: Some(HashedItem { item: 2, count: 1, components: HashedPatch { added: vec![], removed: vec![] } }),
    }));
    b.sp(SP::ContainerClose(sb::ContainerClose { container_id: 4 }));
    b.sp(SP::ContainerSlotStateChanged(sb::ContainerSlotStateChanged { slot_id: 3, container_id: 9, new_state: true }));
    b.sp(SP::CookieResponse(sb::CookieResponse { key: s("minecraft:c"), payload: Some(vec![9; 40]) }));
    b.sp(SP::CustomPayload(sb::CustomPayload::Brand(s("vanilla"))));
    b.sp(SP::DebugSubscriptionRequest(sb::DebugSubscriptionRequest { subscriptions: vec![3] }));
    b.sp(SP::DebugSubscriptionRequest(sb::DebugSubscriptionRequest { subscriptions: vec![] }));
    b.sp(SP::EditBook(sb::EditBook { slot: 4, pages: vec![s("page one"), s("page two")], title: Some(s("My Book")) }));
    b.sp(SP::EditBook(sb::EditBook { slot: 40, pages: vec![], title: None }));
    b.sp(SP::EntityTagQuery(sb::EntityTagQuery { transaction_id: 11, entity_id: 12 }));
    b.sp(SP::Interact(sb::Interact { entity_id: 99, hand: Hand::OffHand, location: Vec3::new(0.5, 1.0, -0.25), using_secondary_action: true }));
    b.sp(SP::Interact(sb::Interact { entity_id: 1, hand: Hand::MainHand, location: Vec3::ZERO, using_secondary_action: false }));
    b.sp(SP::JigsawGenerate(sb::JigsawGenerate { pos: BlockPos::new(1, 2, 3), levels: 7, keep_jigsaws: true }));
    b.sp(SP::KeepAlive(sb::KeepAlive { id: 0x1122_3344_5566_7788 }));
    b.sp(SP::LockDifficulty(sb::LockDifficulty { locked: true }));
    b.sp(SP::MovePlayerPos(sb::MovePlayerPos { x: 100.5, y: 64.0, z: -200.25, flags: 1 }));
    b.sp(SP::MovePlayerPos(sb::MovePlayerPos { x: -0.001, y: 319.99, z: 3e7, flags: 2 }));
    b.sp(SP::MovePlayerPosRot(sb::MovePlayerPosRot { x: 1.5, y: 2.5, z: 3.5, y_rot: 179.5, x_rot: -89.5, flags: 3 }));
    b.sp(SP::MovePlayerRot(sb::MovePlayerRot { y_rot: -720.25, x_rot: 45.0, flags: 0 }));
    b.sp(SP::MovePlayerStatusOnly(sb::MovePlayerStatusOnly { flags: 1 }));
    b.sp(SP::MovePlayerStatusOnly(sb::MovePlayerStatusOnly { flags: 0 }));
    b.sp(SP::MoveVehicle(sb::MoveVehicle { position: Vec3::new(8.5, 70.0, 9.5), y_rot: 33.5, x_rot: 0.5, on_ground: true }));
    b.sp(SP::PaddleBoat(sb::PaddleBoat { left: true, right: false }));
    b.sp(SP::PickItemFromBlock(sb::PickItemFromBlock { pos: BlockPos::new(5, -60, 7), include_data: true }));
    b.sp(SP::PickItemFromEntity(sb::PickItemFromEntity { id: 321, include_data: false }));
    b.sp(SP::PingRequest(sb::PingRequest { time: 987654321 }));
    b.sp(SP::PlaceRecipe(sb::PlaceRecipe { container_id: 6, recipe: 129, use_max_items: true }));
    b.sp(SP::PlayerAbilities(sb::PlayerAbilities::new(true)));
    b.sp(SP::PlayerAbilities(sb::PlayerAbilities::new(false)));
    for (i, a) in [
        sb::PlayerActionKind::StartDestroyBlock,
        sb::PlayerActionKind::ChangeDestroyDirection,
        sb::PlayerActionKind::AbortDestroyBlock,
        sb::PlayerActionKind::StopDestroyBlock,
        sb::PlayerActionKind::DropAllItems,
        sb::PlayerActionKind::DropItem,
        sb::PlayerActionKind::ReleaseUseItem,
        sb::PlayerActionKind::SwapItemWithOffhand,
        sb::PlayerActionKind::Stab,
    ]
    .into_iter()
    .enumerate()
    {
        if a.id(v).is_some() {
            let dir = Direction::from_id(i as i32 % 6).unwrap();
            b.sp(SP::PlayerAction(sb::PlayerAction { action: a, pos: BlockPos::new(i as i32, 60 + i as i32, -(i as i32)), direction: dir, sequence: 100 + i as i32 }));
        }
    }
    for a in [sb::PlayerCommandAction::StopSleeping, sb::PlayerCommandAction::StartSprinting, sb::PlayerCommandAction::StopSprinting, sb::PlayerCommandAction::StartRidingJump, sb::PlayerCommandAction::StopRidingJump, sb::PlayerCommandAction::OpenInventory, sb::PlayerCommandAction::StartFallFlying] {
        b.sp(SP::PlayerCommand(sb::PlayerCommand { id: 55, action: a, data: if a == sb::PlayerCommandAction::StartRidingJump { 90 } else { 0 } }));
    }
    b.sp(SP::PlayerInput(sb::PlayerInput { flags: sb::input_flags::FORWARD | sb::input_flags::JUMP | sb::input_flags::SPRINT }));
    b.sp(SP::PlayerInput(sb::PlayerInput { flags: 0 }));
    b.sp(SP::PlayerInput(sb::PlayerInput { flags: 0x7f }));
    b.sp(SP::PlayerLoaded(sb::PlayerLoaded {}));
    b.sp(SP::Pong(sb::Pong { id: -2 }));
    b.sp(SP::RecipeBookChangeSettings(sb::RecipeBookChangeSettings { book_type: sb::RecipeBookType::BlastFurnace, is_open: true, is_filtering: false }));
    b.sp(SP::RecipeBookSeenRecipe(sb::RecipeBookSeenRecipe { recipe: 400 }));
    b.sp(SP::RenameItem(sb::RenameItem { name: s("Excalibur") }));
    b.sp(SP::ResourcePack(sb::ResourcePack { id: 0x99, action: sb::ResourcePackAction::SuccessfullyLoaded }));
    b.sp(SP::SeenAdvancements(sb::SeenAdvancements::OpenedTab(s("minecraft:story/root"))));
    b.sp(SP::SeenAdvancements(sb::SeenAdvancements::ClosedScreen));
    b.sp(SP::SelectTrade(sb::SelectTrade { item: 3 }));
    b.sp(SP::SetBeacon(sb::SetBeacon { primary: Some(0), secondary: Some(9) }));
    b.sp(SP::SetBeacon(sb::SetBeacon { primary: None, secondary: None }));
    b.sp(SP::SetCarriedItem(sb::SetCarriedItem { slot: 8 }));
    b.sp(SP::SetCommandBlock(sb::SetCommandBlock { pos: BlockPos::new(0, 64, 0), command: s("say hi"), mode: sb::CommandBlockMode::Auto, flags: 5 }));
    b.sp(SP::SetCommandMinecart(sb::SetCommandMinecart { entity: 44, command: s("tp @p ~ ~1 ~"), track_output: true }));
    b.sp(SP::SetCreativeModeSlot(sb::SetCreativeModeSlot { slot_num: 36, item_stack: plain_stack() }));
    b.sp(SP::SetCreativeModeSlot(sb::SetCreativeModeSlot { slot_num: 37, item_stack: patched_stack() }));
    b.sp(SP::SetCreativeModeSlot(sb::SetCreativeModeSlot { slot_num: -1, item_stack: empty_stack() }));
    b.sp(SP::SetGameRule(sb::SetGameRule { entries: vec![sb::GameRuleEntry { game_rule: s("minecraft:advance_time"), value: s("false") }] }));
    b.sp(SP::SetJigsawBlock(sb::SetJigsawBlock {
        pos: BlockPos::new(3, 4, 5),
        name: s("minecraft:name"),
        target: s("minecraft:target"),
        pool: s("minecraft:pool"),
        final_state: s("minecraft:air"),
        joint: s("aligned"),
        selection_priority: 1,
        placement_priority: 2,
    }));
    b.sp(SP::SetStructureBlock(sb::SetStructureBlock {
        pos: BlockPos::new(9, 8, 7),
        update_type: sb::StructureUpdateType::SaveArea,
        mode: sb::StructureMode::Save,
        name: s("golem:house"),
        offset: [1, 2, 0xfd],
        size: [5, 6, 7],
        mirror: Mirror::FrontBack,
        rotation: Rotation::Clockwise180,
        data: s("meta"),
        integrity: 0.75,
        seed: -123456789,
        flags: 0b1011,
    }));
    b.sp(SP::SetTestBlock(sb::SetTestBlock { position: BlockPos::new(1, 1, 1), mode: sb::TestBlockMode::Fail, message: s("oops") }));
    b.sp(SP::SignUpdate(sb::SignUpdate { pos: BlockPos::new(10, 65, -10), is_front_text: true, lines: [s("Line 1"), s(""), s("third ✓"), s("4")] }));
    b.sp(SP::SignUpdate(sb::SignUpdate { pos: BlockPos::new(0, 0, 0), is_front_text: false, lines: [s("a"), s("b"), s("c"), s("d")] }));
    b.sp(SP::SpectateEntity(sb::SpectateEntity { entity_id: 17 }));
    b.sp(SP::SpectatorAction(sb::SpectatorAction { spectate_entity_id: Some(17) }));
    b.sp(SP::SpectatorAction(sb::SpectatorAction { spectate_entity_id: None }));
    b.sp(SP::Swing(sb::Swing { hand: Hand::MainHand }));
    b.sp(SP::Swing(sb::Swing { hand: Hand::OffHand }));
    b.sp(SP::Punch(sb::Punch {}));
    b.sp(SP::TeleportToEntity(sb::TeleportToEntity { uuid: 0x0f0e0d0c0b0a09080706050403020100 }));
    b.sp(SP::TestInstanceBlockAction(sb::TestInstanceBlockAction {
        pos: BlockPos::new(2, 3, 4),
        action: sb::TestInstanceAction::Run,
        data: TestInstanceData { test: Some(s("minecraft:always_pass")), size: Vec3i { x: 3, y: 4, z: 5 }, rotation: Rotation::Clockwise90, ignore_entities: true, status: 1, error_message: Some(text("bad")) },
    }));
    b.sp(SP::TestInstanceBlockAction(sb::TestInstanceBlockAction {
        pos: BlockPos::new(0, 0, 0),
        action: sb::TestInstanceAction::Init,
        data: TestInstanceData { test: None, size: Vec3i { x: 0, y: 0, z: 0 }, rotation: Rotation::None, ignore_entities: false, status: 0, error_message: None },
    }));
    b.sp(SP::UseItemOn(sb::UseItemOn {
        hand: Hand::MainHand,
        block_hit: BlockHit::from_location(BlockPos::new(100, 64, -100), Direction::Up, [100.5, 65.0, -99.75], false, false),
        sequence: 77,
    }));
    b.sp(SP::UseItemOn(sb::UseItemOn {
        hand: Hand::OffHand,
        block_hit: BlockHit { pos: BlockPos::new(-1, -1, -1), direction: Direction::West, cursor: [0.0, 0.3, 0.9375], inside: true, world_border_hit: true },
        sequence: 0,
    }));
    b.sp(SP::UseItem(sb::UseItem { hand: Hand::OffHand, sequence: 5, y_rot: 45.5, x_rot: -10.25 }));
    b.sp(SP::CustomClickAction(sb::CustomClickAction { id: s("golem:x"), payload: Some(Tag::String(s("payload"))) }));
}

fn clientbound_small_states(b: &mut B) {
    let v = b.v;
    b.cb(State::Status, Clientbound::Status(CS::StatusResponse(cb::StatusResponse { json: s("{\"version\":{\"name\":\"x\",\"protocol\":1}}") })));
    b.cb(State::Status, Clientbound::Status(CS::PongResponse(cb::PongResponse { time: 12345 })));
    b.cb(State::Login, Clientbound::Login(CL::LoginDisconnect(cb::LoginDisconnect { reason_json: s("\"bye\"") })));
    b.cb(State::Login, Clientbound::Login(CL::Hello(cb::Hello { server_id: s(""), public_key: rsa_public_key(), challenge: vec![1, 2, 3, 4], should_authenticate: true })));
    b.cb(State::Login, Clientbound::Login(CL::LoginFinished(cb::LoginFinished { game_profile: profile(), session_id: 0xabcdef })));
    b.cb(State::Login, Clientbound::Login(CL::LoginCompression(cb::LoginCompression { compression_threshold: 256 })));
    b.cb(State::Login, Clientbound::Login(CL::CustomQuery(cb::CustomQuery { transaction_id: 3, id: s("golem:query"), data: vec![] })));
    b.cb(State::Login, Clientbound::Login(CL::CookieRequest(cb::CookieRequest { key: s("minecraft:k") })));

    b.cc(CC::CookieRequest(cb::CookieRequest { key: s("minecraft:k") }));
    b.cc(CC::CustomPayload(sb::CustomPayload::Brand(s("vanilla"))));
    b.cc(CC::Disconnect(cb::Disconnect { reason: text("kicked") }));
    b.cc(CC::FinishConfiguration(cb::FinishConfiguration {}));
    b.cc(CC::KeepAlive(cb::KeepAlive { id: 99 }));
    b.cc(CC::Ping(cb::Ping { id: 8 }));
    b.cc(CC::ResetChat(cb::ResetChat {}));
    b.cc(CC::RegistryData(cb::RegistryData {
        registry: s("minecraft:dimension_type"),
        entries: vec![
            cb::RegistryEntry { id: s("minecraft:overworld"), data: None },
            cb::RegistryEntry { id: s("golem:custom"), data: Some(Tag::Compound(vec![(s("scale"), Tag::Double(1.0)), (s("height"), Tag::Int(384))])) },
        ],
    }));
    b.cc(CC::ResourcePackPop(cb::ResourcePackPop { id: Some(5) }));
    b.cc(CC::ResourcePackPop(cb::ResourcePackPop { id: None }));
    b.cc(CC::ResourcePackPush(cb::ResourcePackPush { id: 6, url: s("https://example.org/p.zip"), hash: s("0123456789abcdef0123456789abcdef01234567"), required: true, prompt: Some(text("please")) }));
    b.cc(CC::StoreCookie(cb::StoreCookie { key: s("minecraft:k"), payload: vec![1, 2, 3] }));
    b.cc(CC::Transfer(cb::Transfer { host: s("other.example.org"), port: 25566 }));
    b.cc(CC::UpdateEnabledFeatures(cb::UpdateEnabledFeatures { features: vec![s("minecraft:vanilla")] }));
    b.cc(CC::UpdateTags(cb::UpdateTags { tags: vec![(s("minecraft:item"), vec![(s("minecraft:planks"), vec![1, 2, 3])])] }));
    b.cc(CC::SelectKnownPacks(cb::SelectKnownPacks { known_packs: vec![KnownPack { namespace: s("minecraft"), id: s("core"), version: s(v.name()) }] }));
    b.cc(CC::CustomReportDetails(cb::CustomReportDetails { details: vec![(s("key"), s("value"))] }));
    b.cc(CC::ServerLinks(cb::ServerLinks {
        links: vec![
            cb::ServerLink { kind: Either::Left(0), link: s("https://example.org/bugs") },
            cb::ServerLink { kind: Either::Right(text("Shop")), link: s("https://example.org/shop") },
        ],
    }));
    b.cc(CC::ClearDialog(cb::ClearDialog {}));
    b.cc(CC::ShowDialog(cb::ShowDialogConfig { dialog: notice_dialog() }));
    b.cc(CC::CodeOfConduct(cb::CodeOfConduct { code_of_conduct: s("be nice") }));
    b.cc(CC::PostEffects(cb::PostEffects { post_effects: vec![s("minecraft:blur")] }));
}

fn notice_dialog() -> Tag {
    Tag::Compound(vec![(s("title"), Tag::String(s("Hello"))), (s("type"), Tag::String(s("minecraft:notice")))])
}

fn clientbound_play(b: &mut B) {
    let v = b.v;
    b.cp(CP::BundleDelimiter(cb::BundleDelimiter {}));
    b.cp(CP::AddEntity(cb::AddEntity { id: 1001, uuid: 0x1234, kind: 5, x: 1.5, y: 2.5, z: 3.5, movement: Vec3::new(0.5, -1.0, 0.25), x_rot: -20, y_rot: 64, y_head_rot: 127, data: 9 }));
    b.cp(CP::AddEntity(cb::AddEntity { id: 2, uuid: 1, kind: 0, x: 0.0, y: 0.0, z: 0.0, movement: Vec3::ZERO, x_rot: 0, y_rot: 0, y_head_rot: 0, data: 0 }));
    b.cp(CP::Animate(cb::Animate { id: 12, action: 2 }));
    b.cp(CP::AwardStats(cb::AwardStats { stats: vec![(cb::Stat { kind: 8, value: 3 }, 250)] }));
    b.cp(CP::BlockChangedAck(cb::BlockChangedAck { sequence: 41 }));
    b.cp(CP::BlockDestruction(cb::BlockDestruction { id: 7, pos: BlockPos::new(1, 2, 3), progress: 9 }));
    b.cp(CP::BlockEntityData(cb::BlockEntityData { pos: BlockPos::new(4, 5, 6), kind: 1, tag: Tag::Compound(vec![(s("x"), Tag::Int(1))]) }));
    b.cp(CP::BlockEvent(cb::BlockEvent { pos: BlockPos::new(7, 8, 9), b0: 1, b1: 200, block: 5 }));
    b.cp(CP::BlockUpdate(cb::BlockUpdate { pos: BlockPos::new(-5, 70, 12), block_state: 9 }));
    for op in [
        cb::BossOp::Add { name: text("Wither"), progress: 0.5, color: 5, overlay: 2, flags: 3 },
        cb::BossOp::Remove,
        cb::BossOp::UpdateProgress(0.25),
        cb::BossOp::UpdateName(styled("Boss", "red")),
        cb::BossOp::UpdateStyle { color: 1, overlay: 4 },
        cb::BossOp::UpdateProperties(4),
    ] {
        b.cp(CP::BossEvent(cb::BossEvent { id: 0xb055, op }));
    }
    b.cp(CP::ChangeDifficulty(cb::ChangeDifficulty { difficulty: Difficulty::Easy, locked: true }));
    b.cp(CP::ChunkBatchFinished(cb::ChunkBatchFinished { batch_size: 25 }));
    b.cp(CP::ChunkBatchStart(cb::ChunkBatchStart {}));
    b.cp(CP::ClearTitles(cb::ClearTitles { reset_times: true }));
    b.cp(CP::CommandSuggestions(cb::CommandSuggestions {
        id: 4,
        start: 1,
        length: 8,
        suggestions: vec![cb::Suggestion { text: s("gamemode"), tooltip: None }, cb::Suggestion { text: s("gamerule"), tooltip: Some(text("tip")) }],
    }));
    b.cp(CP::Commands(sample_commands(v)));
    b.cp(CP::ContainerClose(cb::ContainerClose { container_id: 3 }));
    b.cp(CP::ContainerSetContent(cb::ContainerSetContent { container_id: 1, state_id: 5, items: vec![plain_stack(), empty_stack(), patched_stack()], carried_item: empty_stack() }));
    b.cp(CP::ContainerSetContent(cb::ContainerSetContent { container_id: 0, state_id: 0, items: vec![], carried_item: plain_stack() }));
    b.cp(CP::ContainerSetSlot(cb::ContainerSetSlot { container_id: 1, state_id: 6, slot: 12, item_stack: patched_stack() }));
    b.cp(CP::ContainerSetSlot(cb::ContainerSetSlot { container_id: -1, state_id: 0, slot: -1, item_stack: empty_stack() }));
    b.cp(CP::ContainerSetData(cb::ContainerSetData { container_id: 3, id: 2, value: 200 }));
    b.cp(CP::CookieRequest(cb::CookieRequest { key: s("minecraft:k") }));
    b.cp(CP::Cooldown(cb::Cooldown { cooldown_group: s("minecraft:ender_pearl"), duration: 20 }));
    b.cp(CP::CustomChatCompletions(cb::CustomChatCompletions { action: cb::ChatCompletionAction::Set, entries: vec![s("alpha"), s("beta")] }));
    b.cp(CP::CustomPayload(sb::CustomPayload::Brand(s("vanilla"))));
    b.cp(CP::DamageEvent(cb::DamageEvent { entity_id: 5, source_type: 3, source_cause_id: 6, source_direct_id: -1, source_position: Some(Vec3::new(1.5, 2.5, 3.5)) }));
    b.cp(CP::DamageEvent(cb::DamageEvent { entity_id: 5, source_type: 0, source_cause_id: -1, source_direct_id: -1, source_position: None }));
    // neighbor_updates (id 14) carries a BlockPos; raids (11) a list of BlockPos.
    let pos_bytes = BlockPos::new(1, 2, 3).as_long().to_be_bytes().to_vec();
    let mut upd = vec![1u8];
    upd.extend_from_slice(&pos_bytes);
    b.cp(CP::DebugBlockValue(cb::DebugBlockValue { block_pos: BlockPos::new(1, 2, 3), update: cb::DebugValue { subscription: 14, value_raw: upd.clone() } }));
    b.cp(CP::DebugChunkValue(cb::DebugChunkValue { chunk_pos: ChunkPos { x: 3, z: -4 }, update: cb::DebugValue { subscription: 14, value_raw: vec![0] } }));
    b.cp(CP::DebugEntityValue(cb::DebugEntityValue { entity_id: 8, update: cb::DebugValue { subscription: 14, value_raw: upd } }));
    b.cp(CP::DebugEvent(cb::DebugEvent { event: cb::DebugValue { subscription: 14, value_raw: pos_bytes } }));
    b.cp(CP::DebugSample(cb::DebugSample { sample: vec![1, 2, 3, 4], sample_type: 0 }));
    b.cp(CP::DeleteChat(cb::DeleteChat { message_signature: PackedSignature::Id(5) }));
    b.cp(CP::DeleteChat(cb::DeleteChat { message_signature: PackedSignature::Full(sig(3)) }));
    b.cp(CP::Disconnect(cb::Disconnect { reason: styled("Banned", "red") }));
    b.cp(CP::DisguisedChat(cb::DisguisedChat { message: text("hi"), chat_type: chat_bound() }));
    b.cp(CP::DisguisedChat(cb::DisguisedChat { message: text("hi"), chat_type: chat_bound_direct() }));
    b.cp(CP::EntityEvent(cb::EntityEvent { entity_id: 77, event_id: 35 }));
    b.cp(CP::EntityPositionSync(cb::EntityPositionSync {
        id: 4,
        position: Vec3::new(1.5, 2.5, 3.5),
        delta_movement: if v >= Version::V26_3 { Vec3::ZERO } else { Vec3::new(0.25, 0.5, 0.75) },
        steps: None,
        y_rot: 90.5,
        x_rot: -12.5,
        on_ground: true,
    }));
    if v >= Version::V26_3 {
        b.cp(CP::EntityPositionSync(cb::EntityPositionSync {
            id: 4,
            position: Vec3::new(4.0, 5.0, 6.0),
            delta_movement: Vec3::ZERO,
            steps: Some(vec![cb::PositionStep { position: Vec3::new(1.0, 2.0, 3.0), tick_offset: 1 }, cb::PositionStep { position: Vec3::new(4.0, 5.0, 6.0), tick_offset: 2 }]),
            y_rot: 0.5,
            x_rot: 1.5,
            on_ground: false,
        }));
    }
    let ps = particles(v);
    b.cp(CP::Explode(cb::Explode {
        center: Vec3::new(1.5, 2.5, 3.5),
        radius: 4.0,
        block_count: 12,
        player_knockback: Some(Vec3::new(0.5, 0.25, -0.5)),
        explosion_particle: ps[0].clone(),
        explosion_sound: Holder::Ref(3),
        block_particles: ps.iter().enumerate().map(|(i, p)| cb::WeightedExplosionParticle { value: cb::ExplosionParticleInfo { particle: p.clone(), scaling: 1.5, speed: 0.5 }, weight: i as i32 + 1 }).collect(),
        play_sound: false,
    }));
    b.cp(CP::Explode(cb::Explode {
        center: Vec3::new(0.0, 0.0, 0.0),
        radius: 1.0,
        block_count: 0,
        player_knockback: None,
        explosion_particle: ps[1].clone(),
        explosion_sound: Holder::Direct(SoundEventDirect { location: s("golem:boom"), fixed_range: None }),
        block_particles: vec![],
        play_sound: true,
    }));
    for (i, p) in ps.iter().enumerate() {
        b.cp(CP::LevelParticles(cb::LevelParticles {
            particle: p.clone(),
            override_limiter: i % 2 == 0,
            always_show: i % 3 == 0,
            x: 1.5,
            y: 2.5,
            z: 3.5,
            x_dist: 0.25,
            y_dist: 0.5,
            z_dist: 0.75,
            max_speed: if v >= Version::V26_3 { [0.125, 0.375, 0.625] } else { [0.125; 3] },
            count: 10 + i as i32,
            randomization_type: if v >= Version::V26_3 { (i % 3) as i32 } else { 0 },
        }));
    }
    b.cp(CP::ForgetLevelChunk(cb::ForgetLevelChunk { pos: ChunkPos { x: -3, z: 9 } }));
    b.cp(CP::GameEvent(cb::GameEvent { event: cb::game_event::CHANGE_GAME_MODE, param: 1.0 }));
    b.cp(CP::GameEvent(cb::GameEvent { event: cb::game_event::LEVEL_CHUNKS_LOAD_START, param: 0.0 }));
    b.cp(CP::GameRuleValues(cb::GameRuleValues { values: vec![(s("minecraft:advance_time"), s("true"))] }));
    b.cp(CP::GameTestHighlightPos(cb::GameTestHighlightPos { absolute_pos: BlockPos::new(1, 2, 3), relative_pos: BlockPos::new(4, 5, 6) }));
    b.cp(CP::MountScreenOpen(cb::MountScreenOpen { container_id: 5, inventory_columns: 3, entity_id: 900 }));
    b.cp(CP::HurtAnimation(cb::HurtAnimation { id: 3, yaw: 12.5 }));
    b.cp(CP::InitializeBorder(cb::InitializeBorder { new_center_x: 0.5, new_center_z: -0.5, old_size: 100.0, new_size: 200.0, lerp_time: 5000, new_absolute_max_size: 29999984, warning_blocks: 5, warning_time: 15 }));
    b.cp(CP::KeepAlive(cb::KeepAlive { id: 0x0102_0304_0506_0708 }));
    b.cp(CP::LevelEvent(cb::LevelEvent { kind: 2001, pos: BlockPos::new(3, 4, 5), data: 7, global_event: false }));
    b.cp(CP::Login(cb::Login {
        player_id: 321,
        hardcore: false,
        levels: vec![s("minecraft:overworld")],
        max_players: 20,
        chunk_radius: 10,
        simulation_distance: 8,
        reduced_debug_info: false,
        show_death_screen: true,
        do_limited_crafting: false,
        spawn_info: spawn_info(v),
        online_mode: v >= Version::V26_2,
        enforces_secure_chat: true,
    }));
    b.cp(CP::LowDiskSpaceWarning(cb::LowDiskSpaceWarning {}));
    b.cp(CP::MapItemData(cb::MapItemData {
        map_id: 3,
        scale: 2,
        locked: true,
        decorations: Some(vec![cb::MapDecoration { kind: 1, x: -5, y: 6, rot: 7, name: Some(text("home")) }, cb::MapDecoration { kind: 0, x: 0, y: 0, rot: 0, name: None }]),
        color_patch: Some(cb::MapPatch { start_x: 1, start_y: 2, width: 2, height: 3, map_colors: vec![1, 2, 3, 4, 5, 6] }),
    }));
    b.cp(CP::MapItemData(cb::MapItemData { map_id: 0, scale: 0, locked: false, decorations: None, color_patch: None }));
    b.cp(CP::MerchantOffers(cb::MerchantOffers {
        container_id: 4,
        offers: vec![
            cb::MerchantOffer {
                base_cost_a: ItemCostValue { item: 1, count: 5, components: vec![] },
                result: plain_stack(),
                cost_b: Some(ItemCostValue { item: 2, count: 1, components: vec![DC { kind: Kind::RepairCost, value: Value::Int(1) }] }),
                out_of_stock: false,
                uses: 1,
                max_uses: 12,
                xp: 2,
                special_price_diff: -1,
                price_multiplier: 0.05,
                demand: 3,
            },
            cb::MerchantOffer {
                base_cost_a: ItemCostValue { item: 3, count: 64, components: vec![] },
                result: patched_stack(),
                cost_b: None,
                out_of_stock: true,
                uses: 12,
                max_uses: 12,
                xp: 10,
                special_price_diff: 0,
                price_multiplier: 0.2,
                demand: 0,
            },
        ],
        villager_level: 3,
        villager_xp: 70,
        show_progress: true,
        can_restock: false,
    }));
    let lin = cb::VecDelta::Linear { xa: 4096, ya: -1, za: 300 };
    b.cp(CP::MoveEntityPos(cb::MoveEntityPos { entity_id: 6, delta: lin.clone(), on_ground: true }));
    b.cp(CP::MoveEntityPosRot(cb::MoveEntityPosRot { entity_id: 6, delta: lin.clone(), y_rot: 30, x_rot: -40, on_ground: false }));
    b.cp(CP::MoveEntityRot(cb::MoveEntityRot { entity_id: 6, y_rot: -128, x_rot: 127, on_ground: true }));
    if v >= Version::V26_3 {
        let st = cb::VecDelta::Stepped(vec![cb::DeltaStep { ticks: 1, xa: 5, ya: 6, za: 7 }, cb::DeltaStep { ticks: 2, xa: -5, ya: -6, za: -7 }]);
        b.cp(CP::MoveEntityPos(cb::MoveEntityPos { entity_id: 6, delta: st.clone(), on_ground: false }));
        b.cp(CP::MoveEntityPosRot(cb::MoveEntityPosRot { entity_id: 6, delta: st, y_rot: 1, x_rot: 2, on_ground: true }));
    }
    b.cp(CP::MoveMinecartAlongTrack(cb::MoveMinecartAlongTrack { entity_id: 9, lerp_steps: vec![cb::MinecartStep { position: Vec3::new(1.0, 2.0, 3.0), movement: Vec3::new(0.5, 0.0, 0.25), y_rot: 64, x_rot: -64, weight: 0.5 }] }));
    b.cp(CP::MoveVehicle(cb::MoveVehicle { position: Vec3::new(1.5, 2.5, 3.5), y_rot: 10.5, x_rot: 20.5 }));
    b.cp(CP::OpenBook(cb::OpenBook { hand: Hand::OffHand }));
    b.cp(CP::OpenScreen(cb::OpenScreen { container_id: 2, kind: 2, title: text("Chest") }));
    b.cp(CP::OpenSignEditor(cb::OpenSignEditor { pos: BlockPos::new(1, 2, 3), is_front_text: true }));
    b.cp(CP::Ping(cb::Ping { id: 123456 }));
    b.cp(CP::PongResponse(cb::PongResponse { time: 99 }));
    for rd in recipe_displays(v) {
        b.cp(CP::PlaceGhostRecipe(cb::PlaceGhostRecipe { container_id: 3, recipe_display: rd }));
    }
    b.cp(CP::PlayerAbilities(cb::PlayerAbilities { flags: 0b0110, flying_speed: 0.05, walking_speed: 0.1 }));
    b.cp(CP::PlayerChat(cb::PlayerChat {
        global_index: 10,
        sender: 0x5e4d,
        index: 3,
        signature: Some(sig(7)),
        body: PackedMessageBody { content: s("hello"), timestamp: 1_760_000_000_000, salt: 99, last_seen: vec![PackedSignature::Id(2), PackedSignature::Full(sig(8))] },
        unsigned_content: Some(text("decorated")),
        filter_mask: FilterMask::PartiallyFiltered(vec![0b1011]),
        chat_type: chat_bound(),
    }));
    b.cp(CP::PlayerChat(cb::PlayerChat {
        global_index: 0,
        sender: 1,
        index: 0,
        signature: None,
        body: PackedMessageBody { content: s("x"), timestamp: 0, salt: 0, last_seen: vec![] },
        unsigned_content: None,
        filter_mask: FilterMask::PassThrough,
        chat_type: chat_bound_direct(),
    }));
    b.cp(CP::PlayerCombatEnd(cb::PlayerCombatEnd { duration: 40 }));
    b.cp(CP::PlayerCombatEnter(cb::PlayerCombatEnter {}));
    b.cp(CP::PlayerCombatKill(cb::PlayerCombatKill { player_id: 4, message: text("died") }));
    b.cp(CP::PlayerInfoRemove(cb::PlayerInfoRemove { profile_ids: vec![1, 2] }));
    b.cp(CP::PlayerInfoUpdate(cb::PlayerInfoUpdate {
        actions: 0xff,
        entries: vec![cb::PlayerInfoEntry {
            profile_id: 0x77,
            profile: Some((s("Steve"), props())),
            chat_session: Some(Some(session())),
            game_mode: Some(1),
            listed: Some(true),
            latency: Some(45),
            display_name: Some(Some(text("Sir Steve"))),
            list_order: Some(3),
            show_hat: Some(true),
        }],
    }));
    b.cp(CP::PlayerInfoUpdate(cb::PlayerInfoUpdate {
        actions: cb::player_info_action::UPDATE_LATENCY | cb::player_info_action::UPDATE_GAME_MODE,
        entries: vec![
            cb::PlayerInfoEntry { profile_id: 1, game_mode: Some(0), latency: Some(10), ..Default::default() },
            cb::PlayerInfoEntry { profile_id: 2, game_mode: Some(3), latency: Some(300), ..Default::default() },
        ],
    }));
    b.cp(CP::PlayerLookAt(cb::PlayerLookAt { from_anchor: cb::EntityAnchor::Eyes, x: 1.5, y: 2.5, z: 3.5, at_entity: Some((8, cb::EntityAnchor::Feet)) }));
    b.cp(CP::PlayerLookAt(cb::PlayerLookAt { from_anchor: cb::EntityAnchor::Feet, x: 0.0, y: 0.0, z: 0.0, at_entity: None }));
    b.cp(CP::PlayerPosition(cb::PlayerPosition { id: 2, change: pmr(), relatives: relative::X | relative::Y_ROT | relative::DELTA_Z }));
    b.cp(CP::PlayerRotation(cb::PlayerRotation { y_rot: 10.5, relative_y: true, x_rot: -20.5, relative_x: false }));
    b.cp(CP::RecipeBookAdd(cb::RecipeBookAdd {
        entries: recipe_displays(v)
            .into_iter()
            .enumerate()
            .map(|(i, display)| cb::RecipeBookAddEntry {
                contents: cb::RecipeDisplayEntry {
                    id: 100 + i as i32,
                    display,
                    group: if i % 2 == 0 { Some(i as i32) } else { None },
                    category: i as i32,
                    crafting_requirements: if i % 2 == 0 { Some(vec![HolderSet::Ids(vec![1, 2]), HolderSet::Tag(s("minecraft:planks"))]) } else { None },
                },
                flags: i as i8 & 3,
            })
            .collect(),
        replace: true,
    }));
    b.cp(CP::RecipeBookAdd(cb::RecipeBookAdd { entries: vec![], replace: false }));
    b.cp(CP::RecipeBookRemove(cb::RecipeBookRemove { recipes: vec![1, 300] }));
    let on = cb::RecipeBookTypeSettings { open: true, filtering: false };
    let off = cb::RecipeBookTypeSettings { open: false, filtering: true };
    b.cp(CP::RecipeBookSettings(cb::RecipeBookSettings { crafting: on.clone(), furnace: off.clone(), blast_furnace: on, smoker: off }));
    b.cp(CP::RemoveEntities(cb::RemoveEntities { entity_ids: vec![1, 2, 300] }));
    b.cp(CP::RemoveMobEffect(cb::RemoveMobEffect { entity_id: 9, effect: 2 }));
    b.cp(CP::ResetScore(cb::ResetScore { owner: s("Steve"), objective_name: Some(s("kills")) }));
    b.cp(CP::ResourcePackPop(cb::ResourcePackPop { id: Some(77) }));
    b.cp(CP::ResourcePackPush(cb::ResourcePackPush { id: 78, url: s("https://example.org/p.zip"), hash: s(""), required: false, prompt: None }));
    b.cp(CP::Respawn(cb::Respawn { spawn_info: cb::SpawnInfo { previous_game_type: None, last_death_location: None, ..spawn_info(v) }, data_to_keep: 3 }));
    b.cp(CP::RotateHead(cb::RotateHead { entity_id: 5, y_head_rot: -90 }));
    b.cp(CP::SectionBlocksUpdate(cb::SectionBlocksUpdate { section_pos: SectionPos { x: -3, y: 4, z: 5 }, changes: vec![(9 << 12) | 0x123, (1 << 12) | 0xfff] }));
    b.cp(CP::SelectAdvancementsTab(cb::SelectAdvancementsTab { tab: Some(s("minecraft:story/root")) }));
    b.cp(CP::ServerData(cb::ServerData { motd: text("A server"), icon_bytes: Some(vec![0x89, 0x50, 0x4e, 0x47]) }));
    b.cp(CP::SetActionBarText(cb::SetActionBarText { text: text("action") }));
    b.cp(CP::SetBorderCenter(cb::SetBorderCenter { new_center_x: 1.5, new_center_z: 2.5 }));
    b.cp(CP::SetBorderLerpSize(cb::SetBorderLerpSize { old_size: 10.0, new_size: 20.0, lerp_time: 1000 }));
    b.cp(CP::SetBorderSize(cb::SetBorderSize { size: 512.0 }));
    b.cp(CP::SetBorderWarningDelay(cb::SetBorderWarningDelay { warning_delay: 15 }));
    b.cp(CP::SetBorderWarningDistance(cb::SetBorderWarningDistance { warning_blocks: 5 }));
    b.cp(CP::SetCamera(cb::SetCamera { camera_id: 44 }));
    b.cp(CP::SetChunkCacheCenter(cb::SetChunkCacheCenter { x: -12, z: 34 }));
    b.cp(CP::SetChunkCacheRadius(cb::SetChunkCacheRadius { radius: 12 }));
    b.cp(CP::SetCursorItem(cb::SetCursorItem { contents: patched_stack() }));
    b.cp(CP::SetDefaultSpawnPosition(cb::SetDefaultSpawnPosition { global_pos: GlobalPos { dimension: s("minecraft:overworld"), pos: BlockPos::new(8, 64, 8) }, yaw: 90.0, pitch: 0.5 }));
    b.cp(CP::SetDisplayObjective(cb::SetDisplayObjective { slot: 1, objective_name: s("kills") }));
    b.cp(CP::SetEntityData(sample_entity_data(v)));
    b.cp(CP::SetEntityLink(cb::SetEntityLink { source_id: 5, dest_id: -1 }));
    b.cp(CP::SetEntityMotion(cb::SetEntityMotion { id: 5, movement: Vec3::new(1.0, -0.5, 0.25) }));
    b.cp(CP::SetEntityMotion(cb::SetEntityMotion { id: 5, movement: Vec3::new(8.0, 3.0, -1.0) }));
    b.cp(CP::SetEquipment(cb::SetEquipment { entity: 8, slots: vec![(EquipmentSlot::MainHand, plain_stack()), (EquipmentSlot::Head, patched_stack()), (EquipmentSlot::Saddle, empty_stack())] }));
    b.cp(CP::SetEquipment(cb::SetEquipment { entity: 9, slots: vec![(EquipmentSlot::OffHand, empty_stack())] }));
    b.cp(CP::SetExperience(cb::SetExperience { experience_progress: 0.5, experience_level: 30, total_experience: 1395 }));
    b.cp(CP::SetHealth(cb::SetHealth { health: 19.5, food: 18, saturation: 2.5 }));
    b.cp(CP::SetHeldSlot(cb::SetHeldSlot { slot: 4 }));
    b.cp(CP::SetObjective(cb::SetObjective { objective_name: s("kills"), method: 0, params: Some((text("Kills"), 1, Some(cb::NumberFormat::Styled(style("red"))))) }));
    b.cp(CP::SetObjective(cb::SetObjective { objective_name: s("kills"), method: 2, params: Some((text("Kills"), 0, Some(cb::NumberFormat::Fixed(text("-"))))) }));
    b.cp(CP::SetObjective(cb::SetObjective { objective_name: s("kills"), method: 1, params: None }));
    b.cp(CP::SetPassengers(cb::SetPassengers { vehicle: 10, passengers: vec![11, 12] }));
    b.cp(CP::SetPlayerInventory(cb::SetPlayerInventory { slot: 40, contents: plain_stack() }));
    let team = cb::TeamParameters {
        display_name: text("Red"),
        player_prefix: text("["),
        player_suffix: text("]"),
        name_tag_visibility: 2,
        collision_rule: 3,
        color: Some(12),
        options: 3,
    };
    b.cp(CP::SetPlayerTeam(cb::SetPlayerTeam { name: s("red"), method: 0, parameters: Some(team.clone()), players: vec![s("Steve"), s("Alex")] }));
    b.cp(CP::SetPlayerTeam(cb::SetPlayerTeam {
        name: s("red"),
        method: 2,
        parameters: Some(cb::TeamParameters { color: if v >= Version::V26_2 { None } else { Some(21) }, ..team }),
        players: vec![],
    }));
    b.cp(CP::SetPlayerTeam(cb::SetPlayerTeam { name: s("red"), method: 1, parameters: None, players: vec![] }));
    b.cp(CP::SetPlayerTeam(cb::SetPlayerTeam { name: s("red"), method: 3, parameters: None, players: vec![s("Herobrine")] }));
    b.cp(CP::SetScore(cb::SetScore { owner: s("Steve"), objective_name: s("kills"), score: 12, display: Some(text("S")), number_format: Some(cb::NumberFormat::Blank) }));
    b.cp(CP::SetScore(cb::SetScore { owner: s("Steve"), objective_name: s("kills"), score: -3, display: None, number_format: None }));
    b.cp(CP::SetSimulationDistance(cb::SetSimulationDistance { simulation_distance: 9 }));
    b.cp(CP::SetSubtitleText(cb::SetSubtitleText { text: text("sub") }));
    b.cp(CP::SetTime(cb::SetTime { game_time: 123456789, clock_updates: vec![(0, cb::ClockNetworkState { total_ticks: 6000, partial_tick: 0.5, rate: 1.0 })] }));
    b.cp(CP::SetTime(cb::SetTime { game_time: 1, clock_updates: vec![] }));
    b.cp(CP::SetTitleText(cb::SetTitleText { text: styled("Title", "gold") }));
    b.cp(CP::SetTitlesAnimation(cb::SetTitlesAnimation { fade_in: 10, stay: 70, fade_out: 20 }));
    b.cp(CP::SoundEntity(cb::SoundEntity { sound: Holder::Ref(5), source: SoundSource::Hostile, id: 9, volume: 1.0, pitch: 0.5, seed: 42 }));
    b.cp(CP::Sound(cb::Sound { sound: Holder::Direct(SoundEventDirect { location: s("golem:custom"), fixed_range: Some(16.0) }), source: SoundSource::Master, x: 80, y: 520, z: -80, volume: 0.5, pitch: 2.0, seed: -1 }));
    b.cp(CP::Sound(cb::Sound { sound: Holder::Direct(SoundEventDirect { location: s("golem:custom"), fixed_range: None }), source: SoundSource::Ui, x: 0, y: 0, z: 0, volume: 1.0, pitch: 1.0, seed: 0 }));
    b.cp(CP::StartConfiguration(cb::StartConfiguration {}));
    b.cp(CP::StopSound(cb::StopSound { source: Some(SoundSource::Music), name: Some(s("minecraft:music.game")) }));
    b.cp(CP::StopSound(cb::StopSound { source: None, name: Some(s("minecraft:music.game")) }));
    b.cp(CP::StopSound(cb::StopSound { source: Some(SoundSource::Blocks), name: None }));
    b.cp(CP::StopSound(cb::StopSound { source: None, name: None }));
    b.cp(CP::StoreCookie(cb::StoreCookie { key: s("minecraft:k"), payload: vec![5; 10] }));
    b.cp(CP::SystemChat(cb::SystemChat { content: text("Saved the game"), overlay: false }));
    b.cp(CP::SystemChat(cb::SystemChat { content: styled("overlay", "green"), overlay: true }));
    b.cp(CP::TabList(cb::TabList { header: text("head"), footer: text("foot") }));
    b.cp(CP::TagQuery(cb::TagQuery { transaction_id: 5, tag: Some(Tag::Compound(vec![(s("Health"), Tag::Float(20.0))])) }));
    b.cp(CP::TagQuery(cb::TagQuery { transaction_id: 6, tag: None }));
    b.cp(CP::TakeItemEntity(cb::TakeItemEntity { item_id: 100, player_id: 1, amount: 64 }));
    b.cp(CP::TeleportEntity(cb::TeleportEntity { id: 7, change: pmr(), relatives: 0, on_ground: true }));
    b.cp(CP::TestInstanceBlockStatus(cb::TestInstanceBlockStatus { status: text("ok"), size: Some(Vec3i { x: 1, y: 2, z: 3 }) }));
    b.cp(CP::TickingState(cb::TickingState { tick_rate: 20.0, is_frozen: false }));
    b.cp(CP::TickingStep(cb::TickingStep { tick_steps: 5 }));
    b.cp(CP::Transfer(cb::Transfer { host: s("example.org"), port: 25565 }));
    b.cp(CP::UpdateAdvancements(cb::UpdateAdvancements {
        reset: true,
        added: vec![cb::AdvancementEntry {
            id: s("golem:root"),
            parent: None,
            display: None,
            requirements: vec![vec![s("a"), s("b")], vec![s("c")]],
            sends_telemetry_event: true,
            x: if v >= Version::V26_3 { 1.5 } else { 0.0 },
            y: if v >= Version::V26_3 { 2.5 } else { 0.0 },
        }],
        removed: vec![s("golem:old")],
        progress: vec![(s("golem:root"), cb::AdvancementProgress { criteria: vec![(s("a"), Some(1_700_000_000_000))] })],
        show_advancements: true,
    }));
    b.cp(CP::UpdateAdvancements(cb::UpdateAdvancements {
        reset: false,
        added: vec![cb::AdvancementEntry {
            id: s("golem:child"),
            parent: Some(s("golem:root")),
            display: Some(cb::AdvancementDisplay {
                title: text("Title"),
                description: text("Description"),
                icon: ItemStackTemplate { item: 1, count: 1, patch: Patch { added: vec![DC { kind: Kind::RepairCost, value: Value::Int(2) }], removed: vec![] } },
                kind: 1,
                background: Some(s("minecraft:gui/advancements/backgrounds/stone")),
                show_toast: true,
                hidden: false,
            }),
            requirements: vec![vec![s("x")]],
            sends_telemetry_event: false,
            x: 1.5,
            y: -2.5,
        }],
        removed: vec![],
        progress: vec![(s("golem:child"), cb::AdvancementProgress { criteria: vec![(s("x"), None)] })],
        show_advancements: false,
    }));
    b.cp(CP::UpdateAttributes(cb::UpdateAttributes {
        entity_id: 3,
        attributes: vec![cb::AttributeSnapshot { attribute: 2, base: 20.0, modifiers: vec![cb::AttributeModifier { id: s("minecraft:sprinting"), amount: 0.3, operation: 2 }] }],
    }));
    b.cp(CP::UpdateMobEffect(cb::UpdateMobEffect { entity_id: 3, effect: 4, amplifier: 1, duration_ticks: 600, flags: 6 }));
    b.cp(CP::UpdateRecipes(cb::UpdateRecipes {
        // One item only: the game keeps the set unordered, so its re-encoding order is arbitrary.
        item_sets: vec![(s("minecraft:furnace_input"), vec![7])],
        stonecutter_recipes: slot_displays(v).into_iter().map(|d| cb::StonecutterRecipe { input: HolderSet::Ids(vec![1]), option_display: d }).collect(),
    }));
    b.cp(CP::UpdateTags(cb::UpdateTags { tags: vec![(s("minecraft:block"), vec![(s("minecraft:logs"), vec![10, 11])])] }));
    b.cp(CP::ProjectilePower(cb::ProjectilePower { id: 14, acceleration_power: 0.1 }));
    b.cp(CP::CustomReportDetails(cb::CustomReportDetails { details: vec![(s("k"), s("v"))] }));
    b.cp(CP::ServerLinks(cb::ServerLinks { links: vec![cb::ServerLink { kind: Either::Left(6), link: s("https://example.org") }] }));
    for (kind, id) in [
        (cb::WaypointKind::Empty, Either::Left(0x55u128)),
        (cb::WaypointKind::Vec3i { x: 1, y: -2, z: 3 }, Either::Right(s("named"))),
        (cb::WaypointKind::Chunk { x: -1, z: 2 }, Either::Left(0x56)),
        (cb::WaypointKind::Azimuth(1.5), Either::Left(0x57)),
    ] {
        b.cp(CP::Waypoint(cb::Waypoint { operation: 0, identifier: id, icon_style: s("minecraft:default"), icon_color: Some([0x11, 0x22, 0x33]), kind }));
    }
    b.cp(CP::Waypoint(cb::Waypoint { operation: 1, identifier: Either::Left(1), icon_style: s("minecraft:bowtie"), icon_color: None, kind: cb::WaypointKind::Empty }));
    b.cp(CP::ClearDialog(cb::ClearDialog {}));
    b.cp(CP::ShowDialog(cb::ShowDialog { dialog: Holder::Ref(0) }));
    b.cp(CP::ShowDialog(cb::ShowDialog { dialog: Holder::Direct(notice_dialog()) }));
    b.cp(CP::AddTransientBlock(cb::AddTransientBlock { pos: BlockPos::new(1, 2, 3), block_state: 1 }));
    b.cp(CP::PostEffects(cb::PostEffects { post_effects: vec![s("minecraft:blur")] }));
    b.cp(CP::SwingAnimation(cb::SwingAnimation { entity_id: 9, hand: Hand::OffHand, animation_type: 2, duration: 6 }));

    // Borrowing packets: built by hand.
    let light = move |w: &mut Wr| {
        let masks: [&[u64]; 4] = [&[0b110], &[0b10], &[0b1], &[]];
        for m in masks {
            if v >= Version::V26_3 {
                let mut bytes: Vec<u8> = m.iter().flat_map(|l| l.to_le_bytes()).collect();
                while bytes.last() == Some(&0) {
                    bytes.pop();
                }
                w.bytes(&bytes);
            } else {
                w.bitset(m);
            }
        }
        w.varint(2);
        w.bytes(&[0x11; 2048]);
        w.bytes(&[0x22; 2048]);
        w.varint(1);
        w.bytes(&[0x33; 2048]);
    };
    b.cp_raw(golem::version::CbPlay::LightUpdate, |w| {
        w.varint(-3);
        w.varint(7);
        light(w);
    });
    b.cp_raw(golem::version::CbPlay::LevelChunkWithLight, |w| {
        w.i32(2);
        w.i32(-5);
        // heightmaps: MOTION_BLOCKING(4), WORLD_SURFACE(1)
        w.varint(2);
        w.varint(1);
        w.varint(37);
        for i in 0..37 {
            w.i64(i);
        }
        w.varint(4);
        w.varint(37);
        for i in 0..37 {
            w.i64(-i);
        }
        let mut data = Wr::new();
        sample_sections(&mut data, v);
        w.bytes(&data.buf);
        // block entities
        w.varint(2);
        w.u8(0x5a);
        w.i16(70);
        w.varint(1);
        golem::nbt::write_nbt(w, &Tag::Compound(vec![(s("Items"), Tag::List(vec![]))]));
        w.u8(0x00);
        w.i16(-64);
        w.varint(7);
        w.u8(0);
        light(w);
    });
    b.cp_raw(golem::version::CbPlay::ChunksBiomes, |w| {
        w.varint(1);
        w.i64((3i64 & 0xffff_ffff) | (-4i64 << 32));
        let mut data = Wr::new();
        for _ in 0..24 {
            data.u8(0);
            data.varint(1);
        }
        w.bytes(&data.buf);
    });
}

/// 24 sections exercising every palette configuration (single, linear 4-bit, hashmap 5..8,
/// global; biomes single, 1..3 bit and global).
pub fn sample_sections(w: &mut Wr, v: Version) {
    let block_bits_global = chunk::PaletteLayout::vanilla(v, 66).block_state_bits;
    let biome_bits_global = 7u8; // ceil(log2(66 biomes))
    for i in 0..24u32 {
        w.i16(i as i16 * 100);
        w.i16(i as i16);
        // block states
        let (bits, mem, pal): (u8, u8, Option<u32>) = match i % 7 {
            0 => (0, 0, Some(1)),
            1 => (4, 4, Some(3)),
            2 => (5, 5, Some(20)),
            3 => (6, 6, Some(40)),
            4 => (7, 7, Some(100)),
            5 => (8, 8, Some(200)),
            _ => (block_bits_global, block_bits_global, None),
        };
        w.u8(bits);
        match pal {
            Some(n) if bits == 0 => w.varint((n + i) as i32),
            Some(n) => {
                w.varint(n as i32);
                for k in 0..n {
                    w.varint((k * 7 + i) as i32 % 1000);
                }
            }
            None => {}
        }
        if mem > 0 {
            let per = 64 / mem as usize;
            let n = pal.unwrap_or(1000) as u64;
            let mut idx = 0u64;
            for _ in 0..4096usize.div_ceil(per) {
                let mut l = 0u64;
                for k in 0..per {
                    l |= ((idx * 31 + i as u64) % n) << (k * mem as usize);
                    idx += 1;
                }
                w.u64(l);
            }
        }
        // biomes
        let (bbits, bmem, bpal): (u8, u8, Option<u32>) = match i % 5 {
            0 => (0, 0, Some(1)),
            1 => (1, 1, Some(2)),
            2 => (2, 2, Some(4)),
            3 => (3, 3, Some(6)),
            _ => (biome_bits_global, biome_bits_global, None),
        };
        w.u8(bbits);
        match bpal {
            Some(_) if bbits == 0 => w.varint((i % 60) as i32),
            Some(n) => {
                w.varint(n as i32);
                for k in 0..n {
                    w.varint((k + i) as i32 % 60);
                }
            }
            None => {}
        }
        if bmem > 0 {
            let per = 64 / bmem as usize;
            let n = bpal.unwrap_or(60) as u64;
            let mut idx = 0u64;
            for _ in 0..64usize.div_ceil(per) {
                let mut l = 0u64;
                for k in 0..per {
                    if idx < 64 {
                        l |= ((idx * 5 + i as u64) % n) << (k * bmem as usize);
                    }
                    idx += 1;
                }
                w.u64(l);
            }
        }
    }
}

fn sample_commands(v: Version) -> cb::Commands {
    use commands::{CommandNode, NodeKind, ParserProps as P};
    let table = crate::gen::COMMAND_ARGUMENT_TYPE[v.idx()];
    let mut nodes = vec![CommandNode { flags: 0, children: vec![1], redirect: None, kind: NodeKind::Root }];
    nodes.push(CommandNode { flags: 1 | commands::FLAG_EXECUTABLE, children: vec![], redirect: None, kind: NodeKind::Literal(s("test")) });
    for (i, name) in table.iter().enumerate() {
        let props = match *name {
            "brigadier:float" => P::Float { min: Some(-1.5), max: None },
            "brigadier:double" => P::Double { min: None, max: Some(2.5) },
            "brigadier:integer" => P::Integer { min: Some(1), max: Some(64) },
            "brigadier:long" => P::Long { min: None, max: None },
            "brigadier:string" => P::String(2),
            "minecraft:entity" => P::Entity(3),
            "minecraft:score_holder" => P::ScoreHolder(1),
            "minecraft:time" => P::Time(20),
            "minecraft:resource_or_tag" | "minecraft:resource_or_tag_key" | "minecraft:resource" | "minecraft:resource_key" | "minecraft:resource_selector" => P::Registry(s("minecraft:worldgen/biome")),
            _ => P::None,
        };
        let custom = i % 3 == 0;
        nodes.push(CommandNode {
            flags: 2 | if custom { commands::FLAG_CUSTOM_SUGGESTIONS } else { 0 } | if i % 4 == 0 { commands::FLAG_RESTRICTED } else { 0 } | if i % 5 == 0 { commands::FLAG_REDIRECT } else { 0 },
            children: vec![],
            redirect: if i % 5 == 0 { Some(1) } else { None },
            kind: NodeKind::Argument { name: format!("arg{i}"), parser_id: i as i32, parser: name, props, suggestions: if custom { Some(s("minecraft:ask_server")) } else { None } },
        });
        nodes[0].children.push(2 + i as i32);
    }
    cb::Commands { nodes, root_index: 0 }
}

fn sample_entity_data(v: Version) -> ed::SetEntityData {
    use ed::EntityData as E;
    let mut vals = vec![
        E::Byte(-3),
        E::Int(300),
        E::Long(-5_000_000_000),
        E::Float(1.5),
        E::String(s("str")),
        E::Component(text("name")),
        E::OptionalComponent(Some(text("custom"))),
        E::OptionalComponent(None),
        E::ItemStack(patched_stack()),
        E::ItemStack(empty_stack()),
        E::Boolean(true),
        E::Rotations(Vec3f { x: 1.5, y: 2.5, z: 3.5 }),
        E::BlockPos(BlockPos::new(1, 2, 3)),
        E::OptionalBlockPos(Some(BlockPos::new(-1, -2, -3))),
        E::OptionalBlockPos(None),
        E::Direction(Direction::East),
        E::OptionalLivingEntityReference(Some(0xabc)),
        E::OptionalLivingEntityReference(None),
        E::BlockState(10),
        E::OptionalBlockState(Some(9)),
        E::OptionalBlockState(None),
        E::Particle(particles(v)[3].clone()),
        E::Particles(particles(v)),
        E::Particles(vec![]),
        E::VillagerData(ed::VillagerData { kind: 2, profession: 5, level: 3 }),
        E::OptionalUnsignedInt(Some(7)),
        E::OptionalUnsignedInt(None),
        E::Pose(5),
        E::CatVariant(1),
        E::CatSoundVariant(0),
        E::CowVariant(1),
        E::CowSoundVariant(0),
        E::WolfVariant(2),
        E::WolfSoundVariant(1),
        E::FrogVariant(1),
        E::PigVariant(1),
        E::PigSoundVariant(0),
        E::ChickenVariant(1),
        E::ChickenSoundVariant(0),
        E::ZombieNautilusVariant(0),
        E::OptionalGlobalPos(Some(GlobalPos { dimension: s("minecraft:the_end"), pos: BlockPos::new(0, 64, 0) })),
        E::OptionalGlobalPos(None),
        E::PaintingVariant(Holder::Ref(3)),
        E::PaintingVariant(Holder::Direct(ed::PaintingVariantDirect { width: 2, height: 1, asset_id: s("golem:art"), title: Some(text("T")), author: None })),
        E::SnifferState(2),
        E::ArmadilloState(1),
        E::CopperGolemState(1),
        E::WeatheringCopperState(2),
        E::Vector3(Vec3f { x: 0.5, y: 1.5, z: 2.5 }),
        E::Quaternion(Quaternion { x: 0.0, y: 0.5, z: 0.0, w: 1.0 }),
        E::ResolvableProfile(ResolvableProfile { profile: Either::Left(profile()), skin_patch: SkinPatch { body: None, cape: None, elytra: None, slim_model: None } }),
        E::ResolvableProfile(ResolvableProfile {
            profile: Either::Right(PartialProfile { name: Some(s("Notch")), id: None, properties: vec![] }),
            skin_patch: SkinPatch { body: Some(s("golem:body")), cape: Some(s("golem:cape")), elytra: None, slim_model: Some(true) },
        }),
        E::HumanoidArm(HumanoidArm::Left),
    ];
    if v >= Version::V26_3 {
        vals.push(E::DyeColor(14));
    }
    ed::SetEntityData { id: 4242, items: vals.into_iter().enumerate().map(|(i, value)| ed::DataValue { id: i as u8, value }).collect() }
}
