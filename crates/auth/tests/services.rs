//! HTTP-facing code against recorded fixture JSON only. Nothing here touches the network.

use golem_auth::command::{approx, BuiltinArgument, CommandCheck, CommandTree, NodeKind, PacketNode, ParseSource, StringKind};
use golem_auth::http::{HttpRequest, HttpResponse, HttpTransport, TransportError};
use golem_auth::keys::{KeyError, KeyFetchError, PrepareAction, ProfileKeyPair, ProfileKeyPairManager, ServicesKeySet};
use golem_auth::msa::{MemoryTokenStore, MinecraftSession, MsaClient, MsaConfig, MsaError, TokenStore};
use golem_auth::services::{join_request_body, AuthenticationError, Endpoints, LoginFailed, LoginFailedDetail, MinecraftServices, UserProperties};
use golem_auth::util::{Instant, Secret};
use golem_auth::Version;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::VecDeque;

fn fixture(name: &str) -> String {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}
fn golden() -> Value {
    serde_json::from_str(&std::fs::read_to_string(format!("{}/golden/data/26.3.json", env!("CARGO_MANIFEST_DIR"))).unwrap()).unwrap()
}

/// Replays queued responses and records every request.
#[derive(Default)]
struct Script {
    responses: RefCell<VecDeque<Result<HttpResponse, TransportError>>>,
    requests: RefCell<Vec<HttpRequest>>,
}

impl Script {
    fn new(responses: Vec<Result<HttpResponse, TransportError>>) -> Self {
        Script { responses: RefCell::new(responses.into()), requests: RefCell::default() }
    }
    fn ok(status: u16, body: &str) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse::json(status, body))
    }
    fn request(&self, i: usize) -> HttpRequest {
        self.requests.borrow()[i].clone()
    }
    fn count(&self) -> usize {
        self.requests.borrow().len()
    }
    fn body(&self, i: usize) -> String {
        String::from_utf8(self.request(i).body.unwrap_or_default()).unwrap()
    }
}

impl HttpTransport for Script {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.responses.borrow_mut().pop_front().unwrap_or_else(|| panic!("unexpected request to {}", request.url))
    }
}

/// A backslash, spelled so that no tool in the chain can mistake it for an escape.
const BS: char = 92 as char;
const PROFILE: u128 = 0x069a79f4_44e9_4726_a5be_fca90e38aaf5;

// ---------------------------------------------------------------------------------------- join

