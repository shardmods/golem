//! The Minecraft services the running client talks to (authlib): session join, profile key
//! certificates, user attributes and the services public keys. Telemetry is deliberately absent.
//!
//! Requests are shaped like authlib's `MinecraftClient` (`HttpURLConnection`): same method, URL,
//! body bytes and header set. Byte-level HTTP framing and the TLS handshake are the transport's
//! business and are not vanilla-identical.

use crate::http::{HttpRequest, HttpResponse, HttpTransport};
use crate::keys::{KeyFetchError, ProfileKeyPair, ServicesKeySet};
use crate::util::{gson_string, undashed_uuid, Secret};
use golem::version::Version;
use serde_json::Value;
use std::fmt;
use std::time::Duration;

/// `MinecraftClient.CONNECT_TIMEOUT_MS` / `READ_TIMEOUT_MS`.
pub const AUTHLIB_TIMEOUT: Duration = Duration::from_millis(5000);

/// Service URLs. 26.1/26.2 (authlib 7/9) hard-code them; 26.3 (authlib 10) reads them from the
/// discovery document `GET https://discovery.minecraftservices.com/minecraft/client` at startup,
/// which currently lists these same URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    /// False = authlib 10's "offline" discovery: every lookup fails with `SERVICE_UNAVAILABLE`.
    pub available: bool,
    pub session_join: String,
    pub player_certificates: String,
    pub player_attributes: String,
    pub public_keys: String,
    pub login_with_xbox: String,
    pub minecraft_profile: String,
    pub entitlements: String,
}

pub const DISCOVERY_URL: &str = "https://discovery.minecraftservices.com/minecraft/client";

impl Default for Endpoints {
    fn default() -> Self {
        Self::prod()
    }
}

impl Endpoints {
    /// `YggdrasilEnvironment.PROD` (and today's discovery document).
    pub fn prod() -> Self {
        Endpoints {
            available: true,
            session_join: "https://sessionserver.mojang.com/session/minecraft/join".into(),
            player_certificates: "https://api.minecraftservices.com/player/certificates".into(),
            player_attributes: "https://api.minecraftservices.com/player/attributes".into(),
            public_keys: "https://api.minecraftservices.com/publickeys".into(),
            login_with_xbox: "https://api.minecraftservices.com/authentication/login_with_xbox".into(),
            minecraft_profile: "https://api.minecraftservices.com/minecraft/profile".into(),
            entitlements: "https://api.minecraftservices.com/entitlements/mcstore".into(),
        }
    }
    /// `DiscoveryResponse.offline()`.
    pub fn offline() -> Self {
        Endpoints { available: false, ..Self::prod() }
    }
    /// Parses the discovery document. A missing endpoint keeps the URL but vanilla would report
    /// "Services are unavailable" for it, so the whole set is marked unavailable.
    pub fn from_discovery(body: &str) -> Option<Endpoints> {
        let v: Value = serde_json::from_str(body).ok()?;
        if v.get("environment").and_then(Value::as_str) == Some("offline") {
            return Some(Self::offline());
        }
        let d = v.get("discovery")?;
        let uri = |service: &str, key: &str| -> Option<String> { Some(d.get(service)?.get("endpoints")?.get(key)?.get("uri")?.as_str()?.to_owned()) };
        let mut e = Self::prod();
        let mut all = true;
        let mut set = |slot: &mut String, service: &str, key: &str| match uri(service, key) {
            Some(u) => *slot = u,
            None => all = false,
        };
        set(&mut e.session_join, "session", "join");
        set(&mut e.player_certificates, "player", "getCertificates");
        set(&mut e.player_attributes, "player", "getAttributes");
        set(&mut e.public_keys, "authentication", "getPublicKeys");
        // Not used by the game client itself (the launcher logs in), so optional here.
        if let Some(u) = uri("authentication", "loginXbox") {
            e.login_with_xbox = u;
        }
        e.available = all;
        Some(e)
    }
    /// What the game does at startup: 26.3 fetches the discovery document (failure = offline
    /// endpoints, i.e. online-mode joins fail with "serversUnavailable"); older versions use the
    /// built-in URLs without any request.
    pub fn discover(version: Version, http: &impl HttpTransport, user_agent: &str) -> Endpoints {
        if version < Version::V26_3 {
            return Self::prod();
        }
        let req = authlib_request("GET", DISCOVERY_URL, None, None, user_agent);
        match http.send(&req) {
            Ok(r) if r.status < 400 => Self::from_discovery(&r.text()).unwrap_or_else(Self::offline),
            _ => Self::offline(),
        }
    }
}

