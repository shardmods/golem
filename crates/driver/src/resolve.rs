//! Server addresses as vanilla resolves them: what is connected to, and what the handshake says.
//!
//! `ConnectScreen.connect` → `ServerNameResolver.DEFAULT.resolveAddress(ServerAddress)`:
//!
//! 1. `ServerAddress.parseString(text)`: Guava `HostAndPort.fromString(text).withDefaultPort(25565)`;
//!    an empty host or a parse error gives `server.invalid:25565`. `getHost()` is
//!    `IDN.toASCII(host)` ("" if that throws).
//! 2. `ServerAddressResolver.SYSTEM`: `InetAddress.getByName(getHost())` (IPv4 preferred, as with
//!    `java.net.preferIPv6Addresses=false`), with the port.
//! 3. `AddressCheck` (Mojang's server blocklist via patchy's `BlockedServers`): the original
//!    address and, if it resolved, its host name and IP must not be blocked, else "unknown host".
//! 4. `ServerRedirectHandler` (only when the port is 25565): a JNDI DNS query for the `SRV` record
//!    `_minecraft._tcp.<host>`; the first record's `"priority weight port target"` string becomes
//!    `ServerAddress(target, port)`. JNDI writes the target fully qualified, with its trailing dot.
//! 5. If there was a redirect, the target is resolved and checked instead (a failure there is a
//!    failure, even if the original name resolved).
//! 6. The handshake carries `InetSocketAddress.getHostName()` and `getPort()` of the result: the
//!    name as resolved (so `mc.example.com.` with the dot after an SRV redirect), or for an IP
//!    literal its forward-confirmed reverse-DNS name.
//!
//! `tests/address_golden.rs` checks the parsing, IDN and blocklist rules against the real Java
//! classes (`tools/AddressRef.java`); `tools/srv_test.py` checks the whole path against a DNS stub.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const DEFAULT_PORT: u16 = 25565;

/// `net.minecraft.client.multiplayer.resolver.ServerAddress`: the host as typed and a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAddress {
    pub host: String,
    pub port: u16,
}

impl ServerAddress {
    pub fn new(host: &str, port: u16) -> ServerAddress {
        ServerAddress { host: host.to_owned(), port }
    }

    /// `ServerAddress.INVALID`.
    pub fn invalid() -> ServerAddress {
        ServerAddress::new("server.invalid", DEFAULT_PORT)
    }

    /// `ServerAddress.parseString(input)`.
    pub fn parse(input: &str) -> ServerAddress {
        match host_and_port_from_string(input) {
            Some((host, port)) if !host.is_empty() => ServerAddress { host, port: port.unwrap_or(DEFAULT_PORT) },
            _ => ServerAddress::invalid(),
        }
    }

    /// `ServerAddress.getHost()`: `IDN.toASCII(host)`, or "" when that throws.
    pub fn ascii_host(&self) -> String {
        idn_to_ascii(&self.host).unwrap_or_default()
    }
}

/// Guava `HostAndPort.fromString`: `None` where it throws.
pub fn host_and_port_from_string(s: &str) -> Option<(String, Option<u16>)> {
    let (host, port_str): (String, Option<&str>) = if s.starts_with('[') {
        // getHostAndPortFromBracketedHost: a ':' somewhere before the last ']'.
        let colon = s.find(':')?;
        let close = s.rfind(']')?;
        if close <= colon {
            return None;
        }
        let host = &s[1..close];
        let after = &s[close + 1..];
        if after.is_empty() {
            (host.to_owned(), None)
        } else {
            let p = after.strip_prefix(':')?;
            if !p.chars().all(|c| c.is_numeric()) {
                return None;
            }
            (host.to_owned(), Some(p))
        }
    } else {
        match s.find(':') {
            Some(i) if !s[i + 1..].contains(':') => (s[..i].to_owned(), Some(&s[i + 1..])),
            _ => (s.to_owned(), None),
        }
    };
    let port = match port_str {
        None | Some("") => None,
        Some(p) => {
            // !startsWith("+") && CharMatcher.ascii().matchesAllOf(p), then Integer.parseInt
            if p.starts_with('+') || !p.is_ascii() {
                return None;
            }
            let v: i64 = java_parse_int(p)?;
            if !(0..=65535).contains(&v) {
                return None;
            }
            Some(v as u16)
        }
    };
    Some((host, port))
}

