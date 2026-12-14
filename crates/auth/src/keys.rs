//! Profile key pairs (`POST /player/certificates`), the services key set that vouches for them,
//! and the refresh timing of `AccountProfileKeyPairManager`.

use crate::chat::chain::sha1_with_rsa_verify;
use crate::util::{b64_decode, b64_decode_mime, Instant};
use golem::version::Version;
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePublicKey};
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::Value;
use std::fmt;

/// `ProfilePublicKey.EXPIRY_GRACE_PERIOD`: other players' keys stay acceptable for 8 hours past expiry.
pub const EXPIRY_GRACE_PERIOD_SECS: i64 = 8 * 3600;
/// `AccountProfileKeyPairManager.MINIMUM_PROFILE_KEY_REFRESH_INTERVAL`.
pub const MINIMUM_PROFILE_KEY_REFRESH_INTERVAL_SECS: i64 = 3600;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyError {
    /// `CryptException(MissingException("Missing public key"))`.
    MissingPublicKey,
    /// PEM / DER / base64 / timestamp did not parse (`CryptException`).
    Malformed(&'static str),
    /// The key is not RSA-2048, so its signatures would not be 256 bytes.
    UnsupportedKeySize(usize),
    /// The response was not the expected JSON shape (`JSON_ERROR`).
    Json(String),
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KeyError::MissingPublicKey => f.write_str("Missing public key"),
            KeyError::Malformed(what) => write!(f, "malformed {what}"),
            KeyError::UnsupportedKeySize(bits) => write!(f, "profile key is {bits} bits, expected 2048"),
            KeyError::Json(e) => write!(f, "bad certificates response: {e}"),
        }
    }
}
impl std::error::Error for KeyError {}

/// `Crypt.rsaStringToKey`: take what lies between header and footer (vanilla's off-by-one keeps
/// the footer's first `-`, which the MIME decoder then skips) and MIME-base64-decode it. Without
/// a header the whole string is decoded.
fn pem_body(input: &str, header: &str, footer: &str) -> Option<Vec<u8>> {
    let slice = match input.find(header) {
        Some(begin) => {
            let begin = begin + header.len();
            let end = input[begin..].find(footer)? + begin;
            &input[begin..end]
        }
        None => input,
    };
    b64_decode_mime(slice)
}

/// `Crypt.stringToPemRsaPrivateKey`: despite the `RSA PRIVATE KEY` armour the payload is PKCS#8.
pub fn parse_private_key_pem(s: &str) -> Result<RsaPrivateKey, KeyError> {
    let der = pem_body(s, "-----BEGIN RSA PRIVATE KEY-----", "-----END RSA PRIVATE KEY-----").ok_or(KeyError::Malformed("private key base64"))?;
    RsaPrivateKey::from_pkcs8_der(&der).map_err(|_| KeyError::Malformed("private key"))
}

/// `Crypt.stringToRsaPublicKey`: `RSA PUBLIC KEY` armour around an X.509 SubjectPublicKeyInfo.
/// Returns the key and its DER re-encoding (`PublicKey.getEncoded()`, which is what goes on the wire).
pub fn parse_public_key_pem(s: &str) -> Result<(RsaPublicKey, Vec<u8>), KeyError> {
    let der = pem_body(s, "-----BEGIN RSA PUBLIC KEY-----", "-----END RSA PUBLIC KEY-----").ok_or(KeyError::Malformed("public key base64"))?;
    parse_public_key_der(&der)
}

/// `Crypt.byteToPublicKey` + `getEncoded()`.
pub fn parse_public_key_der(der: &[u8]) -> Result<(RsaPublicKey, Vec<u8>), KeyError> {
    let key = RsaPublicKey::from_public_key_der(der).map_err(|_| KeyError::Malformed("public key"))?;
    let encoded = key.to_public_key_der().map_err(|_| KeyError::Malformed("public key"))?.as_bytes().to_vec();
    Ok((key, encoded))
}