/// `MinecraftClientException` (+ `MinecraftClientHttpException`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientError {
    /// `ErrorType.SERVICE_UNAVAILABLE`: could not connect / read.
    ServiceUnavailable(String),
    /// `ErrorType.HTTP_ERROR`: status ≥ 400. `error`/`error_message` come from the JSON error body
    /// (absent for HTML or empty bodies).
    Http { status: u16, error: Option<String>, error_message: Option<String>, retry_after_secs: Option<u64> },
    /// `ErrorType.JSON_ERROR`: a body that is not the expected JSON. The payload is the Java
    /// exception message (`"Failed to read value " + body`).
    Json(String),
}

impl ClientError {
    /// `MinecraftClientHttpException.getErrorMessage` / `Throwable.getMessage()`.
    pub fn message(&self) -> String {
        match self {
            ClientError::ServiceUnavailable(m) | ClientError::Json(m) => m.clone(),
            ClientError::Http { status, error, error_message, .. } => match (error_message.as_deref().filter(|s| !s.is_empty()), error.as_deref().filter(|s| !s.is_empty())) {
                (Some(m), _) => m.to_owned(),
                (None, Some(e)) => e.to_owned(),
                (None, None) => format!("Status: {status}"),
            },
        }
    }

    /// `toAuthenticationException()`.
    pub fn to_authentication_error(&self) -> AuthenticationError {
        match self {
            ClientError::ServiceUnavailable(_) => AuthenticationError::Unavailable,
            // `new AuthenticationException(cause)`: the message is `cause.toString()`.
            ClientError::Json(m) => AuthenticationError::Other(format!("com.mojang.authlib.exceptions.MinecraftClientException: {m}")),
            ClientError::Http { status, error, .. } => {
                let has = |name: &str| error.as_deref().is_some_and(|e| !e.is_empty() && e.eq_ignore_ascii_case(name));
                if has("ForbiddenOperationException") {
                    AuthenticationError::InvalidCredentials(self.message())
                } else if has("multiplayer.access.banned") {
                    AuthenticationError::UserBanned
                } else if has("FORCED_USERNAME_CHANGE") {
                    AuthenticationError::ForcedUsernameChange
                } else if has("InsufficientPrivilegesException") {
                    AuthenticationError::InsufficientPrivileges(self.message())
                } else if *status == 401 {
                    AuthenticationError::InvalidCredentials(self.message())
                } else if *status >= 500 {
                    AuthenticationError::Unavailable
                } else {
                    AuthenticationError::Other(self.message())
                }
            }
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}
impl std::error::Error for ClientError {}

/// authlib's `AuthenticationException` hierarchy as thrown by `SessionService.joinServer`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthenticationError {
    /// `AuthenticationUnavailableException`.
    Unavailable,
    /// `InvalidCredentialsException`.
    InvalidCredentials(String),
    /// `InsufficientPrivilegesException`.
    InsufficientPrivileges(String),
    /// `UserBannedException`.
    UserBanned,
    /// `ForcedUsernameChangeException`.
    ForcedUsernameChange,
    /// A plain `AuthenticationException`; the payload is `getMessage()`.
    Other(String),
}

/// The argument of the `disconnect.loginFailedInfo` translation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginFailedDetail {
    /// A nested translatable component, e.g. `disconnect.loginFailedInfo.invalidSession`.
    Translatable(&'static str),
    /// A literal string (the exception message).
    Literal(String),
}

/// What `ClientHandshakePacketListenerImpl.authenticateServer` turns a failed join into:
/// `Component.translatable("disconnect.loginFailedInfo", detail)`.
///
/// Vanilla disconnects with this reason unless the server is a LAN server, where it only logs a
/// warning and continues with encryption.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginFailed {
    pub detail: LoginFailedDetail,
}

impl LoginFailed {
    pub const TRANSLATION_KEY: &'static str = "disconnect.loginFailedInfo";

