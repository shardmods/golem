//! The client's requests to the driver (`golem_client::NetEvent`), fulfilled.
//!
//! The client core is sans-IO: where vanilla hops to `Util.ioPool()` (session join, profile key
//! fetch, resource-pack download) it emits a request and waits for an answer. Blocking work runs
//! on the runtime's worker pool (`ShardHandle::blocking`) and the answer is delivered back on the
//! bot's own shard thread, after which the bot writes whatever the answer produced at once, as
//! vanilla's continuation does on the pool thread.
//!
//! | request | vanilla | here |
//! |---|---|---|
//! | `JoinSession` | `ClientHandshakePacketListenerImpl.authenticateServer` on `ioPool` | with an [`Account`]: `POST session/minecraft/join` on the pool; without: answered at once with "invalid session" (what Mojang answers an offline launch's token) |
//! | `EnableEncryption` | `Connection.setEncryptionKey` right after the key packet | key set on both pipes after the key packet was written |
//! | `PrepareKeyPair` | `ProfileKeyPairManager.prepareKeyPair` (async) | with an account: the account's manager (cache, else `POST /player/certificates`); without: no key (`EMPTY_KEY_MANAGER`) |
//! | `DownloadResourcePacks` | `DownloadQueue.downloadBatch` with `createDownloadHeaders` | HTTP GET with the same headers, 250 MB cap, SHA-1 check; results cached per process by (url, hash) like vanilla's `downloads/` cache |
//! | `ReloadResourcePacks` | `ReloadInstance` over a few frames | answered `true` at the start of the next frame |
//! | `Transfer` | `ConnectScreen.startConnecting` with a `TransferState` | the socket closes, the address is resolved on the pool, the same `Client` reconnects with `start_transfer` |

use golem_auth::http::UreqTransport;
use golem_auth::keys::{PrepareAction, ProfileKeyPair, ProfileKeyPairManager, ServicesKeySet};
use golem_auth::services::MinecraftServices;
use golem_auth::{Instant, Secret};
use golem_client::session::PackDownload;
use golem_proto::Version;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// A Minecraft account a bot logs in with (online-mode servers, signed chat). Shared by every
/// connection of the bots that use it, like the one `User` of a game process.
pub struct Account {
    pub profile_id: u128,
    pub access_token: Secret,
    services: MinecraftServices<UreqTransport>,
    keys: Mutex<ProfileKeyPairManager>,
    services_keys: OnceLock<ServicesKeySet>,
}

impl Account {
    pub fn new(version: Version, profile_id: u128, access_token: Secret) -> Arc<Account> {
        Arc::new(Account {
            profile_id,
            access_token,
            services: MinecraftServices::new(version, UreqTransport),
            keys: Mutex::new(ProfileKeyPairManager::new(version)),
            services_keys: OnceLock::new(),
        })
    }

    /// `POST session/minecraft/join`; `Err` is the disconnect text vanilla shows.
    pub(crate) fn join(&self, server_hash: &str) -> Result<(), String> {
        self.services.authenticate_server(&self.access_token, self.profile_id, server_hash).map_err(|e| e.english())
    }

    /// `GET /publickeys`, once per process (vanilla fetches them at startup).
    pub(crate) fn services_keys(&self) -> ServicesKeySet {
        self.services_keys.get_or_init(|| self.services.fetch_services_keys()).clone()
    }

    pub(crate) fn services_keys_cached(&self) -> Option<ServicesKeySet> {
        self.services_keys.get().cloned()
    }

    /// `prepareKeyPair()` + the fetch it may need, blocking.
    pub(crate) fn key_pair(&self, now: Instant) -> Option<ProfileKeyPair> {
        let action = self.keys.lock().unwrap().prepare_key_pair(now);
        match action {
            PrepareAction::UseCached => self.keys.lock().unwrap().key_pair().cloned(),
            PrepareAction::Fetch => {
                let r = self.services.fetch_profile_key_pair(&self.access_token);
                self.keys.lock().unwrap().complete_fetch(r).cloned()
            }
        }
    }

    pub(crate) fn should_refresh_key_pair(&self, now: Instant) -> bool {
        self.keys.lock().unwrap().should_refresh_key_pair(now)
    }
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Account({:032x})", self.profile_id)
    }
}

/// What vanilla answers when its token is not accepted (an offline launch, `--accessToken 0`).
pub(crate) fn no_account_join_error() -> String {
    golem_auth::services::LoginFailed { detail: golem_auth::services::LoginFailedDetail::Translatable("disconnect.loginFailedInfo.invalidSession") }.english()
}

/// `SharedConstants.getCurrentVersion()` fields the pack downloader sends.
fn version_strings(v: Version) -> (&'static str, &'static str) {
    // (name/id, resource pack format) from each jar's version.json.
    match v {
        Version::V26_1 => ("26.1.2", "84.0"),
        Version::V26_2 => ("26.2", "88.0"),
        Version::V26_3 => ("26.3", "97.1"),
    }
}

const MAX_PACK_SIZE_BYTES: u64 = 262_144_000;

/// Process-wide download results by (url, announced hash), like vanilla's hash-keyed cache.
fn pack_cache() -> &'static Mutex<HashMap<(String, Option<String>), bool>> {
    static C: OnceLock<Mutex<HashMap<(String, Option<String>), bool>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Download each pack (blocking); returns the ids that failed.