/// `ProfilePublicKey.Data`: exactly what `ServerboundChatSessionUpdatePacket` and
/// `ClientboundPlayerInfoUpdatePacket` carry after the session UUID.
///
/// Wire form: `int64 expiresAt.toEpochMilli()`, `varint len + X.509 DER` (max 512),
/// `varint len + keySignature` (max 4096).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ProfilePublicKeyData {
    pub expires_at: Instant,
    /// X.509 SubjectPublicKeyInfo DER of the RSA key.
    pub key_der: Vec<u8>,
    /// `publicKeySignatureV2`: the services' SHA1withRSA signature over [`Self::signed_payload`].
    pub key_signature: Vec<u8>,
}

impl ProfilePublicKeyData {
    /// `signedPayload(profileId)`: uuid (16 bytes BE) ‖ expiresAt millis (i64 BE) ‖ key DER.
    pub fn signed_payload(&self, profile_id: u128) -> Vec<u8> {
        let mut p = Vec::with_capacity(24 + self.key_der.len());
        p.extend_from_slice(&profile_id.to_be_bytes());
        p.extend_from_slice(&self.expires_at.to_millis().to_be_bytes());
        p.extend_from_slice(&self.key_der);
        p
    }
    /// `hasExpired()`.
    pub fn has_expired(&self, now: Instant) -> bool {
        self.expires_at.is_before(now)
    }
    /// `hasExpired(gracePeriod)`.
    pub fn has_expired_with_grace(&self, now: Instant, grace_secs: i64) -> bool {
        self.expires_at.plus_secs(grace_secs).is_before(now)
    }
    /// `validateSignature(validator, profileId)`: true if any services key signed this key for this profile.
    pub fn validate_signature(&self, services: &ServicesKeySet, profile_id: u128) -> bool {
        let payload = self.signed_payload(profile_id);
        services.player_certificate_keys.iter().any(|k| sha1_with_rsa_verify(k, &payload, &self.key_signature))
    }
    pub fn rsa_key(&self) -> Result<RsaPublicKey, KeyError> {
        Ok(parse_public_key_der(&self.key_der)?.0)
    }
}

/// `ProfileKeyPair(privateKey, publicKey, refreshedAfter)`.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileKeyPair {
    private_key: RsaPrivateKey,
    pub public_key: ProfilePublicKeyData,
    pub refreshed_after: Instant,
}

impl fmt::Debug for ProfileKeyPair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProfileKeyPair")
            .field("private_key", &"[redacted]")
            .field("expires_at", &self.public_key.expires_at)
            .field("refreshed_after", &self.refreshed_after)
            .finish()
    }
}

impl ProfileKeyPair {
    pub fn new(private_key: RsaPrivateKey, public_key: ProfilePublicKeyData, refreshed_after: Instant) -> Result<Self, KeyError> {
        let bits = private_key.size() * 8;
        if bits != 2048 {
            return Err(KeyError::UnsupportedKeySize(bits));
        }
        Ok(ProfileKeyPair { private_key, public_key, refreshed_after })
    }
    pub fn private_key(&self) -> &RsaPrivateKey {
        &self.private_key
    }
    /// `dueRefresh()`.
    pub fn due_refresh(&self, now: Instant) -> bool {
        self.refreshed_after.is_before(now)
    }