    pub fn from_authentication_error(e: &AuthenticationError) -> LoginFailed {
        let detail = match e {
            AuthenticationError::Unavailable => LoginFailedDetail::Translatable("disconnect.loginFailedInfo.serversUnavailable"),
            AuthenticationError::InvalidCredentials(_) => LoginFailedDetail::Translatable("disconnect.loginFailedInfo.invalidSession"),
            AuthenticationError::InsufficientPrivileges(_) => LoginFailedDetail::Translatable("disconnect.loginFailedInfo.insufficientPrivileges"),
            AuthenticationError::UserBanned | AuthenticationError::ForcedUsernameChange => LoginFailedDetail::Translatable("disconnect.loginFailedInfo.userBanned"),
            AuthenticationError::Other(m) => LoginFailedDetail::Literal(m.clone()),
        };
        LoginFailed { detail }
    }

    /// The en_us rendering the player would see.
    pub fn english(&self) -> String {
        let detail = match &self.detail {
            LoginFailedDetail::Translatable("disconnect.loginFailedInfo.serversUnavailable") => "The authentication servers are currently not reachable. Please try again.".to_owned(),
            LoginFailedDetail::Translatable("disconnect.loginFailedInfo.invalidSession") => "Invalid session (Try restarting your game and the launcher)".to_owned(),
            LoginFailedDetail::Translatable("disconnect.loginFailedInfo.insufficientPrivileges") => "Multiplayer is disabled. Please check your Microsoft account settings.".to_owned(),
            LoginFailedDetail::Translatable("disconnect.loginFailedInfo.userBanned") => "You are banned from playing online".to_owned(),
            LoginFailedDetail::Translatable(k) => (*k).to_owned(),
            LoginFailedDetail::Literal(s) => s.clone(),
        };
        format!("Failed to log in: {detail}")
    }
}

impl fmt::Display for LoginFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.english())
    }
}
impl std::error::Error for LoginFailed {}

/// Builds a request the way authlib's `MinecraftClient` + `HttpURLConnection` do.
///
/// Header set: `Authorization` (if a token is given), `Content-Type: application/json; charset=utf-8`
/// (if there is a body), then the JDK's implicit `Cache-Control: no-cache`, `Pragma: no-cache`
/// (`setUseCaches(false)`), `User-Agent: Java/<version>`, `Accept: */*`, `Connection: keep-alive`.
pub fn authlib_request(method: &'static str, url: &str, bearer: Option<&Secret>, body: Option<Vec<u8>>, user_agent: &str) -> HttpRequest {
    let mut r = HttpRequest::new(method, url);
    r.connect_timeout = AUTHLIB_TIMEOUT;
    r.read_timeout = AUTHLIB_TIMEOUT;
    if let Some(t) = bearer {
        r = r.header("Authorization", format!("Bearer {}", t.expose()));
    }
    if body.is_some() {
        r = r.header("Content-Type", "application/json; charset=utf-8");
    }
    r = r.header("Cache-Control", "no-cache").header("Pragma", "no-cache").header("User-Agent", user_agent).header("Accept", "*/*").header("Connection", "keep-alive");
    r.body = body;
    r
}

/// `MinecraftClient.readServiceResponse`: `Ok(body)` for status < 400 (possibly empty), else the
/// mapped error.
pub fn read_service_response(url: &str, result: Result<HttpResponse, crate::http::TransportError>) -> Result<String, ClientError> {
    let resp = result.map_err(|e| ClientError::ServiceUnavailable(format!("Failed to read from {url} due to {e}")))?;
    let retry_after_secs = resp.header("Retry-After").and_then(|v| v.trim().parse::<u64>().ok()).filter(|s| *s > 0);
    if resp.status < 400 {
        return Ok(resp.text());
    }
    let http = |error, error_message| ClientError::Http { status: resp.status, error, error_message, retry_after_secs };
    let text = resp.text();
    if resp.header("Content-Type").is_some_and(|c| c.starts_with("text/html")) || text.trim().is_empty() {
        return Err(http(None, None));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Null) => Err(http(None, None)),
        Ok(Value::Object(o)) => {
            let s = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_owned);
            Err(http(s("error"), s("errorMessage")))
        }
        _ => Err(ClientError::Json(format!("Failed to read value {text}"))),
    }
}