pub(crate) fn download_packs(v: Version, name: &str, uuid: u128, packs: &[PackDownload]) -> Vec<u128> {
    let mut failed = Vec::new();
    for p in packs {
        let key = (p.url.clone(), p.sha1.as_ref().map(|s| s.to_ascii_lowercase()));
        let cached = pack_cache().lock().unwrap().get(&key).copied();
        let ok = match cached {
            Some(ok) => ok,
            None => {
                let ok = download_one(v, name, uuid, p);
                pack_cache().lock().unwrap().insert(key, ok);
                ok
            }
        };
        if !ok {
            failed.push(p.id);
        }
    }
    failed
}

fn download_one(v: Version, name: &str, uuid: u128, p: &PackDownload) -> bool {
    use sha1::{Digest, Sha1};
    use std::io::Read;
    let (ver, format) = version_strings(v);
    let agent = ureq::AgentBuilder::new().timeout_connect(std::time::Duration::from_secs(30)).timeout_read(std::time::Duration::from_secs(30)).build();
    let resp = agent
        .get(&p.url)
        .set("X-Minecraft-Username", name)
        .set("X-Minecraft-UUID", &format!("{uuid:032x}"))
        .set("X-Minecraft-Version", ver)
        .set("X-Minecraft-Version-ID", ver)
        .set("X-Minecraft-Pack-Format", format)
        .set("User-Agent", &format!("Minecraft Java/{ver}"))
        .call();
    let Ok(resp) = resp else { return false };
    let mut h = Sha1::new();
    let mut r = resp.into_reader().take(MAX_PACK_SIZE_BYTES + 1);
    let mut buf = vec![0u8; 64 << 10];
    let mut total = 0u64;
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                total += n as u64;
                h.update(&buf[..n]);
            }
            Err(_) => return false,
        }
    }
    if total > MAX_PACK_SIZE_BYTES {
        return false;
    }
    match &p.sha1 {
        Some(want) => {
            let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            got.eq_ignore_ascii_case(want)
        }
        None => true,
    }
}

/// The host name vanilla puts in the handshake: `InetSocketAddress.getHostName()` of the address
/// `ServerAddressResolver` built with `InetAddress.getByName(host)` (`ConnectScreen.connect`).
/// A name is kept as typed (SRV redirects are not followed here). For an IP literal Java does a
/// reverse lookup and keeps the name only if it resolves back to the same address
/// (`InetAddress.getHostFromNameService`); otherwise the literal's textual form
/// (`getHostAddress`: dotted IPv4, uncompressed lower-case IPv6). Blocking (DNS).
pub fn vanilla_handshake_host(host: &str, addr: std::net::IpAddr) -> String {
    use std::net::{IpAddr, ToSocketAddrs};
    let host_trim = host.trim_start_matches('[').trim_end_matches(']');
    let Ok(ip) = host_trim.parse::<IpAddr>() else { return host.to_owned() };
    let _ = addr;
    let literal = match ip {
        IpAddr::V4(v) => v.to_string(),
        IpAddr::V6(v) => v.segments().iter().map(|s| format!("{s:x}")).collect::<Vec<_>>().join(":"),
    };
    let Some(name) = reverse_lookup(ip) else { return literal };
    let confirmed = (name.as_str(), 0u16).to_socket_addrs().map(|mut a| a.any(|a| a.ip() == ip)).unwrap_or(false);
    if confirmed {
        name
    } else {
        literal
    }
}

fn reverse_lookup(ip: std::net::IpAddr) -> Option<String> {
    let sa = std::net::SocketAddr::new(ip, 0);
    let (storage, len) = match sa {
        std::net::SocketAddr::V4(v4) => {
            let mut s: libc::sockaddr_in = unsafe { std::mem::zeroed() };
            s.sin_family = libc::AF_INET as _;
            s.sin_addr = libc::in_addr { s_addr: u32::from_ne_bytes(v4.ip().octets()) };
            let mut st: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
            // SAFETY: sockaddr_in fits in sockaddr_storage.
            unsafe { std::ptr::copy_nonoverlapping(&s as *const _ as *const u8, &mut st as *mut _ as *mut u8, std::mem::size_of::<libc::sockaddr_in>()) };
            (st, std::mem::size_of::<libc::sockaddr_in>())
        }
        std::net::SocketAddr::V6(v6) => {
            let mut s: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
            s.sin6_family = libc::AF_INET6 as _;
            s.sin6_addr = libc::in6_addr { s6_addr: v6.ip().octets() };
            let mut st: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
            // SAFETY: sockaddr_in6 fits in sockaddr_storage.
            unsafe { std::ptr::copy_nonoverlapping(&s as *const _ as *const u8, &mut st as *mut _ as *mut u8, std::mem::size_of::<libc::sockaddr_in6>()) };
            (st, std::mem::size_of::<libc::sockaddr_in6>())
        }
    };
    let mut buf = [0 as libc::c_char; 1025];
    // SAFETY: valid sockaddr of `len` bytes, output buffer and its length.
    let r = unsafe { libc::getnameinfo(&storage as *const _ as *const libc::sockaddr, len as _, buf.as_mut_ptr(), buf.len() as _, std::ptr::null_mut(), 0, libc::NI_NAMEREQD) };
    if r != 0 {
        return None;
    }
    // SAFETY: getnameinfo wrote a NUL-terminated string.
    let s = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
    Some(s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn handshake_host() {
        let lo = "127.0.0.1".parse().unwrap();
        // Every lab tape connects to 127.0.0.1 and sends "localhost".
        assert_eq!(super::vanilla_handshake_host("127.0.0.1", lo), "localhost");
        assert_eq!(super::vanilla_handshake_host("Example.ORG", lo), "Example.ORG");
    }
}
