//! The I/O layer's part during a replay: answers to the client's driver requests
//! (`golem_client::NetEvent`, crates/client/ARCHITECTURE.md "Driver requests").
//!
//! What a real driver gets from the network (did the pack download succeed, when did the resource
//! reload finish, which host name the next connection's handshake carries) the replay takes from
//! the tape, at the moment vanilla shows the result: a download or reload is answered right before
//! the serverbound `resource_pack` packet in which vanilla reports it, a transfer is completed at
//! the tape's next handshake. Nothing golem *decides* comes from the tape.

use golem::tape::{Event, Proto, Tape};
use golem_client::{Client, NetEvent};
use golem_proto::sb::{ResourcePackAction as Action, SbConfigurationPacket as SC, SbPlayPacket as SP};
use golem_proto::{decode_serverbound, Serverbound, State, Version};

#[derive(Default)]
pub struct StandIn {
    downloads: Vec<(u64, Vec<u128>)>,
    reloads: Vec<(u64, Vec<u128>)>,
    pub transfer: Option<(String, u16)>,
    pub disconnected: Option<String>,
    /// Every serverbound `resource_pack` packet on the tape: (record index, pack id, action).
    pack_outs: Vec<(usize, u128, Action)>,
    /// How many answers came from the tape, by kind (reported like masks).
    pub answered: std::collections::BTreeMap<&'static str, u64>,
}

fn pack_action(state: State, v: Version, frame: &[u8]) -> Option<(u128, Action)> {
    match decode_serverbound(state, v, frame) {
        Ok(Serverbound::Play(SP::ResourcePack(p))) | Ok(Serverbound::Configuration(SC::ResourcePack(p))) => Some((p.id, p.action)),
        _ => None,
    }
}

fn state_of(p: Proto) -> Option<State> {
    match p {
        Proto::Play => Some(State::Play),
        Proto::Configuration => Some(State::Configuration),
        _ => None,
    }
}

impl StandIn {
    pub fn new(t: &Tape<'_>, v: Version) -> StandIn {
        let mut s = StandIn::default();
        for (i, r) in t.records().enumerate() {
            let Ok(r) = r else { break };
            if let Event::PacketOut(p) = r.event {
                if let Some(st) = state_of(p.proto) {
                    if let Some((id, a)) = pack_action(st, v, p.frame) {
                        s.pack_outs.push((i, id, a));
                    }
                }
            }
        }
        s
    }

    /// Take the requests the last client call made. Call after every `handle`/`tick`/`input`,
    /// before popping its frames (an immediate answer queues more frames after them).
    pub fn take_events(&mut self, c: &mut Client) {
        loop {
            let events = std::mem::take(&mut c.net_events);
            if events.is_empty() {
                return;
            }
            for ev in events {
                match ev {
                    NetEvent::DownloadResourcePacks { request, packs } => self.downloads.push((request, packs.iter().map(|p| p.id).collect())),
                    // Unloading only: nothing on the wire marks the end of that reload, and nothing
                    // waits on it but the next reload. Done at once.
                    NetEvent::ReloadResourcePacks { request, packs } if packs.is_empty() => c.resource_packs_reloaded(request, true),
                    NetEvent::ReloadResourcePacks { request, packs } => self.reloads.push((request, packs)),
                    NetEvent::Transfer { host, port } => self.transfer = Some((host, port)),
                    NetEvent::Disconnected(why) => self.disconnected = Some(why),
                    _ => {}
                }
            }
        }
    }

    /// Vanilla is about to be seen sending `frame` (record `index`): if it reports the end of a
    /// download or reload golem asked for, give golem that result now. Returns true if it did.
    pub fn before_packet_out(&mut self, c: &mut Client, index: usize, proto: Proto, v: Version, frame: &[u8]) -> bool {
        let Some(st) = state_of(proto) else { return false };
        let Some((id, action)) = pack_action(st, v, frame) else { return false };
        match action {
            Action::Downloaded | Action::FailedDownload => {
                let Some(k) = self.downloads.iter().position(|(_, ids)| ids.contains(&id)) else { return false };
                let (request, ids) = self.downloads.remove(k);
                // Which packs of the batch failed: vanilla's next report for each of them.
                let failed: Vec<u128> = ids
                    .iter()
                    .copied()
                    .filter(|pid| self.pack_outs.iter().find(|(i, x, _)| *i >= index && x == pid).is_some_and(|(_, _, a)| *a == Action::FailedDownload))
                    .collect();
                *self.answered.entry("resource pack download (result and timing from the tape)").or_default() += 1;
                c.resource_packs_downloaded(request, &failed);
                true
            }
            Action::SuccessfullyLoaded | Action::FailedReload => {
                let Some(k) = self.reloads.iter().position(|(_, ids)| ids.contains(&id)) else { return false };
                let (request, _) = self.reloads.remove(k);
                *self.answered.entry("resource reload (result and timing from the tape)").or_default() += 1;
                c.resource_packs_reloaded(request, action == Action::SuccessfullyLoaded);
                true
            }
            _ => false,
        }
    }
}
