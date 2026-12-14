//! Connection-level protocol outside the game itself: the login phase
//! (`ClientHandshakePacketListenerImpl`), the configuration phase
//! (`ClientConfigurationPacketListenerImpl`) and what both share with play
//! (`ClientCommonPacketListenerImpl`: cookies, transfers, resource packs, server links, ...).
//!
//! Everything that blocks in vanilla (session-server join, pack download, resource reload) is a
//! request to the I/O driver ([`NetEvent`]) answered through a method on [`Client`]; see
//! crates/client/ARCHITECTURE.md, "Driver requests".

use crate::client::{Client, NetEvent};
use crate::crypto::{self, KeyExchange};
use golem_proto::cb::{self, CbConfigurationPacket as CC, CbLoginPacket as CL, CbPlayPacket as CP};
use golem_proto::sb::{self, ResourcePackAction as Action, SbConfigurationPacket as SC, SbLoginPacket as SL, SbPlayPacket as SP};
use golem_proto::types::{ClientInformation, KnownPack};
use golem_proto::{Serverbound, State as Proto};
use std::collections::HashMap;

/// `ServerData.ServerPackStatus`: the per-server "Server Resource Packs" setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerPackStatus {
    Enabled,
    Disabled,
    /// Ask (`PackConfirmScreen`) and answer `accept` at once (a headless client).
    Prompt { accept: bool },
    /// Ask and leave the prompt open until the person answers: an
    /// `InputEvent::Gui { name: "packPrompt", ints: [1|0] }` (what a tape records) or
    /// [`Client::answer_pack_prompt`].
    Ask,
}

/// The choices a person (or the server list entry) makes during connection setup.
#[derive(Clone, Debug)]
pub struct Options {
    pub server_packs: ServerPackStatus,
    /// `serverData.isLan()`: a failed session-server join is only logged.
    pub lan: bool,
    /// Accept a code of conduct when asked (`CodeOfConductScreen`); false disconnects.
    pub accept_code_of_conduct: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { server_packs: ServerPackStatus::Prompt { accept: true }, lan: false, accept_code_of_conduct: true }
    }
}