    /// `AccountProfileKeyPairManager.fetchProfileKeyPair` on the body of
    /// `POST https://api.minecraftservices.com/player/certificates`:
    ///
    /// ```json
    /// {"keyPair":{"privateKey":"-----BEGIN RSA PRIVATE KEY-----\n…","publicKey":"-----BEGIN RSA PUBLIC KEY-----\n…"},
    ///  "publicKeySignature":"…","publicKeySignatureV2":"<base64>",
    ///  "expiresAt":"2026-11-12T03:04:05.678901Z","refreshedAfter":"2026-11-11T19:04:05.678901Z"}
    /// ```
    ///
    /// `Ok(None)` for an empty body (authlib returns null and vanilla carries on without a key).
    pub fn from_certificates_response(body: &str) -> Result<Option<ProfileKeyPair>, KeyError> {
        if body.is_empty() {
            return Ok(None);
        }
        let v: Value = serde_json::from_str(body).map_err(|e| KeyError::Json(e.to_string()))?;
        if v.is_null() {
            return Ok(None);
        }
        if !v.is_object() {
            return Err(KeyError::Json("not an object".into()));
        }
        // parsePublicKey: keyPair, a non-empty publicKey and a non-empty V2 signature are required.
        let key_pair = v.get("keyPair").filter(|k| k.is_object()).ok_or(KeyError::MissingPublicKey)?;
        let public_pem = key_pair.get("publicKey").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or(KeyError::MissingPublicKey)?;
        let sig_b64 = v.get("publicKeySignatureV2").and_then(Value::as_str).ok_or(KeyError::MissingPublicKey)?;
        // ByteBufferTypeAdapter: strict base64, a failure is a JsonParseException.
        let key_signature = b64_decode(sig_b64).ok_or_else(|| KeyError::Json("Malformed base64 string".into()))?;
        if key_signature.is_empty() {
            return Err(KeyError::MissingPublicKey);
        }
        let expires_at = v.get("expiresAt").and_then(Value::as_str).and_then(Instant::parse).ok_or(KeyError::Malformed("expiresAt"))?;
        let (_, key_der) = parse_public_key_pem(public_pem)?;
        let private_pem = key_pair.get("privateKey").and_then(Value::as_str).ok_or(KeyError::Malformed("private key"))?;
        let private_key = parse_private_key_pem(private_pem)?;
        let refreshed_after = v.get("refreshedAfter").and_then(Value::as_str).and_then(Instant::parse).ok_or(KeyError::Malformed("refreshedAfter"))?;
        ProfileKeyPair::new(private_key, ProfilePublicKeyData { expires_at, key_der, key_signature }, refreshed_after).map(Some)
    }
}

/// `ServicesKeySet`: the Mojang keys from `GET /publickeys`. `player_certificate_keys`
/// (`ServicesKeyType.PROFILE_KEY`) vouch for player chat keys with SHA1withRSA.
#[derive(Clone, Default, Debug)]
pub struct ServicesKeySet {
    pub profile_property_keys: Vec<RsaPublicKey>,
    pub player_certificate_keys: Vec<RsaPublicKey>,
}

impl ServicesKeySet {
    /// `ServicesKeySet.EMPTY`: what the client has when the fetch failed. Without certificate keys
    /// `Services.canValidateProfileKeys()` is false and secure chat is never treated as enforced.
    pub fn empty() -> Self {
        Self::default()
    }
    /// `Services.canValidateProfileKeys()`.
    pub fn can_validate_profile_keys(&self) -> bool {
        !self.player_certificate_keys.is_empty()
    }
    /// Parses `{"profilePropertyKeys":[{"publicKey":"<base64 DER>"}],"playerCertificateKeys":[…]}`.
    /// Any malformed entry discards the whole set, as in `YggdrasilServicesKeyInfo.fetch`.
    pub fn from_public_keys_response(body: &str) -> Option<ServicesKeySet> {
        let v: Value = serde_json::from_str(body).ok()?;
        let list = |name: &str| -> Option<Vec<RsaPublicKey>> {
            match v.get(name) {
                None | Some(Value::Null) => Some(Vec::new()),
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|e| {
                        let der = b64_decode(e.get("publicKey")?.as_str()?)?;
                        RsaPublicKey::from_public_key_der(&der).ok()
                    })
                    .collect(),
                _ => None,
            }
        };
        Some(ServicesKeySet { profile_property_keys: list("profilePropertyKeys")?, player_certificate_keys: list("playerCertificateKeys")? })
    }
}