/// `Integer.parseInt` for ASCII input (a leading '-' or '+' sign, decimal digits, fits in i32).
fn java_parse_int(s: &str) -> Option<i64> {
    let (neg, digits) = match s.as_bytes().first()? {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i64 = 0;
    for b in digits.bytes() {
        v = v * 10 + (b - b'0') as i64;
        if v > i32::MAX as i64 + 1 {
            return None;
        }
    }
    let v = if neg { -v } else { v };
    if v < i32::MIN as i64 || v > i32::MAX as i64 {
        return None;
    }
    Some(v)
}

/// `ServerAddress.parsePort`: `Integer.parseInt(str.trim())`, 25565 if that fails.
fn parse_port(s: &str) -> i64 {
    java_parse_int(s.trim_matches(|c: char| c <= ' ')).unwrap_or(DEFAULT_PORT as i64)
}

/// `java.net.IDN.toASCII(input)` with no flags: labels split at `.` and its full-width forms,
/// ASCII labels kept as they are (1 to 63 characters), others through nameprep and punycode
/// (approximated by UTS 46 transitional processing). `None` where Java throws.
pub fn idn_to_ascii(input: &str) -> Option<String> {
    let is_dot = |c: char| matches!(c, '.' | '\u{3002}' | '\u{FF0E}' | '\u{FF61}');
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut p = 0;
    while p < chars.len() {
        let mut q = p;
        while q < chars.len() && !is_dot(chars[q]) {
            q += 1;
        }
        let label: String = chars[p..q].iter().collect();
        out.push_str(&idn_label(&label)?);
        if q != chars.len() {
            out.push('.');
        }
        p = q + 1;
    }
    Some(out)
}

fn idn_label(label: &str) -> Option<String> {
    if label.is_empty() {
        // "Empty label is not a legal name"
        return None;
    }
    let ascii = if label.is_ascii() {
        label.to_owned()
    } else {
        if label.to_ascii_lowercase().starts_with("xn--") {
            return None;
        }
        // IDNA2003 (Java's nameprep) maps the deviation characters (ß, ς, ZWJ/ZWNJ): UTS 46
        // transitional processing does the same.
        #[allow(deprecated)]
        let a = idna::Config::default().transitional_processing(true).use_std3_ascii_rules(false).check_hyphens(false).verify_dns_length(false).to_ascii(label).ok()?;
        if a.is_empty() || a.contains('.') {
            return None;
        }
        a
    };
    if ascii.chars().count() > 63 {
        // "The label in the input is too long"
        return None;
    }
    Some(ascii)
}

/// patchy's `BlockedServers`: SHA-1 hashes (lower-case hex) of blocked host patterns.
#[derive(Default, Debug)]
pub struct Blocklist {
    hashes: HashSet<String>,
}

impl Blocklist {
    pub fn from_hashes(lines: impl IntoIterator<Item = String>) -> Blocklist {
        Blocklist { hashes: lines.into_iter().collect() }
    }

    fn blocked(&self, s: &str) -> bool {
        use sha1::{Digest, Sha1};
        // toLowerCase(), then ISO-8859-1 bytes ('?' for what does not fit)
        let lower = s.to_lowercase();
        let bytes: Vec<u8> = lower.chars().map(|c| if (c as u32) < 256 { c as u32 as u8 } else { b'?' }).collect();
        let h: String = Sha1::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        self.hashes.contains(&h)
    }

    /// `BlockedServers.test(host)`.
    pub fn test(&self, host: &str) -> bool {
        if host.is_empty() || self.hashes.is_empty() {
            return false;
        }
        let mut s = host.strip_prefix("_minecraft._tcp.").unwrap_or(host);
        while s.ends_with('.') {
            s = &s[..s.len() - 1];
        }
        if self.blocked(s) {
            return true;
        }
        let mut parts: Vec<&str> = s.split('.').collect();
        let is_ip = parts.len() == 4 && parts.iter().all(|p| java_parse_int(p).map(|v| (0..=255).contains(&v)).unwrap_or(false));
        if !is_ip && self.blocked(&format!("*.{s}")) {
            return true;
        }
        while parts.len() > 1 {
            if is_ip {
                parts.pop();
            } else {
                parts.remove(0);
            }
            let cand = if is_ip { format!("{}.*", parts.join(".")) } else { format!("*.{}", parts.join(".")) };
            if self.blocked(&cand) {
                return true;
            }
        }
        false
    }
}

/// How a runtime resolves addresses.
#[derive(Debug)]
pub struct Resolver {
    /// DNS servers for SRV queries; `None`: the system's (`/etc/resolv.conf`), as JNDI uses.
    pub dns_servers: Option<Vec<SocketAddr>>,
    /// Fetch Mojang's blocklist on first use (`MojangBlockListSupplier`), as vanilla does at its
    /// first connect. Off: nothing is blocked.
    pub fetch_blocklist: bool,
    blocklist: OnceLock<Blocklist>,
    /// Test hook: answer `getByName` for these names instead of the system resolver.
    pub hosts: Mutex<Vec<(String, IpAddr)>>,
}

impl Default for Resolver {
    fn default() -> Self {
        Resolver { dns_servers: None, fetch_blocklist: true, blocklist: OnceLock::new(), hosts: Mutex::new(Vec::new()) }
    }
}

/// Where to connect and what the handshake says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub addr: SocketAddr,
    /// `InetSocketAddress.getHostName()`.
    pub host_name: String,
    pub port: u16,
}

