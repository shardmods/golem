//! Microsoft account login for a headless tool: OAuth 2.0 **device code** flow → Xbox Live user
//! token → XSTS token → `login_with_xbox` → Minecraft profile.
//!
//! This is the launcher's job in the vanilla world (the game only ever receives
//! `--accessToken/--uuid/--username`), so nothing here is "what the client sends a server";
//! it follows the publicly documented scheme and what third-party launchers do.
//!
//! # Client ids
//!
//! Minecraft services only accept Xbox tokens obtained through an *approved* application id.
//! Two practical choices, both configurable through [`MsaConfig`]:
//!
//! * [`MsaConfig::live_nintendo_switch`] (default): the first-party "Minecraft for Nintendo Switch"
//!   title id `00000000441cc96b` on the legacy `login.live.com` endpoints with scope
//!   `service::user.auth.xboxlive.com::MBI_SSL`. Works without registering anything; widely used
//!   by headless clients. The Xbox `RpsTicket` is the bare access token.
//! * [`MsaConfig::azure`]: your own Azure app registration (personal accounts, "public client
//!   flows" enabled) on `login.microsoftonline.com/consumers` with scope
//!   `XboxLive.signin offline_access`. New registrations must be approved by Mojang
//!   (<https://aka.ms/mce-reviewappid>) or `login_with_xbox` answers 403. The `RpsTicket` is
//!   `d=<access token>`.
//!
//! # Secrets
//!
//! Tokens live in [`Secret`]s (never `Debug`-printed) and nothing here logs or writes to disk.
//! The refresh token is handed to the caller's [`TokenStore`].

use crate::http::{form_encode, HttpRequest, HttpResponse, HttpTransport};
use crate::services::Endpoints;
use crate::util::{parse_uuid, Instant, Secret};
use serde_json::{json, Value};
use std::fmt;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MsaFlavor {
    /// Microsoft identity platform v2 (`login.microsoftonline.com/<tenant>/oauth2/v2.0/…`).
    /// The tenant must be `consumers` for `XboxLive.signin`.
    Azure { tenant: String },
    /// Legacy Microsoft account endpoints (`login.live.com/oauth20_connect.srf`, `oauth20_token.srf`).
    Live,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsaConfig {
    pub client_id: String,
    pub flavor: MsaFlavor,
    pub scope: String,
    /// Prepended to the Microsoft access token to form the Xbox `RpsTicket` (`"d="` for Azure apps,
    /// empty for first-party title ids).
    pub rps_ticket_prefix: String,
    /// Sent on every login request. Launcher-like by default.
    pub user_agent: String,
}

impl Default for MsaConfig {
    fn default() -> Self {
        Self::live_nintendo_switch()
    }
}

impl MsaConfig {
    pub const NINTENDO_SWITCH_CLIENT_ID: &'static str = "00000000441cc96b";

    pub fn live_nintendo_switch() -> Self {
        MsaConfig {
            client_id: Self::NINTENDO_SWITCH_CLIENT_ID.to_owned(),
            flavor: MsaFlavor::Live,
            scope: "service::user.auth.xboxlive.com::MBI_SSL".to_owned(),
            rps_ticket_prefix: String::new(),
            user_agent: "golem".to_owned(),
        }
    }
    /// A custom (Mojang-approved) Azure application.
    pub fn azure(client_id: impl Into<String>) -> Self {
        MsaConfig {
            client_id: client_id.into(),
            flavor: MsaFlavor::Azure { tenant: "consumers".to_owned() },
            scope: "XboxLive.signin offline_access".to_owned(),
            rps_ticket_prefix: "d=".to_owned(),
            user_agent: "golem".to_owned(),
        }
    }
    fn device_code_url(&self) -> String {
        match &self.flavor {
            MsaFlavor::Azure { tenant } => format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/devicecode"),
            MsaFlavor::Live => "https://login.live.com/oauth20_connect.srf".to_owned(),
        }
    }
    fn token_url(&self) -> String {
        match &self.flavor {
            MsaFlavor::Azure { tenant } => format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token"),
            MsaFlavor::Live => "https://login.live.com/oauth20_token.srf".to_owned(),
        }
    }
}

pub const XBOX_USER_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
pub const XSTS_AUTHORIZE_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const XSTS_RELYING_PARTY: &str = "rp://api.minecraftservices.com/";

/// Where the refresh token lives between runs. Implement it over your secret store of choice
/// (OS keychain, a secrets broker, …); this crate never persists anything itself.
pub trait TokenStore {
    fn load_refresh_token(&mut self) -> Option<Secret>;
    fn save_refresh_token(&mut self, token: &Secret);
    /// Called when the stored token was rejected (`invalid_grant`).
    fn clear_refresh_token(&mut self);
}

/// Keeps the refresh token in memory only.
#[derive(Default)]
pub struct MemoryTokenStore(pub Option<Secret>);

impl TokenStore for MemoryTokenStore {
    fn load_refresh_token(&mut self) -> Option<Secret> {
        self.0.clone()
    }
    fn save_refresh_token(&mut self, token: &Secret) {
        self.0 = Some(token.clone());
    }
    fn clear_refresh_token(&mut self) {
        self.0 = None;
    }
}

/// What to show the user: open `verification_uri` and type `user_code`.
#[derive(Clone, Debug)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    /// Seconds until the code expires.
    pub expires_in: u64,
    /// Minimum seconds between polls.
    pub interval: u64,
    /// Microsoft's ready-made instruction text (Azure flavor only).
    pub message: Option<String>,
    device_code: Secret,
}