/// The JSON body of `POST …/session/minecraft/join`, byte for byte what Gson produces for
/// `JoinMinecraftServerRequest(accessToken, selectedProfile, serverId)`:
/// `{"accessToken":"…","selectedProfile":"<32 hex, no dashes>","serverId":"…"}`.
pub fn join_request_body(access_token: &Secret, profile_id: u128, server_id: &str) -> Vec<u8> {
    format!(
        "{{\"accessToken\":{},\"selectedProfile\":{},\"serverId\":{}}}",
        gson_string(access_token.expose()),
        gson_string(&undashed_uuid(profile_id)),
        gson_string(server_id)
    )
    .into_bytes()
}

/// `UserApiService.UserFlag`s derived from `GET /player/attributes`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserProperties {
    pub chat_allowed: bool,
    pub servers_allowed: bool,
    pub realms_allowed: bool,
    pub telemetry_enabled: bool,
    pub optional_telemetry_available: bool,
    pub profanity_filter_enabled: bool,
    /// 26.2+ (authlib 9+): `friendsPreferences.friends == ENABLED`.
    pub friends_enabled: bool,
    /// 26.2+: `friendsPreferences.acceptInvites == ENABLED`.
    pub accept_friend_invites: bool,
    /// 26.2+: `chatPreferences.textCommunication == FRIENDS_ONLY`.
    pub chat_friends_only: bool,
    /// Scope name (e.g. `MULTIPLAYER`) → raw ban details JSON.
    pub banned_scopes: Vec<(String, Value)>,
}

impl UserProperties {
    /// `UserApiService.OFFLINE_PROPERTIES`-like defaults for a session without attributes
    /// (vanilla falls back to these when the fetch fails): chat, servers and realms allowed.
    pub fn offline() -> Self {
        UserProperties { chat_allowed: true, servers_allowed: true, realms_allowed: true, ..Default::default() }
    }

    /// `fetchProperties()` flag derivation. `privileges.*.enabled` set the basic flags; from 26.2
    /// `chatPreferences.textCommunication` can additionally grant chat (`ENABLED`/`FRIENDS_ONLY`).
    pub fn from_attributes_response(version: Version, body: &str) -> Result<UserProperties, ClientError> {
        let mut p = UserProperties::default();
        if body.is_empty() {
            return Ok(p);
        }
        let v: Value = serde_json::from_str(body).map_err(|_| ClientError::Json(format!("Failed to read value {body}")))?;
        let enabled = |name: &str| v.get("privileges").and_then(|x| x.get(name)).and_then(|x| x.get("enabled")).and_then(Value::as_bool).unwrap_or(false);
        p.chat_allowed = enabled("onlineChat");
        p.servers_allowed = enabled("multiplayerServer");
        p.realms_allowed = enabled("multiplayerRealms");
        p.telemetry_enabled = enabled("telemetry");
        p.optional_telemetry_available = enabled("optionalTelemetry");
        p.profanity_filter_enabled = v.get("profanityFilterPreferences").and_then(|x| x.get("profanityFilterOn")).and_then(Value::as_bool).unwrap_or(false);
        if version >= Version::V26_2 {
            let toggle = |outer: &str, inner: &str| v.get(outer).and_then(|x| x.get(inner)).and_then(Value::as_str).map(str::to_owned);
            p.friends_enabled = toggle("friendsPreferences", "friends").as_deref() == Some("ENABLED");
            p.accept_friend_invites = toggle("friendsPreferences", "acceptInvites").as_deref() == Some("ENABLED");
            match toggle("chatPreferences", "textCommunication").as_deref() {
                Some("ENABLED") => p.chat_allowed = true,
                Some("FRIENDS_ONLY") => {
                    p.chat_allowed = true;
                    p.chat_friends_only = true;
                }
                _ => {}
            }
        }
        if let Some(Value::Object(scopes)) = v.get("banStatus").and_then(|b| b.get("bannedScopes")) {
            p.banned_scopes = scopes.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        }
        Ok(p)
    }
}

/// The game client's view of the Minecraft services for one account.
pub struct MinecraftServices<T: HttpTransport> {
    pub version: Version,
    pub endpoints: Endpoints,
    pub http: T,
    /// `HttpURLConnection` sends `Java/<runtime version>`; the launcher-bundled runtime decides the
    /// exact value, so it is configurable.
    pub user_agent: String,
}