/// `InetAddress.getByName(host)`: the address and the host name it carries (`None` for an IP
/// literal: `getHostName()` then does a reverse lookup).
fn get_by_name(r: &Resolver, host: &str) -> Option<(IpAddr, Option<String>)> {
    if host.is_empty() {
        // InetAddress.getByName("") is the loopback address, named "localhost".
        return Some((IpAddr::V4(Ipv4Addr::LOCALHOST), Some("localhost".into())));
    }
    let lit = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    if let Ok(ip) = lit.parse::<IpAddr>() {
        return Some((ip, None));
    }
    if let Some((_, ip)) = r.hosts.lock().unwrap().iter().find(|(n, _)| n.eq_ignore_ascii_case(host)) {
        return Some((*ip, Some(host.to_owned())));
    }
    let addrs: Vec<IpAddr> = (host, 0u16).to_socket_addrs().ok()?.map(|a| a.ip()).collect();
    // java.net.preferIPv6Addresses=false: IPv4 addresses first.
    let ip = addrs.iter().find(|a| a.is_ipv4()).or_else(|| addrs.first()).copied()?;
    Some((ip, Some(host.to_owned())))
}

impl Resolver {
    pub fn new(dns_servers: Option<Vec<SocketAddr>>, fetch_blocklist: bool) -> Resolver {
        Resolver { dns_servers, fetch_blocklist, ..Default::default() }
    }

    fn blocklist(&self) -> &Blocklist {
        self.blocklist.get_or_init(|| if self.fetch_blocklist { fetch_blocklist().unwrap_or_default() } else { Blocklist::default() })
    }

    /// `ServerAddressResolver.SYSTEM.resolve`.
    fn resolve_system(&self, a: &ServerAddress) -> Option<Resolved> {
        let (ip, name) = get_by_name(self, &a.ascii_host())?;
        let host_name = name.unwrap_or_else(|| crate::requests::vanilla_handshake_host(&ip.to_string(), ip));
        Some(Resolved { addr: SocketAddr::new(ip, a.port), host_name, port: a.port })
    }

