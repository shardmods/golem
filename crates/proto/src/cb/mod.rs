//! Clientbound (server → client) packets for every protocol state.

pub mod chunk;
pub mod commands;
pub mod entity_data;
pub mod play;

use crate::codec::*;
use crate::types::*;
use crate::{dispatch, pk, State};
use golem::nbt::Tag;
use golem::version::*;
use golem::wire::{Rd, Res, Wr};

pub use crate::sb::CustomPayload;
pub use chunk::{ChunksBiomes, LevelChunkWithLight, LightUpdate};
pub use commands::Commands;
pub use entity_data::SetEntityData;
pub use play::*;

// ───────────────────────────── status ─────────────────────────────

pk!(
    /// `ClientboundStatusResponsePacket`: the server list JSON, undecoded.
    StatusResponse { json: String }
);

// ───────────────────────────── login ─────────────────────────────

pk!(
    /// `ClientboundLoginDisconnectPacket`: the reason is a JSON text component.
    LoginDisconnect { reason_json: String }
);
pk!(
    /// `ClientboundHelloPacket` (encryption request).
    Hello { server_id: String, public_key: Bytes, challenge: Bytes, should_authenticate: bool }
);
/// `ClientboundLoginFinishedPacket`.
#[derive(Clone, Debug, PartialEq)]
pub struct LoginFinished {
    pub game_profile: GameProfile,
    /// 26.2+ (0 in 26.1).
    pub session_id: u128,
}
impl C for LoginFinished {
    type T = Self;
    fn dec(r: &mut Rd, v: Version) -> Res<Self> {
        let game_profile = GameProfile::dec(r, v)?;
        let session_id = if v >= Version::V26_2 { r.uuid()? } else { 0 };
        Ok(LoginFinished { game_profile, session_id })
    }
    fn enc(t: &Self, w: &mut Wr, v: Version) {
        GameProfile::enc(&t.game_profile, w, v);
        if v >= Version::V26_2 {
            w.uuid(t.session_id);
        }
    }
}
pk!(LoginCompression { compression_threshold: VarInt });
pk!(
    /// `ClientboundCustomQueryPacket`: vanilla understands no query; answer with
    /// `CustomQueryAnswer { payload: None }`.
    CustomQuery { transaction_id: VarInt, id: String, data: Rest }
);

// ───────────────────────────── configuration ─────────────────────────────

pk!(FinishConfiguration {});
pk!(ResetChat {});
pk!(
    /// `RegistrySynchronization.PackedRegistryEntry`: `data` is absent when the client is
    /// expected to have the entry from a known pack.
    RegistryEntry { id: String, data: Opt<Tag> }
);
pk!(RegistryData { registry: String, entries: List<RegistryEntry> });
pk!(UpdateEnabledFeatures { features: List<String> });
pk!(SelectKnownPacks { known_packs: List<KnownPack> });
pk!(CodeOfConduct { code_of_conduct: String });
pk!(
    /// Configuration state: the dialog is always inline (NBT).
    ShowDialogConfig { dialog: Tag }
);

// ───────────────────────────── dispatch ─────────────────────────────