/// Default `User-Agent` (the Java 25 runtime the 26.x launcher profile ships).
pub const DEFAULT_JAVA_USER_AGENT: &str = "Java/25.0.1";

impl<T: HttpTransport> MinecraftServices<T> {
    /// Uses the built-in production URLs. For exact 26.3 startup behaviour call
    /// [`Endpoints::discover`] and assign the result to `endpoints`.
    pub fn new(version: Version, http: T) -> Self {
        MinecraftServices { version, endpoints: Endpoints::prod(), http, user_agent: DEFAULT_JAVA_USER_AGENT.to_owned() }
    }

    fn url<'a>(&self, url: &'a str) -> Result<&'a str, ClientError> {
        if self.endpoints.available {
            Ok(url)
        } else {
            Err(ClientError::ServiceUnavailable("Services are unavailable".into()))
        }
    }

    fn call(&self, method: &'static str, url: &str, bearer: Option<&Secret>, body: Option<Vec<u8>>) -> Result<String, ClientError> {
        let req = authlib_request(method, url, bearer, body, &self.user_agent);
        read_service_response(url, self.http.send(&req))
    }

    /// `YggdrasilMinecraftSessionService.joinServer(profileId, accessToken, serverId)`.
    ///
    /// `server_hash` is the login digest (`crates/client` `crypto::server_hash`). The session
    /// service answers 204 on success. Note the request itself is unauthenticated (no
    /// `Authorization` header): the token travels in the body.
    pub fn join_server(&self, access_token: &Secret, profile_id: u128, server_hash: &str) -> Result<(), AuthenticationError> {
        let run = || -> Result<(), ClientError> {
            let url = self.url(&self.endpoints.session_join)?;
            self.call("POST", url, None, Some(join_request_body(access_token, profile_id, server_hash)))?;
            Ok(())
        };
        run().map_err(|e| e.to_authentication_error())
    }

    /// [`Self::join_server`] with the failure already mapped to vanilla's disconnect reason.
    pub fn authenticate_server(&self, access_token: &Secret, profile_id: u128, server_hash: &str) -> Result<(), LoginFailed> {
        self.join_server(access_token, profile_id, server_hash).map_err(|e| LoginFailed::from_authentication_error(&e))
    }

    /// `UserApiService.getKeyPair()` + `fetchProfileKeyPair`: `POST /player/certificates` with an
    /// empty body (`Content-Length: 0`, `Content-Type: application/json; charset=utf-8`).
    pub fn fetch_profile_key_pair(&self, access_token: &Secret) -> Result<Option<ProfileKeyPair>, KeyFetchError> {
        let run = || -> Result<String, ClientError> {
            let url = self.url(&self.endpoints.player_certificates)?;
            self.call("POST", url, Some(access_token), Some(Vec::new()))
        };
        let body = run().map_err(|e| KeyFetchError::Client(e.message()))?;
        ProfileKeyPair::from_certificates_response(&body).map_err(|e| match e {
            crate::keys::KeyError::Json(m) => KeyFetchError::Client(m),
            other => KeyFetchError::Crypt(other),
        })
    }

    /// `UserApiService.fetchProperties()`: `GET /player/attributes`.
    pub fn fetch_user_properties(&self, access_token: &Secret) -> Result<UserProperties, AuthenticationError> {
        let run = || -> Result<UserProperties, ClientError> {
            let url = self.url(&self.endpoints.player_attributes)?;
            let body = self.call("GET", url, Some(access_token), None)?;
            UserProperties::from_attributes_response(self.version, &body)
        };
        run().map_err(|e| e.to_authentication_error())
    }

    /// `GET /publickeys` (unauthenticated). On any failure the client runs with
    /// [`ServicesKeySet::empty`], which disables profile-key validation.
    pub fn fetch_services_keys(&self) -> ServicesKeySet {
        let run = || -> Option<ServicesKeySet> {
            let url = self.url(&self.endpoints.public_keys).ok()?;
            let body = self.call("GET", url, None, None).ok()?;
            ServicesKeySet::from_public_keys_response(&body)
        };
        run().unwrap_or_default()
    }
}