/// Why a certificate fetch produced no key pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyFetchError {
    /// The HTTP call failed (`MinecraftClientException`: unreachable, non-2xx, bad JSON envelope).
    Client(String),
    /// The response arrived but its contents were unusable (`CryptException`).
    Crypt(KeyError),
}

/// `AccountProfileKeyPairManager`, made synchronous: the caller performs the fetch (on whatever
/// thread it likes) and reports the result.
///
/// Vanilla's use, per connection (`ClientPacketListener`):
/// * `handleLogin` with `onlineMode == true` → `prepareKeyPair()`;
/// * every tick: `if chatSession != null && shouldRefreshKeyPair() { prepareKeyPair() }`, then, once
///   the pending future is done and holds a key, `setKeyPair(key)`.
///
/// 26.x never reads a key from disk (the `profilekeys/` cache is only written when running in an
/// IDE and is deleted otherwise), so the first `prepareKeyPair` of a process always fetches.
pub struct ProfileKeyPairManager {
    version: Version,
    key_pair: Option<ProfileKeyPair>,
    next_refresh: Instant,
    fetch_in_flight: bool,
}

/// What [`ProfileKeyPairManager::prepare_key_pair`] asks the caller to do.
#[derive(Debug, PartialEq, Eq)]
pub enum PrepareAction {
    /// The cached pair is still good: use it (vanilla completes the future with the cached value).
    UseCached,
    /// `POST /player/certificates`, then call [`ProfileKeyPairManager::complete_fetch`].
    Fetch,
}

impl ProfileKeyPairManager {
    pub fn new(version: Version) -> Self {
        ProfileKeyPairManager { version, key_pair: None, next_refresh: Instant::EPOCH, fetch_in_flight: false }
    }

    /// `prepareKeyPair()`: arms the one-hour minimum refresh interval and decides between cache and fetch.
    pub fn prepare_key_pair(&mut self, now: Instant) -> PrepareAction {
        self.next_refresh = now.plus_secs(MINIMUM_PROFILE_KEY_REFRESH_INTERVAL_SECS);
        match &self.key_pair {
            Some(kp) if !kp.due_refresh(now) => PrepareAction::UseCached,
            _ => {
                self.fetch_in_flight = true;
                PrepareAction::Fetch
            }
        }
    }

    /// Reports the outcome of the fetch requested by [`Self::prepare_key_pair`] and returns the
    /// pair the "future" now holds (what `ClientPacketListener.tick` passes to `setKeyPair`).
    ///
    /// * `Ok(Some(pair))` replaces the cache; `Ok(None)` (empty response) clears it.
    /// * `Err(Crypt)` keeps the previous pair in every version.
    /// * `Err(Client)` keeps the previous pair in 26.1/26.2 (authlib 7/9 throw and vanilla catches),
    ///   but **clears** it in 26.3: authlib 10's `getKeyPair` swallows the exception and returns
    ///   null, which vanilla stores as "no key".
    pub fn complete_fetch(&mut self, result: Result<Option<ProfileKeyPair>, KeyFetchError>) -> Option<&ProfileKeyPair> {
        self.fetch_in_flight = false;
        match result {
            Ok(kp) => self.key_pair = kp,
            Err(KeyFetchError::Crypt(_)) => {}
            Err(KeyFetchError::Client(_)) => {
                if self.version >= Version::V26_3 {
                    self.key_pair = None;
                }
            }
        }
        self.key_pair.as_ref()
    }

    /// `shouldRefreshKeyPair()`: no fetch in flight, the minimum interval has elapsed, and the
    /// cached pair is due (or there is none).
    pub fn should_refresh_key_pair(&self, now: Instant) -> bool {
        if !self.fetch_in_flight && now.is_after(self.next_refresh) {
            self.key_pair.as_ref().map_or(true, |kp| kp.due_refresh(now))
        } else {
            false
        }
    }

    pub fn key_pair(&self) -> Option<&ProfileKeyPair> {
        self.key_pair.as_ref()
    }
}
