//! Login-phase cryptography: what `ClientHandshakePacketListenerImpl.handleHello` and `Crypt` do.

use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use sha1::{Digest, Sha1};

pub struct KeyExchange {
    /// AES key (also the CFB8 IV).
    pub secret: [u8; 16],
    /// RSA(secret), for `ServerboundKeyPacket.keybytes`.
    pub encrypted_secret: Vec<u8>,
    /// RSA(challenge), for `ServerboundKeyPacket.encryptedChallenge`.
    pub encrypted_challenge: Vec<u8>,
    /// `new BigInteger(digest).toString(16)`: the "serverId" sent to the session server.
    pub server_hash: String,
}

pub fn key_exchange(server_id: &str, public_key_der: &[u8], challenge: &[u8]) -> Result<KeyExchange, String> {
    let mut rng = rand::thread_rng();
    let secret: [u8; 16] = rand::random();
    let key = RsaPublicKey::from_public_key_der(public_key_der).map_err(|e| format!("bad server public key: {e}"))?;
    let encrypted_secret = key.encrypt(&mut rng, Pkcs1v15Encrypt, &secret).map_err(|e| e.to_string())?;
    let encrypted_challenge = key.encrypt(&mut rng, Pkcs1v15Encrypt, challenge).map_err(|e| e.to_string())?;
    Ok(KeyExchange { secret, encrypted_secret, encrypted_challenge, server_hash: server_hash(server_id, &secret, public_key_der) })
}

/// `Crypt.digestData(serverId, publicKey, secretKey)` rendered like Java's signed
/// `BigInteger.toString(16)`.
pub fn server_hash(server_id: &str, secret: &[u8], public_key_der: &[u8]) -> String {
    let mut h = Sha1::new();
    // Java: serverId.getBytes("ISO_8859_1")
    let latin1: Vec<u8> = server_id.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
    h.update(&latin1);
    h.update(secret);
    h.update(public_key_der);
    java_hex(h.finalize().into())
}

fn java_hex(mut d: [u8; 20]) -> String {
    let neg = d[0] & 0x80 != 0;
    if neg {
        // two's complement negate
        let mut carry = true;
        for b in d.iter_mut().rev() {
            *b = !*b;
            if carry {
                let (v, c) = b.overflowing_add(1);
                *b = v;
                carry = c;
            }
        }
    }
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    let t = hex.trim_start_matches('0');
    format!("{}{}", if neg { "-" } else { "" }, if t.is_empty() { "0" } else { t })
}

/// `UUIDUtil.createOfflinePlayerUUID`: `UUID.nameUUIDFromBytes("OfflinePlayer:" + name)` (MD5, v3).
pub fn offline_uuid(name: &str) -> u128 {
    use md5::Md5;
    let mut h = Md5::new();
    h.update(format!("OfflinePlayer:{name}").as_bytes());
    let mut d: [u8; 16] = h.finalize().into();
    d[6] = (d[6] & 0x0f) | 0x30;
    d[8] = (d[8] & 0x3f) | 0x80;
    u128::from_be_bytes(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sha1_hex(s: &str) -> String {
        let mut h = Sha1::new();
        h.update(s.as_bytes());
        java_hex(h.finalize().into())
    }
    #[test]
    fn notchian_digests() {
        // The well-known test vectors for Minecraft's signed hex digest.
        assert_eq!(sha1_hex("Notch"), "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48");
        assert_eq!(sha1_hex("jeb_"), "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1");
        assert_eq!(sha1_hex("simon"), "88e16a1019277b15d58faf0541e11910eb756f6");
    }
    #[test]
    fn offline_uuid_known() {
        assert_eq!(golem::wire::fmt_uuid(offline_uuid("Notch")), "b50ad385-829d-3141-a216-7e7d7539ba7f");
    }
}