    fn allowed_resolved(&self, r: &Resolved) -> bool {
        let bl = self.blocklist();
        !(bl.test(&r.host_name) || bl.test(&java_host_address(r.addr.ip())))
    }

    /// `ServerNameResolver.resolveAddress`.
    pub fn resolve(&self, a: &ServerAddress) -> Option<Resolved> {
        let mut resolved = self.resolve_system(a);
        let allowed = resolved.as_ref().map(|r| self.allowed_resolved(r)).unwrap_or(true) && !self.blocklist().test(&a.ascii_host());
        if !allowed {
            return None;
        }
        if let Some(redirect) = self.lookup_redirect(a) {
            resolved = self.resolve_system(&redirect).filter(|r| self.allowed_resolved(r));
        }
        resolved
    }

    /// `ServerRedirectHandler.createDnsSrvRedirectHandler()`'s lookup.
    pub fn lookup_redirect(&self, a: &ServerAddress) -> Option<ServerAddress> {
        if a.port != DEFAULT_PORT {
            return None;
        }
        let servers = match &self.dns_servers {
            Some(s) => s.clone(),
            None => system_dns_servers(),
        };
        let value = srv_query(&format!("_minecraft._tcp.{}", a.ascii_host()), &servers)?;
        let args: Vec<&str> = value.splitn(4, ' ').collect();
        if args.len() < 4 {
            return None;
        }
        let port = parse_port(args[2]);
        // new ServerAddress(host, port) -> HostAndPort.fromParts: valid port, host without a port
        if !(0..=65535).contains(&port) {
            return None;
        }
        match host_and_port_from_string(args[3]) {
            Some((_, None)) => {}
            _ => return None,
        }
        Some(ServerAddress::new(args[3], port as u16))
    }
}

/// `InetAddress.getHostAddress()`: dotted IPv4, IPv6 as eight uncompressed lower-case groups.
fn java_host_address(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v) => v.to_string(),
        IpAddr::V6(v) => v.segments().iter().map(|s| format!("{s:x}")).collect::<Vec<_>>().join(":"),
    }
}

/// `MojangBlockListSupplier.createBlockList`: one line per SHA-1, `None` on any failure.
fn fetch_blocklist() -> Option<Blocklist> {
    use std::io::Read;
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(10)).timeout_read(Duration::from_secs(10)).build();
    let resp = agent.get("https://sessionserver.mojang.com/blockedservers").call().ok()?;
    let mut body = String::new();
    resp.into_reader().take(16 << 20).read_to_string(&mut body).ok()?;
    Some(Blocklist::from_hashes(body.lines().map(|l| l.to_owned())))
}

/// The `nameserver` lines of /etc/resolv.conf (what JNDI's `dns:` URL uses), port 53.
pub fn system_dns_servers() -> Vec<SocketAddr> {
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("nameserver"))
        .filter_map(|ip| ip.trim().parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, 53))
        .collect()
}

/// JNDI `DnsContext.getAttributes(name, {"SRV"})` with `com.sun.jndi.dns.timeout.retries=1`: one
/// UDP query per server (1 s timeout), the first answer wins; the `srv` attribute's first value
/// as JNDI renders it (`"priority weight port target."`). TCP fallback on truncation is not done.
pub fn srv_query(name: &str, servers: &[SocketAddr]) -> Option<String> {
    let id: u16 = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0) & 0xffff) as u16;
    let mut q = Vec::with_capacity(64);
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // RD; QDCOUNT 1
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&[0, 33, 0, 1]); // SRV, IN
    for server in servers {
        let bind = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let Ok(sock) = UdpSocket::bind(bind) else { continue };
        let _ = sock.set_read_timeout(Some(Duration::from_millis(1000)));
        if sock.send_to(&q, server).is_err() {
            continue;
        }
        let mut buf = [0u8; 4096];
        let n = loop {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) if from == *server && n >= 12 && buf[..2] == id.to_be_bytes() => break Some(n),
                Ok(_) => continue,
                Err(_) => break None,
            }
        };
        let Some(n) = n else { continue };
        return parse_srv_answer(&buf[..n]);
    }
    None
}

fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut end = None;
    let mut jumps = 0;
    loop {
        let len = *msg.get(pos)? as usize;
        if len & 0xc0 == 0xc0 {
            let ptr = ((len & 0x3f) << 8) | *msg.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = ptr;
            jumps += 1;
            if jumps > 64 {
                return None;
            }
            continue;
        }
        if len == 0 {
            end.get_or_insert(pos + 1);
            break;
        }
        let label = msg.get(pos + 1..pos + 1 + len)?;
        for &b in label {
            // DnsName escapes '.' and '\' inside a label
            if b == b'.' || b == b'\\' {
                out.push('\\');
            }
            out.push(b as char);
        }
        out.push('.');
        pos += 1 + len;
    }
    if out.is_empty() {
        out.push('.');
    }
    Some((out, end?))
}

fn parse_srv_answer(msg: &[u8]) -> Option<String> {
    let flags = u16::from_be_bytes([msg[2], msg[3]]);
    if flags & 0x000f != 0 {
        return None; // NXDOMAIN, SERVFAIL, ...: JNDI throws
    }
    let qd = u16::from_be_bytes([msg[4], msg[5]]) as usize;
    let an = u16::from_be_bytes([msg[6], msg[7]]) as usize;
    let mut pos = 12;
    for _ in 0..qd {
        let (_, p) = read_name(msg, pos)?;
        pos = p + 4;
    }
    for _ in 0..an {
        let (_, p) = read_name(msg, pos)?;
        let rtype = u16::from_be_bytes([*msg.get(p)?, *msg.get(p + 1)?]);
        let rdlen = u16::from_be_bytes([*msg.get(p + 8)?, *msg.get(p + 9)?]) as usize;
        let rd = p + 10;
        if rtype == 33 && rdlen >= 7 {
            let prio = u16::from_be_bytes([msg[rd], msg[rd + 1]]);
            let weight = u16::from_be_bytes([msg[rd + 2], msg[rd + 3]]);
            let port = u16::from_be_bytes([msg[rd + 4], msg[rd + 5]]);
            let (target, _) = read_name(msg, rd + 6)?;
            return Some(format!("{prio} {weight} {port} {target}"));
        }
        pos = rd + rdlen;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_like_guava() {
        assert_eq!(ServerAddress::parse("mc.example.com"), ServerAddress::new("mc.example.com", 25565));
        assert_eq!(ServerAddress::parse("mc.example.com:25570"), ServerAddress::new("mc.example.com", 25570));
        assert_eq!(ServerAddress::parse("[::1]:25570"), ServerAddress::new("::1", 25570));
        assert_eq!(ServerAddress::parse("::1"), ServerAddress::new("::1", 25565));
        assert_eq!(ServerAddress::parse("host:"), ServerAddress::new("host", 25565));
        assert_eq!(ServerAddress::parse("host:99999"), ServerAddress::invalid());
        assert_eq!(ServerAddress::parse(":25565"), ServerAddress::invalid());
        assert_eq!(ServerAddress::parse("a.b.").ascii_host(), "a.b.");
    }

    #[test]
    fn srv_answer() {
        // _minecraft._tcp.x SRV 0 5 25599 localhost.
        let mut m = vec![0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        let qname = 12;
        for l in ["_minecraft", "_tcp", "x"] {
            m.push(l.len() as u8);
            m.extend_from_slice(l.as_bytes());
        }
        m.extend_from_slice(&[0, 0, 33, 0, 1]);
        m.extend_from_slice(&[0xc0, qname as u8, 0, 33, 0, 1, 0, 0, 0, 60]);
        let rdata = [&[0u8, 0, 0, 5, 0x63, 0xdf][..], &[9], b"localhost", &[0]].concat();
        m.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        m.extend_from_slice(&rdata);
        assert_eq!(parse_srv_answer(&m).as_deref(), Some("0 5 25567 localhost."));
    }
}