dispatch!(
    /// Status state.
    CbStatusPacket, CbStatus { StatusResponse(StatusResponse), PongResponse(PongResponse) }
);
dispatch!(
    /// Login state.
    CbLoginPacket, CbLogin {
        LoginDisconnect(LoginDisconnect),
        Hello(Hello),
        LoginFinished(LoginFinished),
        LoginCompression(LoginCompression),
        CustomQuery(CustomQuery),
        CookieRequest(CookieRequest),
    }
);
dispatch!(
    /// Configuration state.
    CbConfigurationPacket, CbConfiguration {
        CookieRequest(CookieRequest),
        CustomPayload(CustomPayload),
        Disconnect(Disconnect),
        FinishConfiguration(FinishConfiguration),
        KeepAlive(KeepAlive),
        Ping(Ping),
        ResetChat(ResetChat),
        RegistryData(RegistryData),
        ResourcePackPop(ResourcePackPop),
        ResourcePackPush(ResourcePackPush),
        StoreCookie(StoreCookie),
        Transfer(Transfer),
        UpdateEnabledFeatures(UpdateEnabledFeatures),
        UpdateTags(UpdateTags),
        SelectKnownPacks(SelectKnownPacks),
        CustomReportDetails(CustomReportDetails),
        ServerLinks(ServerLinks),
        ClearDialog(ClearDialog),
        ShowDialog(ShowDialogConfig),
        CodeOfConduct(CodeOfConduct),
        PostEffects(PostEffects),
    }
);
dispatch!(
    /// Play state. Chunk and light packets borrow from the frame.
    CbPlayPacket<'a>, CbPlay {
        BundleDelimiter(BundleDelimiter),
        AddEntity(AddEntity),
        Animate(Animate),
        AwardStats(AwardStats),
        BlockChangedAck(BlockChangedAck),
        BlockDestruction(BlockDestruction),
        BlockEntityData(BlockEntityData),
        BlockEvent(BlockEvent),
        BlockUpdate(BlockUpdate),
        BossEvent(BossEvent),
        ChangeDifficulty(ChangeDifficulty),
        ChunkBatchFinished(ChunkBatchFinished),
        ChunkBatchStart(ChunkBatchStart),
        ChunksBiomes(ChunksBiomes<'a>),
        ClearTitles(ClearTitles),
        CommandSuggestions(CommandSuggestions),
        Commands(Commands),
        ContainerClose(ContainerClose),
        ContainerSetContent(ContainerSetContent),
        ContainerSetData(ContainerSetData),
        ContainerSetSlot(ContainerSetSlot),
        CookieRequest(CookieRequest),
        Cooldown(Cooldown),
        CustomChatCompletions(CustomChatCompletions),
        CustomPayload(CustomPayload),
        DamageEvent(DamageEvent),
        DebugBlockValue(DebugBlockValue),
        DebugChunkValue(DebugChunkValue),
        DebugEntityValue(DebugEntityValue),
        DebugEvent(DebugEvent),
        DebugSample(DebugSample),
        DeleteChat(DeleteChat),
        Disconnect(Disconnect),
        DisguisedChat(DisguisedChat),
        EntityEvent(EntityEvent),
        EntityPositionSync(EntityPositionSync),
        Explode(Explode),
        ForgetLevelChunk(ForgetLevelChunk),
        GameEvent(GameEvent),
        GameRuleValues(GameRuleValues),
        GameTestHighlightPos(GameTestHighlightPos),
        MountScreenOpen(MountScreenOpen),
        HurtAnimation(HurtAnimation),
        InitializeBorder(InitializeBorder),
        KeepAlive(KeepAlive),
        LevelChunkWithLight(LevelChunkWithLight<'a>),
        LevelEvent(LevelEvent),
        LevelParticles(LevelParticles),
        LightUpdate(LightUpdate<'a>),
        Login(Login),
        LowDiskSpaceWarning(LowDiskSpaceWarning),
        MapItemData(MapItemData),
        MerchantOffers(MerchantOffers),
        MoveEntityPos(MoveEntityPos),
        MoveEntityPosRot(MoveEntityPosRot),
        MoveMinecartAlongTrack(MoveMinecartAlongTrack),
        MoveEntityRot(MoveEntityRot),
        MoveVehicle(MoveVehicle),
        OpenBook(OpenBook),
        OpenScreen(OpenScreen),
        OpenSignEditor(OpenSignEditor),
        Ping(Ping),
        PongResponse(PongResponse),
        PlaceGhostRecipe(PlaceGhostRecipe),
        PlayerAbilities(PlayerAbilities),
        PlayerChat(PlayerChat),
        PlayerCombatEnd(PlayerCombatEnd),
        PlayerCombatEnter(PlayerCombatEnter),
        PlayerCombatKill(PlayerCombatKill),
        PlayerInfoRemove(PlayerInfoRemove),
        PlayerInfoUpdate(PlayerInfoUpdate),
        PlayerLookAt(PlayerLookAt),
        PlayerPosition(PlayerPosition),
        PlayerRotation(PlayerRotation),
        RecipeBookAdd(RecipeBookAdd),
        RecipeBookRemove(RecipeBookRemove),
        RecipeBookSettings(RecipeBookSettings),
        RemoveEntities(RemoveEntities),
        RemoveMobEffect(RemoveMobEffect),
        ResetScore(ResetScore),
        ResourcePackPop(ResourcePackPop),
        ResourcePackPush(ResourcePackPush),
        Respawn(Respawn),
        RotateHead(RotateHead),
        SectionBlocksUpdate(SectionBlocksUpdate),
        SelectAdvancementsTab(SelectAdvancementsTab),
        ServerData(ServerData),
        SetActionBarText(SetActionBarText),
        SetBorderCenter(SetBorderCenter),
        SetBorderLerpSize(SetBorderLerpSize),
        SetBorderSize(SetBorderSize),
        SetBorderWarningDelay(SetBorderWarningDelay),
        SetBorderWarningDistance(SetBorderWarningDistance),
        SetCamera(SetCamera),
        SetChunkCacheCenter(SetChunkCacheCenter),
        SetChunkCacheRadius(SetChunkCacheRadius),
        SetCursorItem(SetCursorItem),
        SetDefaultSpawnPosition(SetDefaultSpawnPosition),
        SetDisplayObjective(SetDisplayObjective),
        SetEntityData(SetEntityData),
        SetEntityLink(SetEntityLink),
        SetEntityMotion(SetEntityMotion),
        SetEquipment(SetEquipment),
        SetExperience(SetExperience),
        SetHealth(SetHealth),
        SetHeldSlot(SetHeldSlot),
        SetObjective(SetObjective),
        SetPassengers(SetPassengers),
        SetPlayerInventory(SetPlayerInventory),
        SetPlayerTeam(SetPlayerTeam),
        SetScore(SetScore),
        SetSimulationDistance(SetSimulationDistance),
        SetSubtitleText(SetSubtitleText),
        SetTime(SetTime),
        SetTitleText(SetTitleText),
        SetTitlesAnimation(SetTitlesAnimation),
        SoundEntity(SoundEntity),
        Sound(Sound),
        StartConfiguration(StartConfiguration),
        StopSound(StopSound),
        StoreCookie(StoreCookie),
        SystemChat(SystemChat),
        TabList(TabList),
        TagQuery(TagQuery),
        TakeItemEntity(TakeItemEntity),
        TeleportEntity(TeleportEntity),
        TestInstanceBlockStatus(TestInstanceBlockStatus),
        TickingState(TickingState),
        TickingStep(TickingStep),
        Transfer(Transfer),
        UpdateAdvancements(UpdateAdvancements),
        UpdateAttributes(UpdateAttributes),
        UpdateMobEffect(UpdateMobEffect),
        UpdateRecipes(UpdateRecipes),
        UpdateTags(UpdateTags),
        ProjectilePower(ProjectilePower),
        CustomReportDetails(CustomReportDetails),
        ServerLinks(ServerLinks),
        Waypoint(Waypoint),
        ClearDialog(ClearDialog),
        ShowDialog(ShowDialog),
        AddTransientBlock(AddTransientBlock),
        PostEffects(PostEffects),
        SwingAnimation(SwingAnimation),
    }
);

/// A clientbound packet of any state. There are no clientbound handshake packets.
#[derive(Clone, Debug, PartialEq)]
pub enum Clientbound<'a> {
    Status(CbStatusPacket),
    Login(CbLoginPacket),
    Configuration(CbConfigurationPacket),
    Play(CbPlayPacket<'a>),
}

/// Decode one clientbound frame (varint packet id + body), requiring full consumption.
pub fn decode_clientbound<'a>(state: State, v: Version, frame: &'a [u8]) -> Res<Clientbound<'a>> {
    Ok(match state {
        State::Handshake => return bad("no clientbound packets in the handshake state"),
        State::Status => Clientbound::Status(CbStatusPacket::decode(v, frame)?),
        State::Login => Clientbound::Login(CbLoginPacket::decode(v, frame)?),
        State::Configuration => Clientbound::Configuration(CbConfigurationPacket::decode(v, frame)?),
        State::Play => Clientbound::Play(CbPlayPacket::decode(v, frame)?),
    })
}

impl Clientbound<'_> {
    /// Append the frame (varint packet id + body) to `w`.
    pub fn encode(&self, v: Version, w: &mut Wr) -> Res<()> {
        match self {
            Clientbound::Status(p) => p.encode(v, w),
            Clientbound::Login(p) => p.encode(v, w),
            Clientbound::Configuration(p) => p.encode(v, w),
            Clientbound::Play(p) => p.encode(v, w),
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Clientbound::Status(p) => p.kind().name(),
            Clientbound::Login(p) => p.kind().name(),
            Clientbound::Configuration(p) => p.kind().name(),
            Clientbound::Play(p) => p.kind().name(),
        }
    }
}