#[test]
fn join_request_is_what_authlib_sends() {
    let token = Secret::new("eyJhbGciOiJIUzI1NiJ9.e30.abc-_123");
    // Gson field order, undashed uuid, signed-hex server hash.
    assert_eq!(
        String::from_utf8(join_request_body(&token, PROFILE, "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1")).unwrap(),
        r#"{"accessToken":"eyJhbGciOiJIUzI1NiJ9.e30.abc-_123","selectedProfile":"069a79f444e94726a5befca90e38aaf5","serverId":"-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"}"#
    );
    // Gson's default HTML-safe escaping applies to every string.
    let escaped = String::from_utf8(join_request_body(&Secret::new("a=b&c<d>'e"), 1, "x")).unwrap();
    let u = |code: &str| format!("{}u{}", BS, code);
    assert_eq!(
        escaped,
        format!(
            "{{\"accessToken\":\"a{}b{}c{}d{}{}e\",\"selectedProfile\":\"00000000000000000000000000000001\",\"serverId\":\"x\"}}",
            u("003d"),
            u("0026"),
            u("003c"),
            u("003e"),
            u("0027")
        )
    );

    for version in Version::ALL {
        let http = Script::new(vec![Ok(HttpResponse::new(204, ""))]);
        let services = MinecraftServices::new(version, &http);
        services.authenticate_server(&token, PROFILE, "abc123").unwrap();
        let r = http.request(0);
        assert_eq!(r.method, "POST");
        assert_eq!(r.url, "https://sessionserver.mojang.com/session/minecraft/join");
        assert_eq!(r.get_header("Content-Type"), Some("application/json; charset=utf-8"));
        // The session service call is unauthenticated: the token is only in the body.
        assert_eq!(r.get_header("Authorization"), None);
        assert_eq!(r.get_header("Accept"), Some("*/*"));
        assert!(r.get_header("User-Agent").unwrap().starts_with("Java/"));
        assert_eq!(r.read_timeout.as_millis(), 5000);
        assert_eq!(http.body(0), r#"{"accessToken":"eyJhbGciOiJIUzI1NiJ9.e30.abc-_123","selectedProfile":"069a79f444e94726a5befca90e38aaf5","serverId":"abc123"}"#);
        // Requests never print their secrets.
        let dbg = format!("{r:?}");
        assert!(!dbg.contains("eyJ") && !dbg.contains("abc123"), "{dbg}");
    }
}

#[test]
fn join_failures_map_to_vanilla_disconnect_reasons() {
    let t = |k: &'static str| LoginFailedDetail::Translatable(k);
    let html = Ok(HttpResponse { status: 403, headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())], body: b"<html>blocked</html>".to_vec() });
    let cases: Vec<(Result<HttpResponse, TransportError>, LoginFailedDetail)> = vec![
        (Script::ok(403, r#"{"path":"/session/minecraft/join","error":"ForbiddenOperationException","errorMessage":"Invalid token."}"#), t("disconnect.loginFailedInfo.invalidSession")),
        (Script::ok(403, r#"{"error":"forbiddenoperationexception"}"#), t("disconnect.loginFailedInfo.invalidSession")),
        (Script::ok(403, r#"{"error":"InsufficientPrivilegesException","errorMessage":"Multiplayer is disabled"}"#), t("disconnect.loginFailedInfo.insufficientPrivileges")),
        (Script::ok(403, r#"{"error":"multiplayer.access.banned"}"#), t("disconnect.loginFailedInfo.userBanned")),
        (Script::ok(403, r#"{"error":"FORCED_USERNAME_CHANGE"}"#), t("disconnect.loginFailedInfo.userBanned")),
        (Script::ok(401, r#"{"error":"Unauthorized"}"#), t("disconnect.loginFailedInfo.invalidSession")),
        (Script::ok(401, ""), t("disconnect.loginFailedInfo.invalidSession")),
        (Script::ok(500, r#"{"error":"Internal Server Error"}"#), t("disconnect.loginFailedInfo.serversUnavailable")),
        (Script::ok(503, ""), t("disconnect.loginFailedInfo.serversUnavailable")),
        (Err(TransportError("connect timed out".into())), t("disconnect.loginFailedInfo.serversUnavailable")),
        (Script::ok(429, r#"{"path":"/session/minecraft/join","error":"TooManyRequestsException","errorMessage":"Too many requests"}"#), LoginFailedDetail::Literal("Too many requests".into())),
        (Script::ok(403, r#"{"error":"SomethingElse"}"#), LoginFailedDetail::Literal("SomethingElse".into())),
        (Script::ok(404, ""), LoginFailedDetail::Literal("Status: 404".into())),
        (Script::ok(400, "{}"), LoginFailedDetail::Literal("Status: 400".into())),
        (html, LoginFailedDetail::Literal("Status: 403".into())),
        (
            Script::ok(418, "not json at all"),
            LoginFailedDetail::Literal("com.mojang.authlib.exceptions.MinecraftClientException: Failed to read value not json at all".into()),
        ),
    ];
    for (response, expect) in cases {
        let label = format!("{response:?}");
        let http = Script::new(vec![response]);
        let services = MinecraftServices::new(Version::V26_2, &http);
        let err = services.authenticate_server(&Secret::new("tok"), PROFILE, "hash").unwrap_err();
        assert_eq!(err.detail, expect, "{label}");
        assert!(err.english().starts_with("Failed to log in: "));
    }
    assert_eq!(
        LoginFailed::from_authentication_error(&AuthenticationError::UserBanned).english(),
        "Failed to log in: You are banned from playing online"
    );
}

#[test]
fn discovery_decides_endpoints_only_in_26_3() {
    assert_eq!(Endpoints::from_discovery(&fixture("discovery.json")).unwrap(), Endpoints::prod());

    // 26.1 / 26.2: authlib 7 / 9 have the URLs built in; no request at all.
    for v in [Version::V26_1, Version::V26_2] {
        let http = Script::new(vec![]);
        assert_eq!(Endpoints::discover(v, &http, "Java/25"), Endpoints::prod());
        assert_eq!(http.count(), 0);
    }
    // 26.3: one GET of the discovery document.
    let http = Script::new(vec![Script::ok(200, &fixture("discovery.json"))]);
    assert_eq!(Endpoints::discover(Version::V26_3, &http, "Java/25"), Endpoints::prod());
    assert_eq!(http.request(0).url, "https://discovery.minecraftservices.com/minecraft/client");
    assert_eq!(http.request(0).method, "GET");

    // If discovery fails, 26.3 cannot resolve the join URL: "serversUnavailable" without contacting the session server.
    let http = Script::new(vec![Err(TransportError("no route".into()))]);
    let endpoints = Endpoints::discover(Version::V26_3, &http, "Java/25");
    assert!(!endpoints.available);
    let http = Script::new(vec![]);
    let mut services = MinecraftServices::new(Version::V26_3, &http);
    services.endpoints = endpoints;
    let err = services.authenticate_server(&Secret::new("tok"), PROFILE, "hash").unwrap_err();
    assert_eq!(err.detail, LoginFailedDetail::Translatable("disconnect.loginFailedInfo.serversUnavailable"));
    assert_eq!(http.count(), 0);
    assert!(matches!(services.fetch_profile_key_pair(&Secret::new("tok")), Err(KeyFetchError::Client(_))));
    assert!(!services.fetch_services_keys().can_validate_profile_keys());
}

// ---------------------------------------------------------------------------------------- keys

#[test]
fn certificates_request_and_parsing() {
    let g = golden();
    let body = g["keys"]["certificates_response"].as_str().unwrap();
    let http = Script::new(vec![Script::ok(200, body), Script::ok(200, g["keys"]["publickeys_response"].as_str().unwrap())]);
    let services = MinecraftServices::new(Version::V26_3, &http);
    let kp = services.fetch_profile_key_pair(&Secret::new("TOKEN")).unwrap().unwrap();
    let r = http.request(0);
    assert_eq!((r.method, r.url.as_str()), ("POST", "https://api.minecraftservices.com/player/certificates"));
    assert_eq!(r.get_header("Authorization"), Some("Bearer TOKEN"));
    assert_eq!(r.get_header("Content-Type"), Some("application/json; charset=utf-8"));
    assert_eq!(r.body.as_deref(), Some(&[][..]), "authlib posts an empty body");
    // The debug form of a key pair never shows key material.
    assert!(format!("{kp:?}").contains("[redacted]"));

    let keys = services.fetch_services_keys();
    assert_eq!(http.request(1).url, "https://api.minecraftservices.com/publickeys");
    assert_eq!(http.request(1).get_header("Authorization"), None);
    let profile = golem_auth::util::parse_uuid(g["keys"]["self"]["profile_id"].as_str().unwrap()).unwrap();
    assert!(kp.public_key.validate_signature(&keys, profile));
    assert!(!kp.public_key.validate_signature(&keys, profile ^ 1));

    // Shapes vanilla rejects.
    let mut v: Value = serde_json::from_str(body).unwrap();
    v["publicKeySignatureV2"] = Value::String(String::new());
    assert_eq!(ProfileKeyPair::from_certificates_response(&v.to_string()).unwrap_err(), KeyError::MissingPublicKey);
    let mut v: Value = serde_json::from_str(body).unwrap();
    v["keyPair"]["publicKey"] = Value::String(String::new());
    assert_eq!(ProfileKeyPair::from_certificates_response(&v.to_string()).unwrap_err(), KeyError::MissingPublicKey);
    let mut v: Value = serde_json::from_str(body).unwrap();
    v["expiresAt"] = Value::String("yesterday".into());
    assert_eq!(ProfileKeyPair::from_certificates_response(&v.to_string()).unwrap_err(), KeyError::Malformed("expiresAt"));
    let mut v: Value = serde_json::from_str(body).unwrap();
    v["keyPair"]["privateKey"] = Value::String("-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n".into());
    assert_eq!(ProfileKeyPair::from_certificates_response(&v.to_string()).unwrap_err(), KeyError::Malformed("private key"));
    assert!(ProfileKeyPair::from_certificates_response("").unwrap().is_none());

    // Malformed key lists discard the whole set.
    assert!(ServicesKeySet::from_public_keys_response(r#"{"playerCertificateKeys":[{"publicKey":"AAAA"}]}"#).is_none());
    assert!(!ServicesKeySet::from_public_keys_response("{}").unwrap().can_validate_profile_keys());
}

#[test]
fn key_pair_manager_refresh_timing() {
    let g = golden();
    let kp = ProfileKeyPair::from_certificates_response(g["keys"]["certificates_response"].as_str().unwrap()).unwrap().unwrap();
    let refreshed_after = kp.refreshed_after;
    let hour = 3600;
    for version in Version::ALL {
        let t0 = refreshed_after.plus_secs(-10 * hour);
        let mut m = ProfileKeyPairManager::new(version);
        // Nothing cached and never prepared: a refresh is due immediately (Instant.EPOCH deadline).
        assert!(m.should_refresh_key_pair(t0));
        assert_eq!(m.prepare_key_pair(t0), PrepareAction::Fetch);
        // While the fetch is in flight the "future" is not done.
        assert!(!m.should_refresh_key_pair(t0.plus_secs(5 * hour)));
        assert!(m.complete_fetch(Ok(Some(kp.clone()))).is_some());
        // Not before the 1 h minimum interval, and not before refreshedAfter.
        assert!(!m.should_refresh_key_pair(t0.plus_secs(hour)));
        assert!(!m.should_refresh_key_pair(t0.plus_secs(2 * hour)));
        assert!(!m.should_refresh_key_pair(refreshed_after));
        assert!(m.should_refresh_key_pair(refreshed_after.plus_secs(1)));
        // Preparing while the pair is still fresh reuses it, and re-arms the interval.
        let t1 = t0.plus_secs(3 * hour);
        assert_eq!(m.prepare_key_pair(t1), PrepareAction::UseCached);
        // Past refreshedAfter: fetch again.
        let t2 = refreshed_after.plus_secs(60);
        assert_eq!(m.prepare_key_pair(t2), PrepareAction::Fetch);
        assert!(!m.should_refresh_key_pair(t2.plus_secs(2 * hour)));
        // A failed HTTP call keeps the old pair in 26.1/26.2 and drops it in 26.3.
        let kept = m.complete_fetch(Err(KeyFetchError::Client("Status: 503".into()))).is_some();
        assert_eq!(kept, version < Version::V26_3, "{version:?}");
        // Either way the next attempt waits for the minimum interval.
        assert!(!m.should_refresh_key_pair(t2.plus_secs(hour)));
        assert!(m.should_refresh_key_pair(t2.plus_secs(hour + 1)));
        assert_eq!(m.prepare_key_pair(t2.plus_secs(2 * hour)), PrepareAction::Fetch);
        // A response that parses badly (CryptException) keeps whatever was cached, in every version.
        assert_eq!(m.complete_fetch(Err(KeyFetchError::Crypt(KeyError::MissingPublicKey))).is_some(), kept);
        // An empty response clears it.
        assert_eq!(m.prepare_key_pair(t2.plus_secs(4 * hour)), PrepareAction::Fetch);
        assert!(m.complete_fetch(Ok(None)).is_none());
    }
}

#[test]
fn user_attributes_flags() {
    let body = fixture("attributes.json");
    let old = UserProperties::from_attributes_response(Version::V26_1, &body).unwrap();
    assert!(!old.chat_allowed && old.servers_allowed && old.realms_allowed && old.profanity_filter_enabled);
    assert!(!old.friends_enabled && !old.chat_friends_only, "26.1 (authlib 7) has no friends / chat preferences");
    for v in [Version::V26_2, Version::V26_3] {
        let p = UserProperties::from_attributes_response(v, &body).unwrap();
        assert!(p.chat_allowed && p.chat_friends_only, "FRIENDS_ONLY text communication grants (restricted) chat");
        assert!(p.friends_enabled && !p.accept_friend_invites && !p.telemetry_enabled);
        assert_eq!(p.banned_scopes.len(), 1);
        assert_eq!(p.banned_scopes[0].0, "MULTIPLAYER");
    }
    assert_eq!(UserProperties::from_attributes_response(Version::V26_3, "{}").unwrap(), UserProperties::default());

    let http = Script::new(vec![Script::ok(200, &body), Script::ok(401, "")]);
    let services = MinecraftServices::new(Version::V26_3, &http);
    assert!(services.fetch_user_properties(&Secret::new("T")).unwrap().chat_allowed);
    assert_eq!((http.request(0).method, http.request(0).url.as_str()), ("GET", "https://api.minecraftservices.com/player/attributes"));
    assert_eq!(http.request(0).get_header("Authorization"), Some("Bearer T"));
    assert!(http.request(0).body.is_none());
    assert!(matches!(services.fetch_user_properties(&Secret::new("T")), Err(AuthenticationError::InvalidCredentials(_))));
    let offline = UserProperties::offline();
    assert!(offline.chat_allowed && offline.servers_allowed && offline.realms_allowed);
}

// ---------------------------------------------------------------------------------------- Microsoft login

fn login_tail() -> Vec<Result<HttpResponse, TransportError>> {
    vec![
        Script::ok(200, &fixture("xbox_user_token.json")),
        Script::ok(200, &fixture("xsts_token.json")),
        Script::ok(200, &fixture("minecraft_login.json")),
        Script::ok(200, &fixture("minecraft_profile.json")),
    ]
}

#[test]
fn device_code_login_azure() {
    let mut responses = vec![
        Script::ok(200, &fixture("msa_device_code_azure.json")),
        Script::ok(400, &fixture("msa_pending.json")),
        Script::ok(400, r#"{"error":"slow_down"}"#),
        Script::ok(200, &fixture("msa_token.json")),
    ];
    responses.extend(login_tail());
    let http = Script::new(responses);
    let client = MsaClient::new(MsaConfig::azure("11111111-2222-3333-4444-555555555555"), &http);
    let mut store = MemoryTokenStore::default();
    let mut shown = None;
    let mut sleeps = Vec::new();
    let session = client.login(&mut store, |code| shown = Some((code.user_code.clone(), code.verification_uri.clone())), |d| sleeps.push(d.as_secs())).unwrap();

    assert_eq!(shown.unwrap(), ("FAKE1234".to_owned(), "https://www.microsoft.com/link".to_owned()));
    assert_eq!(sleeps, vec![5, 5, 10], "slow_down adds 5 s to the interval");
    assert_eq!(session.uuid, PROFILE);
    assert_eq!(session.name, "FakePlayer");
    assert_eq!(session.access_token.expose(), "FAKE.MINECRAFT.JWT");
    assert!(session.expires_at.is_some());
    assert_eq!(store.load_refresh_token().unwrap().expose(), "FAKE-MSA-REFRESH-TOKEN-2");
    assert!(!format!("{session:?}").contains("FAKE.MINECRAFT"), "sessions never print their token");

    assert_eq!(http.request(0).url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode");
    assert_eq!(http.body(0), "client_id=11111111-2222-3333-4444-555555555555&scope=XboxLive.signin+offline_access");
    assert_eq!(http.request(1).url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/token");
    assert_eq!(
        http.body(1),
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&client_id=11111111-2222-3333-4444-555555555555&device_code=FAKE-DEVICE-CODE-0001"
    );
    // Xbox Live: Azure apps prefix the ticket with "d=".
    assert_eq!(http.request(4).url, "https://user.auth.xboxlive.com/user/authenticate");
    let xbl: Value = serde_json::from_str(&http.body(4)).unwrap();
    assert_eq!(xbl["Properties"]["RpsTicket"], "d=FAKE-MSA-ACCESS-TOKEN");
    assert_eq!(xbl["Properties"]["AuthMethod"], "RPS");
    assert_eq!(xbl["Properties"]["SiteName"], "user.auth.xboxlive.com");
    assert_eq!(xbl["RelyingParty"], "http://auth.xboxlive.com");
    assert_eq!(xbl["TokenType"], "JWT");
    assert_eq!(http.request(5).url, "https://xsts.auth.xboxlive.com/xsts/authorize");
    let xsts: Value = serde_json::from_str(&http.body(5)).unwrap();
    assert_eq!(xsts["Properties"]["UserTokens"][0], "FAKE-XBL-TOKEN");
    assert_eq!(xsts["Properties"]["SandboxId"], "RETAIL");
    assert_eq!(xsts["RelyingParty"], "rp://api.minecraftservices.com/");
    assert_eq!(http.request(6).url, "https://api.minecraftservices.com/authentication/login_with_xbox");
    let mc: Value = serde_json::from_str(&http.body(6)).unwrap();
    assert_eq!(mc["identityToken"], "XBL3.0 x=1234567890123456789;FAKE-XSTS-TOKEN");
    assert_eq!(http.request(7).url, "https://api.minecraftservices.com/minecraft/profile");
    assert_eq!(http.request(7).get_header("Authorization"), Some("Bearer FAKE.MINECRAFT.JWT"));
    assert_eq!(http.count(), 8);
}

#[test]
fn refresh_token_login_live_flavor() {
    let mut responses = vec![Script::ok(200, &fixture("msa_token.json"))];
    responses.extend(login_tail());
    let http = Script::new(responses);
    let client = MsaClient::new(MsaConfig::default(), &http);
    let mut store = MemoryTokenStore(Some(Secret::new("OLD-REFRESH")));
    let session = client.login(&mut store, |_| panic!("no prompt when the refresh token works"), |_| panic!("no waiting")).unwrap();
    assert_eq!(session.name, "FakePlayer");
    assert_eq!(http.request(0).url, "https://login.live.com/oauth20_token.srf");
    assert_eq!(
        http.body(0),
        "grant_type=refresh_token&client_id=00000000441cc96b&refresh_token=OLD-REFRESH&scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL"
    );
    // First-party title ids send the bare token as RpsTicket.
    let xbl: Value = serde_json::from_str(&http.body(1)).unwrap();
    assert_eq!(xbl["Properties"]["RpsTicket"], "FAKE-MSA-ACCESS-TOKEN");
    // The rotated refresh token replaces the old one.
    assert_eq!(store.load_refresh_token().unwrap().expose(), "FAKE-MSA-REFRESH-TOKEN-2");
}

#[test]
fn rejected_refresh_token_falls_back_to_device_code() {
    let mut responses = vec![
        Script::ok(400, r#"{"error":"invalid_grant","error_description":"The user could not be authenticated or the grant is expired."}"#),
        Script::ok(200, &fixture("msa_device_code_live.json")),
        Script::ok(200, &fixture("msa_token.json")),
    ];
    responses.extend(login_tail());
    let http = Script::new(responses);
    let client = MsaClient::new(MsaConfig::live_nintendo_switch(), &http);
    let mut store = MemoryTokenStore(Some(Secret::new("STALE")));
    let mut prompted = false;
    client.login(&mut store, |_| prompted = true, |_| {}).unwrap();
    assert!(prompted);
    assert_eq!(http.request(1).url, "https://login.live.com/oauth20_connect.srf");
    assert_eq!(http.body(1), "scope=service%3A%3Auser.auth.xboxlive.com%3A%3AMBI_SSL&client_id=00000000441cc96b&response_type=device_code");
    assert_eq!(store.load_refresh_token().unwrap().expose(), "FAKE-MSA-REFRESH-TOKEN-2");
}

#[test]
fn login_failures_are_explained() {
    let token = Secret::new("msa");
    let run = |tail: Vec<Result<HttpResponse, TransportError>>| {
        let http = Script::new(tail);
        MsaClient::new(MsaConfig::default(), &http).minecraft_session(&token, Instant::EPOCH).unwrap_err()
    };
    // Child account without a family.
    let e = run(vec![Script::ok(200, &fixture("xbox_user_token.json")), Script::ok(401, &fixture("xsts_error_child.json"))]);
    assert_eq!(e, MsaError::Xsts { xerr: 2148916238 });
    assert!(e.to_string().contains("child account"));
    // Unapproved application id.
    let e = run(vec![Script::ok(200, &fixture("xbox_user_token.json")), Script::ok(200, &fixture("xsts_token.json")), Script::ok(403, "")]);
    assert_eq!(e, MsaError::ClientIdNotApproved);
    // No Java profile.
    let mut tail = login_tail();
    tail[3] = Script::ok(404, &fixture("minecraft_profile_not_found.json"));
    assert_eq!(run(tail), MsaError::NoMinecraftProfile);
    // Network trouble.
    assert!(matches!(run(vec![Err(TransportError("dns".into()))]), MsaError::Transport(_)));

    // Device flow: declined and expired.
    let http = Script::new(vec![Script::ok(200, &fixture("msa_device_code_azure.json")), Script::ok(400, r#"{"error":"authorization_declined"}"#)]);
    let client = MsaClient::new(MsaConfig::azure("x"), &http);
    let code = client.start_device_flow().unwrap();
    assert_eq!(client.wait_for_device_flow(&code, |_| {}).unwrap_err(), MsaError::DeviceFlowDeclined);
    assert!(!format!("{code:?}").contains("FAKE-DEVICE-CODE"), "the device code is a secret");
    let pending: Vec<_> = std::iter::once(Script::ok(200, &fixture("msa_device_code_azure.json"))).chain((0..180).map(|_| Script::ok(400, &fixture("msa_pending.json")))).collect();
    let http = Script::new(pending);
    let client = MsaClient::new(MsaConfig::azure("x"), &http);
    let code = client.start_device_flow().unwrap();
    assert_eq!(client.wait_for_device_flow(&code, |_| {}).unwrap_err(), MsaError::DeviceFlowExpired);
    assert_eq!(http.count(), 1 + 180, "polls every 5 s for the 900 s lifetime");
}

#[test]
fn injected_session() {
    let s = MinecraftSession::from_token_str("tok", "069a79f4-44e9-4726-a5be-fca90e38aaf5", "Notch").unwrap();
    assert_eq!(s.uuid, PROFILE);
    assert!(!s.is_expired(Instant::now()));
    assert_eq!(MinecraftSession::from_token_str("tok", "069a79f444e94726a5befca90e38aaf5", "Notch").unwrap().uuid, PROFILE);
    assert!(MinecraftSession::from_token_str("tok", "nope", "Notch").is_none());
}

// ---------------------------------------------------------------------------------------- command tree extras

fn lit(name: &str, children: Vec<usize>) -> PacketNode {
    PacketNode { kind: NodeKind::Literal(name.into()), executable: false, restricted: false, children, redirect: None }
}
fn arg(name: &str, parser: impl golem_auth::command::ArgumentParser + 'static, children: Vec<usize>, executable: bool) -> PacketNode {
    PacketNode { kind: NodeKind::Argument { name: name.into(), parser: Box::new(parser), suggestions: None }, executable, restricted: false, children, redirect: None }
}

#[test]
fn command_tree_from_packet_layout() {
    // 0 root → [1 msg, 4 tell(→1), 5 op(restricted), 8 say, 8 (listed twice), 10 say (same name: merged)]
    let nodes = vec![
        PacketNode { kind: NodeKind::Root, executable: false, restricted: false, children: vec![1, 4, 5, 8, 8, 10], redirect: None },
        lit("msg", vec![2]),
        arg("targets", approx::Token, vec![3], false),
        arg("message", BuiltinArgument::Message, vec![], true),
        PacketNode { redirect: Some(1), ..lit("tell", vec![]) },
        PacketNode { restricted: true, ..lit("op", vec![6]) },
        arg("targets", approx::Token, vec![7], true),
        arg("why", BuiltinArgument::Message, vec![], true),
        lit("say", vec![9]),
        arg("message", BuiltinArgument::Message, vec![], true),
        lit("say", vec![11]),
        lit("loud", vec![12]),
        arg("shout", BuiltinArgument::Message, vec![], true),
        arg("unused", BuiltinArgument::String(StringKind::GreedyPhrase), vec![], true),
    ];
    let tree = CommandTree::from_packet(nodes, 0).unwrap();
    let names = |cmd: &str| -> Vec<(String, String)> { tree.parse(cmd, &ParseSource::bare(true, false)).signable_arguments.into_iter().map(|a| (a.name, a.value)).collect() };
    assert_eq!(names("msg @a[distance=..5] hello there"), vec![("message".into(), "hello there".into())]);
    assert_eq!(names("tell Steve hi"), vec![("message".into(), "hi".into())], "redirects to a non-root node are followed");
    assert_eq!(names("say hello"), vec![("message".into(), "hello".into())]);
    assert_eq!(names("say loud HELLO"), vec![("shout".into(), "HELLO".into())], "children of a same-named sibling are merged in");
    // A matching literal shadows the argument sibling (getRelevantNodes), even though it leads nowhere executable.
    assert!(names("say loud").is_empty());
    assert!(!tree.parse("say loud", &ParseSource::bare(true, false)).valid);
    assert_eq!(names("say louder"), vec![("message".into(), "louder".into())]);
    assert_eq!(names("op Steve because"), vec![("why".into(), "because".into())]);
    assert!(tree.parse("op Steve because", &ParseSource::bare(false, false)).signable_arguments.is_empty(), "restricted nodes are invisible to the restricted source");

    assert_eq!(tree.verify_command("msg Steve hi", &ParseSource::bare(true, false)), CommandCheck::SignatureRequired);
    assert_eq!(tree.verify_command("op Steve", &ParseSource::bare(true, false)), CommandCheck::PermissionsRequired);
    assert_eq!(tree.verify_command("msg Steve", &ParseSource::bare(true, false)), CommandCheck::ParseErrors);
    assert_eq!(tree.verify_command("nonsense", &ParseSource::bare(true, false)), CommandCheck::ParseErrors);

    assert!(CommandTree::empty().parse("say hi", &ParseSource::bare(true, false)).signable_arguments.is_empty());
    assert!(CommandTree::from_packet(vec![lit("a", vec![5])], 0).is_err());
    let cyc = vec![PacketNode { kind: NodeKind::Root, executable: false, restricted: false, children: vec![1], redirect: None }, PacketNode { redirect: Some(2), ..lit("a", vec![]) }, PacketNode { redirect: Some(1), ..lit("b", vec![]) }];
    assert!(CommandTree::from_packet(cyc, 0).is_err());
}

#[test]
fn chat_box_normalization() {
    use golem_auth::chat::normalize_chat_message;
    assert_eq!(normalize_chat_message("  hello   world \t"), "hello world");
    assert_eq!(normalize_chat_message("\n"), "");
    assert_eq!(normalize_chat_message("/say   hi"), "/say hi");
    assert_eq!(normalize_chat_message(&"x".repeat(300)).len(), 256);
    // 256 UTF-16 units: 127 pairs + "ab" fits exactly; one more pair does not.
    let s = format!("{}ab😀", "😀".repeat(127));
    assert_eq!(normalize_chat_message(&s).encode_utf16().count(), 256);
}

/// The built-in transport against a loopback HTTP server (plain HTTP, canned responses).
#[cfg(feature = "ureq")]
#[test]
fn ureq_transport_over_loopback() {
    use golem_auth::http::UreqTransport;
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for canned in ["HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n", "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: 39\r\nConnection: close\r\n\r\n{\"error\":\"ForbiddenOperationException\"}"] {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0u8; len];
            reader.read_exact(&mut body).unwrap();
            seen.push((head, String::from_utf8(body).unwrap()));
            reader.get_mut().write_all(canned.as_bytes()).unwrap();
        }
        seen
    });

    let mut services = MinecraftServices::new(Version::V26_3, UreqTransport);
    services.endpoints.session_join = format!("http://127.0.0.1:{port}/session/minecraft/join");
    services.authenticate_server(&Secret::new("tok"), PROFILE, "hash").unwrap();
    let err = services.authenticate_server(&Secret::new("tok"), PROFILE, "hash").unwrap_err();
    assert_eq!(err.detail, LoginFailedDetail::Translatable("disconnect.loginFailedInfo.invalidSession"));

    let seen = server.join().unwrap();
    let (head, body) = &seen[0];
    assert!(head.starts_with("POST /session/minecraft/join HTTP/1.1\r\n"), "{head}");
    let lower = head.to_ascii_lowercase();
    assert!(lower.contains("content-type: application/json; charset=utf-8\r\n"), "{head}");
    assert!(lower.contains("user-agent: java/"), "{head}");
    assert!(lower.contains("accept: */*\r\n"), "{head}");
    assert!(!lower.contains("authorization"), "{head}");
    assert_eq!(body, r#"{"accessToken":"tok","selectedProfile":"069a79f444e94726a5befca90e38aaf5","serverId":"hash"}"#);

    // Nothing listening: a transport failure is "servers unavailable".
    services.endpoints.session_join = format!("http://127.0.0.1:{port}/gone");
    let err = services.authenticate_server(&Secret::new("tok"), PROFILE, "hash").unwrap_err();
    assert_eq!(err.detail, LoginFailedDetail::Translatable("disconnect.loginFailedInfo.serversUnavailable"));
}