#[derive(Clone, Debug)]
pub struct MsaTokens {
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
    pub expires_in: u64,
}

#[derive(Clone, Debug)]
pub struct XboxToken {
    pub token: Secret,
    /// `DisplayClaims.xui[0].uhs`.
    pub user_hash: String,
}

/// A logged-in Minecraft account: everything the game needs (`User`): bearer token, profile id, name.
#[derive(Clone, Debug)]
pub struct MinecraftSession {
    pub access_token: Secret,
    pub uuid: u128,
    pub name: String,
    /// When the access token stops working (`expires_in`, normally 24 h), if known.
    pub expires_at: Option<Instant>,
}

impl MinecraftSession {
    /// Inject a session obtained elsewhere (another launcher, a token broker).
    pub fn from_token(access_token: impl Into<String>, uuid: u128, name: impl Into<String>) -> Self {
        MinecraftSession { access_token: Secret::new(access_token), uuid, name: name.into(), expires_at: None }
    }
    /// Same, with the uuid in text form (dashed or not).
    pub fn from_token_str(access_token: impl Into<String>, uuid: &str, name: impl Into<String>) -> Option<Self> {
        Some(Self::from_token(access_token, parse_uuid(uuid)?, name))
    }
    pub fn is_expired(&self, now: Instant) -> bool {
        self.expires_at.is_some_and(|e| e <= now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MsaError {
    Transport(String),
    /// An OAuth error response (`error` code only; descriptions can echo request data and are dropped).
    OAuth { step: &'static str, error: String },
    /// The user declined, or the code ran out.
    DeviceFlowDeclined,
    DeviceFlowExpired,
    /// The stored refresh token is no longer valid; a fresh device login is needed.
    RefreshTokenRejected,
    /// XSTS refused the account. See [`MsaError::xsts_reason`].
    Xsts { xerr: u64 },
    /// `login_with_xbox` answered 403: the client id is not approved for Minecraft services.
    ClientIdNotApproved,
    /// The account has no Java Edition profile (does not own the game or never set a name).
    NoMinecraftProfile,
    Http { step: &'static str, status: u16 },
    BadResponse { step: &'static str },
}

impl MsaError {
    /// Human explanation of the well-known XSTS `XErr` codes.
    pub fn xsts_reason(xerr: u64) -> &'static str {
        match xerr {
            2148916227 => "this account is banned from Xbox",
            2148916229 => "this account is restricted by a guardian from playing online",
            2148916233 => "this Microsoft account has no Xbox profile; sign up at xbox.com first",
            2148916234 => "the Xbox terms of service have not been accepted for this account",
            2148916235 => "Xbox Live is not available in this account's country/region",
            2148916236 | 2148916237 => "this account needs adult verification on the Xbox website",
            2148916238 => "this is a child account that must be added to a family by an adult",
            _ => "Xbox Live refused the account",
        }
    }
}

impl fmt::Display for MsaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MsaError::Transport(e) => write!(f, "network error: {e}"),
            MsaError::OAuth { step, error } => write!(f, "{step}: Microsoft returned {error}"),
            MsaError::DeviceFlowDeclined => f.write_str("the sign-in request was declined"),
            MsaError::DeviceFlowExpired => f.write_str("the sign-in code expired before it was used"),
            MsaError::RefreshTokenRejected => f.write_str("the saved Microsoft login is no longer valid; sign in again"),
            MsaError::Xsts { xerr } => write!(f, "{} (XErr {xerr})", Self::xsts_reason(*xerr)),
            MsaError::ClientIdNotApproved => f.write_str("this application id is not approved for Minecraft services (403 from login_with_xbox)"),
            MsaError::NoMinecraftProfile => f.write_str("this account has no Minecraft: Java Edition profile"),
            MsaError::Http { step, status } => write!(f, "{step}: HTTP {status}"),
            MsaError::BadResponse { step } => write!(f, "{step}: unexpected response"),
        }
    }
}
impl std::error::Error for MsaError {}

#[derive(Debug)]
pub enum DevicePoll {
    /// `authorization_pending`: ask again after `interval`.
    Pending,
    /// `slow_down`: add 5 seconds to the interval (RFC 8628 §3.5) and ask again.
    SlowDown,
    Complete(MsaTokens),
}

pub struct MsaClient<T: HttpTransport> {
    pub config: MsaConfig,
    pub endpoints: Endpoints,
    pub http: T,
}

fn json_of(step: &'static str, r: &HttpResponse) -> Result<Value, MsaError> {
    serde_json::from_slice(&r.body).map_err(|_| MsaError::BadResponse { step })
}
fn str_field(step: &'static str, v: &Value, k: &str) -> Result<String, MsaError> {
    v.get(k).and_then(Value::as_str).map(str::to_owned).ok_or(MsaError::BadResponse { step })
}

impl<T: HttpTransport> MsaClient<T> {
    pub fn new(config: MsaConfig, http: T) -> Self {
        MsaClient { config, endpoints: Endpoints::prod(), http }
    }

    fn send(&self, req: HttpRequest) -> Result<HttpResponse, MsaError> {
        self.http.send(&req).map_err(|e| MsaError::Transport(e.0))
    }
    fn form(&self, url: String, pairs: &[(&str, &str)]) -> HttpRequest {
        HttpRequest::new("POST", url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header("Accept", "application/json")
            .header("User-Agent", self.config.user_agent.clone())
            .body(form_encode(pairs))
    }
    fn json(&self, url: &str, body: &Value) -> HttpRequest {
        HttpRequest::new("POST", url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .header("User-Agent", self.config.user_agent.clone())
            .body(body.to_string())
    }

    /// Step 1: ask Microsoft for a device code.
    pub fn start_device_flow(&self) -> Result<DeviceCode, MsaError> {
        const STEP: &str = "device code request";
        let c = &self.config;
        let req = match c.flavor {
            MsaFlavor::Azure { .. } => self.form(c.device_code_url(), &[("client_id", &c.client_id), ("scope", &c.scope)]),
            MsaFlavor::Live => self.form(c.device_code_url(), &[("scope", &c.scope), ("client_id", &c.client_id), ("response_type", "device_code")]),
        };
        let r = self.send(req)?;
        let v = json_of(STEP, &r)?;
        if r.status >= 400 {
            return Err(match v.get("error").and_then(Value::as_str) {
                Some(e) => MsaError::OAuth { step: STEP, error: e.to_owned() },
                None => MsaError::Http { step: STEP, status: r.status },
            });
        }
        Ok(DeviceCode {
            user_code: str_field(STEP, &v, "user_code")?,
            verification_uri: str_field(STEP, &v, "verification_uri")?,
            expires_in: v.get("expires_in").and_then(Value::as_u64).unwrap_or(900),
            interval: v.get("interval").and_then(Value::as_u64).unwrap_or(5),
            message: v.get("message").and_then(Value::as_str).map(str::to_owned),
            device_code: Secret::new(str_field(STEP, &v, "device_code")?),
        })
    }

    fn tokens(step: &'static str, v: &Value) -> Result<MsaTokens, MsaError> {
        Ok(MsaTokens {
            access_token: Secret::new(str_field(step, v, "access_token")?),
            refresh_token: v.get("refresh_token").and_then(Value::as_str).map(Secret::new),
            expires_in: v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600),
        })
    }

    /// Step 2: one poll of the token endpoint.
    pub fn poll_device_flow(&self, code: &DeviceCode) -> Result<DevicePoll, MsaError> {
        const STEP: &str = "device code poll";
        let c = &self.config;
        let req = self.form(
            c.token_url(),
            &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("client_id", &c.client_id), ("device_code", code.device_code.expose())],
        );
        let r = self.send(req)?;
        let v = json_of(STEP, &r)?;
        if r.status < 400 && v.get("access_token").is_some() {
            return Ok(DevicePoll::Complete(Self::tokens(STEP, &v)?));
        }
        match v.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => Ok(DevicePoll::Pending),
            Some("slow_down") => Ok(DevicePoll::SlowDown),
            Some("authorization_declined") | Some("access_denied") => Err(MsaError::DeviceFlowDeclined),
            Some("expired_token") | Some("bad_verification_code") => Err(MsaError::DeviceFlowExpired),
            Some(e) => Err(MsaError::OAuth { step: STEP, error: e.to_owned() }),
            None => Err(MsaError::Http { step: STEP, status: r.status }),
        }
    }

    /// Polls until the user finishes, declines, or the code expires. `sleep` is the caller's
    /// delay function (`std::thread::sleep` for a simple blocking tool).
    pub fn wait_for_device_flow(&self, code: &DeviceCode, mut sleep: impl FnMut(Duration)) -> Result<MsaTokens, MsaError> {
        let mut interval = code.interval.max(1);
        let mut waited = 0u64;
        loop {
            if waited >= code.expires_in {
                return Err(MsaError::DeviceFlowExpired);
            }
            sleep(Duration::from_secs(interval));
            waited += interval;
            match self.poll_device_flow(code)? {
                DevicePoll::Pending => {}
                DevicePoll::SlowDown => interval += 5,
                DevicePoll::Complete(t) => return Ok(t),
            }
        }
    }

    /// Exchange a refresh token for new Microsoft tokens (the response carries a rotated refresh token).
    pub fn refresh(&self, refresh_token: &Secret) -> Result<MsaTokens, MsaError> {
        const STEP: &str = "token refresh";
        let c = &self.config;
        let req = self.form(c.token_url(), &[("grant_type", "refresh_token"), ("client_id", &c.client_id), ("refresh_token", refresh_token.expose()), ("scope", &c.scope)]);
        let r = self.send(req)?;
        let v = json_of(STEP, &r)?;
        if r.status < 400 && v.get("access_token").is_some() {
            return Self::tokens(STEP, &v);
        }
        match v.get("error").and_then(Value::as_str) {
            Some("invalid_grant") => Err(MsaError::RefreshTokenRejected),
            Some(e) => Err(MsaError::OAuth { step: STEP, error: e.to_owned() }),
            None => Err(MsaError::Http { step: STEP, status: r.status }),
        }
    }

    fn xbox_token(step: &'static str, v: &Value) -> Result<XboxToken, MsaError> {
        let uhs = v.get("DisplayClaims").and_then(|d| d.get("xui")).and_then(|x| x.get(0)).and_then(|x| x.get("uhs")).and_then(Value::as_str);
        Ok(XboxToken { token: Secret::new(str_field(step, v, "Token")?), user_hash: uhs.ok_or(MsaError::BadResponse { step })?.to_owned() })
    }

    /// Step 3: Microsoft access token → Xbox Live user token.
    pub fn xbox_authenticate(&self, msa_access_token: &Secret) -> Result<XboxToken, MsaError> {
        const STEP: &str = "Xbox Live sign-in";
        let body = json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("{}{}", self.config.rps_ticket_prefix, msa_access_token.expose()),
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT",
        });
        let r = self.send(self.json(XBOX_USER_AUTH_URL, &body).header("x-xbl-contract-version", "1"))?;
        if r.status >= 400 {
            return Err(MsaError::Http { step: STEP, status: r.status });
        }
        Self::xbox_token(STEP, &json_of(STEP, &r)?)
    }

    /// Step 4: Xbox user token → XSTS token for the Minecraft relying party.
    pub fn xsts_authorize(&self, xbox: &XboxToken) -> Result<XboxToken, MsaError> {
        const STEP: &str = "XSTS authorization";
        let body = json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbox.token.expose()] },
            "RelyingParty": XSTS_RELYING_PARTY,
            "TokenType": "JWT",
        });
        let r = self.send(self.json(XSTS_AUTHORIZE_URL, &body).header("x-xbl-contract-version", "1"))?;
        if r.status == 401 {
            if let Some(xerr) = json_of(STEP, &r).ok().and_then(|v| v.get("XErr").and_then(Value::as_u64)) {
                return Err(MsaError::Xsts { xerr });
            }
        }
        if r.status >= 400 {
            return Err(MsaError::Http { step: STEP, status: r.status });
        }
        Self::xbox_token(STEP, &json_of(STEP, &r)?)
    }

    /// Step 5: XSTS token → Minecraft access token (`identityToken = "XBL3.0 x=<uhs>;<xsts>"`).
    /// Returns the token and its lifetime in seconds.
    pub fn minecraft_login(&self, xsts: &XboxToken) -> Result<(Secret, u64), MsaError> {
        const STEP: &str = "Minecraft sign-in";
        let body = json!({ "identityToken": format!("XBL3.0 x={};{}", xsts.user_hash, xsts.token.expose()) });
        let r = self.send(self.json(&self.endpoints.login_with_xbox, &body))?;
        if r.status == 403 {
            return Err(MsaError::ClientIdNotApproved);
        }
        if r.status >= 400 {
            return Err(MsaError::Http { step: STEP, status: r.status });
        }
        let v = json_of(STEP, &r)?;
        Ok((Secret::new(str_field(STEP, &v, "access_token")?), v.get("expires_in").and_then(Value::as_u64).unwrap_or(86400)))
    }

    /// Step 6: `GET /minecraft/profile` → (uuid, name).
    pub fn minecraft_profile(&self, access_token: &Secret) -> Result<(u128, String), MsaError> {
        const STEP: &str = "Minecraft profile lookup";
        let req = HttpRequest::new("GET", self.endpoints.minecraft_profile.clone())
            .header("Authorization", format!("Bearer {}", access_token.expose()))
            .header("Accept", "application/json")
            .header("User-Agent", self.config.user_agent.clone());
        let r = self.send(req)?;
        if r.status == 404 {
            return Err(MsaError::NoMinecraftProfile);
        }
        if r.status >= 400 {
            return Err(MsaError::Http { step: STEP, status: r.status });
        }
        let v = json_of(STEP, &r)?;
        let id = parse_uuid(&str_field(STEP, &v, "id")?).ok_or(MsaError::BadResponse { step: STEP })?;
        Ok((id, str_field(STEP, &v, "name")?))
    }

    /// `GET /entitlements/mcstore`: does the account own the game? (Game Pass accounts can have a
    /// profile with an empty list, so [`Self::minecraft_profile`] is the authoritative check.)
    pub fn owns_minecraft(&self, access_token: &Secret) -> Result<bool, MsaError> {
        const STEP: &str = "entitlements lookup";
        let req = HttpRequest::new("GET", self.endpoints.entitlements.clone())
            .header("Authorization", format!("Bearer {}", access_token.expose()))
            .header("Accept", "application/json")
            .header("User-Agent", self.config.user_agent.clone());
        let r = self.send(req)?;
        if r.status >= 400 {
            return Err(MsaError::Http { step: STEP, status: r.status });
        }
        Ok(json_of(STEP, &r)?.get("items").and_then(Value::as_array).is_some_and(|a| !a.is_empty()))
    }

    /// Steps 3–6 for a Microsoft access token. `now` stamps the session's expiry.
    pub fn minecraft_session(&self, msa_access_token: &Secret, now: Instant) -> Result<MinecraftSession, MsaError> {
        let xbl = self.xbox_authenticate(msa_access_token)?;
        let xsts = self.xsts_authorize(&xbl)?;
        let (access_token, expires_in) = self.minecraft_login(&xsts)?;
        let (uuid, name) = self.minecraft_profile(&access_token)?;
        Ok(MinecraftSession { access_token, uuid, name, expires_at: Some(now.plus_secs(expires_in as i64)) })
    }

    /// The whole login for a headless tool.
    ///
    /// 1. If `store` has a refresh token, try it silently.
    /// 2. Otherwise (or if it was rejected) start a device-code login: `prompt` receives the code
    ///    and URL to show the user, then this polls (using `sleep`) until they finish.
    /// 3. The (rotated) refresh token is saved to `store`.
    pub fn login(&self, store: &mut dyn TokenStore, prompt: impl FnOnce(&DeviceCode), sleep: impl FnMut(Duration)) -> Result<MinecraftSession, MsaError> {
        let mut tokens = None;
        if let Some(rt) = store.load_refresh_token() {
            match self.refresh(&rt) {
                Ok(t) => tokens = Some(t),
                Err(MsaError::RefreshTokenRejected) => store.clear_refresh_token(),
                Err(e) => return Err(e),
            }
        }
        let tokens = match tokens {
            Some(t) => t,
            None => {
                let code = self.start_device_flow()?;
                prompt(&code);
                self.wait_for_device_flow(&code, sleep)?
            }
        };
        if let Some(rt) = &tokens.refresh_token {
            store.save_refresh_token(rt);
        }
        self.minecraft_session(&tokens.access_token, Instant::now())
    }
}