/// One pack of a download batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackDownload {
    pub id: u128,
    pub url: String,
    /// The SHA-1 the server announced (40 hex digits), if it sent a well-formed one.
    pub sha1: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Removal {
    DownloadFailed,
    ActivationFailed,
    Declined,
    Discarded,
    ServerRemoved,
    ServerReplaced,
}
impl Removal {
    /// `RemovalReason.serverResponse`.
    fn response(self) -> Option<Action> {
        match self {
            Removal::DownloadFailed => Some(Action::FailedDownload),
            Removal::ActivationFailed => Some(Action::FailedReload),
            Removal::Declined => Some(Action::Declined),
            Removal::Discarded => Some(Action::Discarded),
            Removal::ServerRemoved | Removal::ServerReplaced => None,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Download {
    Requested,
    Pending,
    Done,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Activation {
    Inactive,
    Pending,
    Active,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Prompt {
    Pending,
    Allowed,
    Declined,
}

struct Pack {
    id: u128,
    url: String,
    sha1: Option<String>,
    removal: Option<Removal>,
    download: Download,
    activation: Activation,
    prompt_accepted: bool,
    /// Distinguishes this entry from a later push of the same id.
    serial: u64,
}

/// `ServerPackManager`.
struct PackManager {
    packs: Vec<Pack>,
    prompt: Prompt,
    next_serial: u64,
    next_request: u64,
    /// Download batches in flight: request id -> pack serials.
    downloads: HashMap<u64, Vec<u64>>,
    /// The reload in flight: (request id, serials to load, serials to unload).
    reload: Option<(u64, Vec<u64>, Vec<u64>)>,
}

/// What the manager wants done: feedback packets and driver requests, in order.
enum PackOut {
    Report(u128, Action),
    Download(u64, Vec<PackDownload>),
    Reload(u64, Vec<u128>),
}

impl PackManager {
    fn new() -> Self {
        PackManager { packs: Vec::new(), prompt: Prompt::Pending, next_serial: 0, next_request: 0, downloads: HashMap::new(), reload: None }
    }

    /// `pushPack(id, url, hash)`.
    fn push_pack(&mut self, id: u128, url: String, sha1: Option<String>, out: &mut Vec<PackOut>) {
        if self.prompt == Prompt::Declined {
            out.push(PackOut::Report(id, Action::Declined));
            return;
        }
        // pushNewPack: markExistingPacksAsRemoved
        for p in &mut self.packs {
            if p.id == id && p.removal.is_none() {
                p.removal = Some(Removal::ServerReplaced);
            }
        }
        self.next_serial += 1;
        self.packs.push(Pack { id, url, sha1, removal: None, download: Download::Requested, activation: Activation::Inactive, prompt_accepted: false, serial: self.next_serial });
        if self.prompt == Prompt::Allowed {
            let p = self.packs.last_mut().unwrap();
            p.prompt_accepted = true;
            out.push(PackOut::Report(id, Action::Accepted));
        }
        self.tick(out);
    }

    fn pop_pack(&mut self, id: Option<u128>, out: &mut Vec<PackOut>) {
        match id {
            Some(id) => {
                // findPackInfo: the live entry with this id
                match self.packs.iter_mut().find(|p| p.removal.is_none() && p.id == id) {
                    Some(p) => p.removal = Some(Removal::ServerRemoved),
                    None => return,
                }
            }
            None => {
                for p in &mut self.packs {
                    if p.removal.is_none() {
                        p.removal = Some(Removal::ServerRemoved);
                    }
                }
            }
        }
        self.tick(out);
    }

    fn allow_server_packs(&mut self, out: &mut Vec<PackOut>) {
        self.prompt = Prompt::Allowed;
        for p in &mut self.packs {
            if !p.prompt_accepted && p.removal.is_none() {
                p.prompt_accepted = true;
                out.push(PackOut::Report(p.id, Action::Accepted));
            }
        }
        self.tick(out);
    }

    fn reject_server_packs(&mut self, out: &mut Vec<PackOut>) {
        self.prompt = Prompt::Declined;
        for p in &mut self.packs {
            if !p.prompt_accepted && p.removal.is_none() {
                p.removal = Some(Removal::Declined);
            }
        }
        self.tick(out);
    }

    /// `tick()`: `updateDownloads`, `triggerReloadIfNeeded`, `cleanupRemovedPacks`.
    fn tick(&mut self, out: &mut Vec<PackOut>) {
        let mut in_progress = false;
        let mut batch = Vec::new();
        for p in &mut self.packs {
            if p.removal.is_none() && p.prompt_accepted {
                if p.download != Download::Done {
                    in_progress = true;
                }
                if p.download == Download::Requested {
                    p.download = Download::Pending;
                    batch.push(p.serial);
                }
            }
        }
        if !batch.is_empty() {
            self.next_request += 1;
            let list = self.packs.iter().filter(|p| batch.contains(&p.serial)).map(|p| PackDownload { id: p.id, url: p.url.clone(), sha1: p.sha1.clone() }).collect();
            self.downloads.insert(self.next_request, batch);
            out.push(PackOut::Download(self.next_request, list));
        }
        if !in_progress {
            self.trigger_reload_if_needed(out);
        }
        // cleanupRemovedPacks
        self.packs.retain(|p| {
            if p.activation != Activation::Inactive {
                return true;
            }
            match p.removal {
                Some(r) => {
                    if let Some(a) = r.response() {
                        out.push(PackOut::Report(p.id, a));
                    }
                    false
                }
                None => true,
            }
        });
    }

    fn trigger_reload_if_needed(&mut self, out: &mut Vec<PackOut>) {
        let mut needs_reload = false;
        let (mut to_load, mut to_unload) = (Vec::new(), Vec::new());
        for p in &self.packs {
            if p.activation == Activation::Pending {
                return;
            }
            let should_be_active = p.prompt_accepted && p.download == Download::Done && p.removal.is_none();
            if should_be_active && p.activation == Activation::Inactive {
                to_load.push(p.serial);
                needs_reload = true;
            }
            if p.activation == Activation::Active {
                if !should_be_active {
                    needs_reload = true;
                    to_unload.push(p.serial);
                } else {
                    to_load.push(p.serial);
                }
            }
        }
        if !needs_reload {
            return;
        }
        for p in &mut self.packs {
            if to_load.contains(&p.serial) && p.activation != Activation::Active || to_unload.contains(&p.serial) {
                p.activation = Activation::Pending;
            }
        }
        self.next_request += 1;
        let ids = self.packs.iter().filter(|p| to_load.contains(&p.serial)).map(|p| p.id).collect();
        self.reload = Some((self.next_request, to_load, to_unload));
        out.push(PackOut::Reload(self.next_request, ids));
    }

    /// `onDownload(data, result)`.
    fn on_download(&mut self, request: u64, failed: &[u128], out: &mut Vec<PackOut>) {
        let Some(batch) = self.downloads.remove(&request) else { return };
        let failed_serials: Vec<u64> = self.packs.iter().filter(|p| batch.contains(&p.serial) && failed.contains(&p.id)).map(|p| p.serial).collect();
        if !failed_serials.is_empty() {
            for p in &mut self.packs {
                if p.activation != Activation::Active && p.removal.is_none() {
                    // result.failed().contains(pack.id) is by id
                    p.removal = Some(if failed.contains(&p.id) { Removal::DownloadFailed } else { Removal::Discarded });
                }
            }
        }
        for p in &mut self.packs {
            if batch.contains(&p.serial) && !failed_serials.contains(&p.serial) {
                p.download = Download::Done;
                if p.removal.is_none() {
                    out.push(PackOut::Report(p.id, Action::Downloaded));
                }
            }
        }
        self.tick(out);
    }

    /// `PackReloadConfig.Callbacks.onSuccess` / `onFailure(isRecovery = false)`.
    fn on_reload(&mut self, request: u64, success: bool, out: &mut Vec<PackOut>) {
        let Some((id, to_load, to_unload)) = self.reload.take() else { return };
        if id != request {
            self.reload = Some((id, to_load, to_unload));
            return;
        }
        if success {
            for p in &mut self.packs {
                if to_load.contains(&p.serial) {
                    p.activation = Activation::Active;
                    if p.removal.is_none() {
                        out.push(PackOut::Report(p.id, Action::SuccessfullyLoaded));
                    }
                } else if to_unload.contains(&p.serial) {
                    p.activation = Activation::Inactive;
                }
            }
        } else {
            for p in &mut self.packs {
                match p.activation {
                    Activation::Inactive => {
                        if p.removal.is_none() {
                            p.removal = Some(Removal::Discarded);
                        }
                    }
                    Activation::Pending => {
                        p.activation = Activation::Inactive;
                        if p.removal.is_none() {
                            p.removal = Some(Removal::ActivationFailed);
                        }
                    }
                    Activation::Active => {}
                }
            }
        }
        self.tick(out);
    }
}

/// This subsystem's state, stored in `Client::session`.
pub struct State {
    pub options: Options,
    /// `serverCookies`: survive transfers (`TransferState`).
    pub cookies: HashMap<String, Vec<u8>>,
    /// The key exchange waiting for the driver's answer to [`NetEvent::JoinSession`].
    pending_key: Option<KeyExchange>,
    packs: PackManager,
    /// The open `PackConfirmScreen`: its pending requests and whether the latest push was required.
    prompt: Option<(Vec<(u128, String, Option<String>)>, bool)>,
    seen_code_of_conduct: bool,
    /// `ClientPacketListener.remoteClientInformation`.
    remote_client_information: Option<ClientInformation>,
    /// The connection was opened with `ClientIntent.TRANSFER`.
    pub transferred: bool,
    pub server_brand: Option<String>,
    /// `FeatureFlags` names from `ClientboundUpdateEnabledFeaturesPacket` (default: vanilla).
    pub enabled_features: Vec<String>,
    pub custom_report_details: Vec<(String, String)>,
    /// Links that pass `Util.parseAndValidateUntrustedUri` (http/https).
    pub server_links: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            options: Options::default(),
            cookies: HashMap::new(),
            pending_key: None,
            packs: PackManager::new(),
            prompt: None,
            seen_code_of_conduct: false,
            remote_client_information: None,
            transferred: false,
            server_brand: None,
            enabled_features: vec!["minecraft:vanilla".into()],
            custom_report_details: Vec::new(),
            server_links: Vec::new(),
        }
    }
}

fn send_common(c: &mut Client, key: &str, payload: Option<Vec<u8>>) {
    let p = sb::CookieResponse { key: key.to_owned(), payload };
    c.send(match c.state {
        Proto::Login => Serverbound::Login(SL::CookieResponse(p)),
        Proto::Configuration => Serverbound::Configuration(SC::CookieResponse(p)),
        _ => Serverbound::Play(SP::CookieResponse(p)),
    });
}

fn send_pack(c: &mut Client, id: u128, action: Action) {
    let p = sb::ResourcePack { id, action };
    c.send(if c.state == Proto::Configuration { Serverbound::Configuration(SC::ResourcePack(p)) } else { Serverbound::Play(SP::ResourcePack(p)) });
}

fn run_packs(c: &mut Client, out: Vec<PackOut>) {
    for o in out {
        match o {
            PackOut::Report(id, action) => send_pack(c, id, action),
            PackOut::Download(request, packs) => c.net_events.push(NetEvent::DownloadResourcePacks { request, packs }),
            PackOut::Reload(request, packs) => c.net_events.push(NetEvent::ReloadResourcePacks { request, packs }),
        }
    }
}

/// `parseResourcePackUrl`: `new URL(s)` with protocol http or https.
fn valid_pack_url(url: &str) -> bool {
    match url.split_once(':') {
        Some((scheme, _)) => matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"),
        None => false,
    }
}

impl Client {
    /// The driver's answer to [`NetEvent::JoinSession`]. `Err(reason)` carries the disconnect
    /// text (`disconnect.loginFailedInfo`, see `golem_auth::services::LoginFailed`).
    pub fn session_joined(&mut self, result: Result<(), String>) {
        let Some(kx) = self.session.pending_key.take() else { return };
        if let Err(reason) = result {
            // LAN servers: the error is only logged.
            if !self.session.options.lan {
                self.net_events.push(NetEvent::Disconnected(reason));
                return;
            }
        }
        set_encryption(self, kx);
    }

    /// The driver's answer to [`NetEvent::DownloadResourcePacks`]: `failed` lists the pack ids
    /// that could not be downloaded (or whose hash did not match).
    pub fn resource_packs_downloaded(&mut self, request: u64, failed: &[u128]) {
        let mut out = Vec::new();
        self.session.packs.on_download(request, failed, &mut out);
        run_packs(self, out);
    }

    /// The driver's answer to [`NetEvent::ReloadResourcePacks`].
    pub fn resource_packs_reloaded(&mut self, request: u64, success: bool) {
        let mut out = Vec::new();
        self.session.packs.on_reload(request, success, &mut out);
        run_packs(self, out);
    }

    /// Is a server resource pack prompt (`PackConfirmScreen`) waiting for an answer?
    pub fn pack_prompt_open(&self) -> bool {
        self.session.prompt.is_some()
    }

    /// The person answered the open `PackConfirmScreen` (its callback).
    pub fn answer_pack_prompt(&mut self, accept: bool) {
        let Some((requests, required)) = self.session.prompt.take() else { return };
        let mut out = Vec::new();
        if accept {
            self.session.options.server_packs = ServerPackStatus::Enabled;
            self.session.packs.allow_server_packs(&mut out);
        } else {
            self.session.packs.reject_server_packs(&mut out);
            if required {
                // connection.disconnect(...): nothing the manager reports after this is sent.
                run_packs(self, out);
                self.net_events.push(NetEvent::Disconnected("multiplayer.requiredTexturePrompt.disconnect".into()));
                return;
            }
            self.session.options.server_packs = ServerPackStatus::Disabled;
        }
        for (id, url, sha1) in requests {
            self.session.packs.push_pack(id, url, sha1, &mut out);
        }
        run_packs(self, out);
    }

    /// `Options.broadcastOptions()` after a settings change: tell the server if it differs from
    /// what it was last told (`ClientPacketListener.broadcastClientInformation`; play phase only,
    /// as vanilla requires a player).
    pub fn set_client_information(&mut self, information: ClientInformation) {
        self.cfg.information = information.clone();
        if self.state == Proto::Play && self.play.is_some() && self.session.remote_client_information.as_ref() != Some(&information) {
            self.send(Serverbound::Play(SP::ClientInformation(sb::ClientInformationPacket { information: information.clone() })));
            self.session.remote_client_information = Some(information);
        }
    }

    /// `ConnectScreen.startConnecting(..., new TransferState(cookies, ...))`: open the next
    /// connection after [`NetEvent::Transfer`], on a new socket to the announced address.
    /// Cookies and client-side chat history carry over; everything else starts fresh.
    pub fn start_transfer(&mut self, host: &str, port: u16) {
        self.cfg.host = host.to_owned();
        self.cfg.port = port;
        self.reset_connection();
        self.session.transferred = true;
        self.start();
    }
}

/// `setEncryption(setKeyPacket, decryptCipher, encryptCipher)`.
fn set_encryption(c: &mut Client, kx: KeyExchange) {
    c.send(Serverbound::Login(SL::Key(sb::Key { key_bytes: kx.encrypted_secret, encrypted_challenge: kx.encrypted_challenge })));
    c.net_events.push(NetEvent::EnableEncryption { secret: kx.secret });
}

/// `ClientHandshakePacketListenerImpl`.
pub(crate) fn handle_login(c: &mut Client, p: CL) {
    match p {
        CL::LoginCompression(p) => c.net_events.push(NetEvent::SetCompression(p.compression_threshold)),
        CL::LoginDisconnect(p) => c.net_events.push(NetEvent::Disconnected(p.reason_json)),
        CL::CustomQuery(q) => c.send(Serverbound::Login(SL::CustomQueryAnswer(sb::CustomQueryAnswer { transaction_id: q.transaction_id, payload: None }))),
        CL::CookieRequest(p) => {
            let payload = c.session.cookies.get(&p.key).cloned();
            send_common(c, &p.key, payload);
        }
        CL::Hello(p) => {
            // handleHello: "Protocol error" if the key material is unusable.
            match crypto::key_exchange(&p.server_id, &p.public_key, &p.challenge) {
                Err(e) => c.net_events.push(NetEvent::Disconnected(format!("Protocol error: {e}"))),
                Ok(kx) => {
                    if p.should_authenticate {
                        // Util.ioPool(): sessionService().joinServer(profileId, accessToken, digest)
                        let server_hash = kx.server_hash.clone();
                        c.session.pending_key = Some(kx);
                        c.net_events.push(NetEvent::JoinSession { server_hash });
                    } else {
                        set_encryption(c, kx);
                    }
                }
            }
        }
        CL::LoginFinished(p) => {
            // handleLoginFinished
            c.profile_id = p.game_profile.id;
            c.send(Serverbound::Login(SL::LoginAcknowledged(sb::LoginAcknowledged {})));
            c.state = Proto::Configuration;
            c.session.seen_code_of_conduct = false;
            c.send(Serverbound::Configuration(SC::CustomPayload(sb::CustomPayload::Brand(c.cfg.brand.clone()))));
            c.send(Serverbound::Configuration(SC::ClientInformation(sb::ClientInformationPacket { information: c.cfg.information.clone() })));
        }
    }
}

/// Packets `ClientCommonPacketListenerImpl` handles the same way in configuration and play.
/// Returns false if the packet is not one of them.
fn handle_common(c: &mut Client, p: Common<'_>) {
    match p {
        Common::Brand(b) => c.session.server_brand = Some(b.to_owned()),
        Common::CookieRequest(key) => {
            let payload = c.session.cookies.get(key).cloned();
            send_common(c, key, payload);
        }
        Common::StoreCookie(key, payload) => {
            c.session.cookies.insert(key.to_owned(), payload.to_vec());
        }
        Common::Transfer(host, port) => {
            // connection.disconnect("disconnect.transfer"); setReadOnly(); handleDisconnection():
            // the level and player are gone at once. ConnectScreen.startConnecting(...) follows.
            c.reset_connection();
            c.session.prompt = None;
            c.net_events.push(NetEvent::Transfer { host: host.to_owned(), port: port as u16 });
        }
        Common::ReportDetails(d) => c.session.custom_report_details = d.to_vec(),
        Common::Links(links) => {
            c.session.server_links = links.iter().filter(|l| valid_pack_url(l)).cloned().collect();
        }
        Common::PackPush(p) => {
            // handleResourcePackPush
            if !valid_pack_url(&p.url) {
                send_pack(c, p.id, Action::InvalidUrl);
                return;
            }
            let sha1 = (p.hash.len() == 40 && p.hash.chars().all(|ch| ch.is_ascii_hexdigit())).then(|| p.hash.to_ascii_lowercase());
            let status = c.session.options.server_packs;
            let mut out = Vec::new();
            // DownloadedPackSource.configureForServerControl: the manager's prompt status
            // follows the server entry's setting.
            c.session.packs.prompt = match (status, c.session.packs.prompt) {
                (ServerPackStatus::Enabled, _) => Prompt::Allowed,
                (ServerPackStatus::Disabled, _) => Prompt::Declined,
                (ServerPackStatus::Prompt { .. } | ServerPackStatus::Ask, x) => x,
            };
            let ask = matches!(status, ServerPackStatus::Prompt { .. } | ServerPackStatus::Ask) || p.required && status == ServerPackStatus::Disabled;
            if !ask {
                c.session.packs.push_pack(p.id, p.url.clone(), sha1, &mut out);
                run_packs(c, out);
                return;
            }
            drop(out);
            // addOrUpdatePackPrompt: the open prompt collects the request; the newest push decides
            // whether the screen shows the "required" variant.
            let mut requests = c.session.prompt.take().map(|(r, _)| r).unwrap_or_default();
            requests.push((p.id, p.url.clone(), sha1));
            c.session.prompt = Some((requests, p.required));
            match status {
                ServerPackStatus::Prompt { accept } => c.answer_pack_prompt(accept),
                // "Disabled" + a required pack: the prompt is shown; declining is the standing choice.
                ServerPackStatus::Disabled => c.answer_pack_prompt(false),
                _ => {}
            }
        }
        Common::PackPop(id) => {
            let mut out = Vec::new();
            c.session.packs.pop_pack(id, &mut out);
            run_packs(c, out);
        }
    }
}

enum Common<'a> {
    Brand(&'a str),
    CookieRequest(&'a str),
    StoreCookie(&'a str, &'a [u8]),
    Transfer(&'a str, i32),
    ReportDetails(&'a [(String, String)]),
    Links(Vec<String>),
    PackPush(&'a cb::play::ResourcePackPush),
    PackPop(Option<u128>),
}

/// `ClientConfigurationPacketListenerImpl`. Returns the packet back if the core has to handle it
/// (registry contents it needs, the protocol switch).
pub(crate) fn handle_configuration(c: &mut Client, p: &CC) {
    match p {
        CC::KeepAlive(p) => c.send(Serverbound::Configuration(SC::KeepAlive(sb::KeepAlive { id: p.id }))),
        CC::Ping(p) => c.send(Serverbound::Configuration(SC::Pong(sb::Pong { id: p.id }))),
        CC::Disconnect(p) => c.net_events.push(NetEvent::Disconnected(format!("{:?}", p.reason))),
        CC::CustomPayload(sb::CustomPayload::Brand(b)) => handle_common(c, Common::Brand(b)),
        CC::CookieRequest(p) => handle_common(c, Common::CookieRequest(&p.key)),
        CC::StoreCookie(p) => handle_common(c, Common::StoreCookie(&p.key, &p.payload)),
        CC::Transfer(p) => handle_common(c, Common::Transfer(&p.host, p.port)),
        CC::CustomReportDetails(p) => handle_common(c, Common::ReportDetails(&p.details)),
        CC::ServerLinks(p) => handle_common(c, Common::Links(p.links.iter().map(|l| l.link.clone()).collect())),
        CC::ResourcePackPush(p) => handle_common(c, Common::PackPush(p)),
        CC::ResourcePackPop(p) => handle_common(c, Common::PackPop(p.id)),
        CC::UpdateEnabledFeatures(p) => c.session.enabled_features = p.features.clone(),
        CC::UpdateTags(p) => c.tags.apply(c.v, &p.tags),
        CC::RegistryData(p) => c.registries.set(&p.registry, p.entries.iter().map(|e| e.id.clone()).collect()),
        CC::SelectKnownPacks(p) => {
            // KnownPacksManager.trySelectingPacks: the packs we also have, in the server's order.
            // A vanilla client has exactly the built-in packs of its own version.
            let ours = c.v.name();
            let selected: Vec<KnownPack> = p.known_packs.iter().filter(|k| k.namespace == "minecraft" && k.id == "core" && k.version == ours).cloned().collect();
            c.send(Serverbound::Configuration(SC::SelectKnownPacks(sb::SelectKnownPacks { known_packs: selected })));
        }
        CC::CodeOfConduct(_) => {
            if c.session.seen_code_of_conduct {
                // IllegalStateException("Server sent duplicate Code of Conduct")
                c.net_events.push(NetEvent::Disconnected("Server sent duplicate Code of Conduct".into()));
                return;
            }
            c.session.seen_code_of_conduct = true;
            if c.session.options.accept_code_of_conduct {
                c.send(Serverbound::Configuration(SC::AcceptCodeOfConduct(sb::AcceptCodeOfConduct {})));
            } else {
                c.net_events.push(NetEvent::Disconnected("multiplayer.disconnect.code_of_conduct".into()));
            }
        }
        // reset_chat drops the chat state saved across the reconfiguration (display only);
        // registry_data and finish_configuration are completed by the core.
        _ => {}
    }
}

/// The play-phase half of `ClientCommonPacketListenerImpl`, plus `handleUpdateTags`.
pub(crate) fn on_play_packet(c: &mut Client, p: &CP) {
    match p {
        CP::CustomPayload(sb::CustomPayload::Brand(b)) => handle_common(c, Common::Brand(b)),
        CP::CookieRequest(p) => handle_common(c, Common::CookieRequest(&p.key)),
        CP::StoreCookie(p) => handle_common(c, Common::StoreCookie(&p.key, &p.payload)),
        CP::Transfer(p) => handle_common(c, Common::Transfer(&p.host, p.port)),
        CP::CustomReportDetails(p) => handle_common(c, Common::ReportDetails(&p.details)),
        CP::ServerLinks(p) => handle_common(c, Common::Links(p.links.iter().map(|l| l.link.clone()).collect())),
        CP::ResourcePackPush(p) => handle_common(c, Common::PackPush(p)),
        CP::ResourcePackPop(p) => handle_common(c, Common::PackPop(p.id)),
        CP::UpdateTags(p) => c.tags.apply(c.v, &p.tags),
        CP::Login(_) => c.session.remote_client_information = None,
        CP::StartConfiguration(_) => {
            // The next configuration listener is new: its code-of-conduct flag starts unset.
            c.session.seen_code_of_conduct = false;
            c.session.remote_client_information = None;
        }
        _ => {}
    }
}
