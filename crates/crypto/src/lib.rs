//! Envelope encryption for the cloud copies.
//!
//! Everything the app sends to the cloud is sealed here first, in the browser, so the server
//! and AWS hold only ciphertext and opaque ids.
//!
//! - [`Key`]: 32 random bytes. One for the owner, one for the employee.
//! - [`object_id`]: HMAC-SHA256(key, logical key), first 16 bytes as hex. The server never sees
//!   the logical key ("statement/r-123"), the file name, the pay date or the run id.
//! - [`seal`]/[`open`]: `NPE1` | 12-byte random nonce | AES-256-GCM ciphertext and tag. The
//!   associated data is the object id, so a ciphertext moved to another id does not open. Inside:
//!   a little-endian `u32` header length, the [`Header`] as JSON, then the file's bytes.
//! - [`RecoveryCode`]: a key written for paper, Crockford base32 in groups of four with a check
//!   group, so one mistyped character is caught.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

pub const MAGIC: &[u8; 4] = b"NPE1";
const NONCE: usize = 12;

/// Port: cryptographically secure random bytes (the browser's `crypto.getRandomValues`).
pub trait Random {
    fn fill(&self, buf: &mut [u8]);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CryptoError {
    NotAnEnvelope,
    /// Wrong key, a changed byte, or a ciphertext under another id.
    DoesNotOpen,
    BadHeader,
    BadRecoveryCode(&'static str),
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CryptoError::NotAnEnvelope => f.write_str("not an encrypted payroll file"),
            CryptoError::DoesNotOpen => {
                f.write_str("could not decrypt (wrong key, or the file was changed)")
            }
            CryptoError::BadHeader => f.write_str("the decrypted file is damaged"),
            CryptoError::BadRecoveryCode(why) => write!(f, "recovery code: {why}"),
        }
    }
}

impl std::error::Error for CryptoError {}

/// A 256-bit key. `Debug` never prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key([u8; 32]);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.fingerprint())
    }
}

impl Key {
    pub fn generate(rng: &dyn Random) -> Key {
        let mut k = [0u8; 32];
        rng.fill(&mut k);
        Key(k)
    }

    pub fn from_bytes(b: &[u8]) -> Option<Key> {
        <[u8; 32]>::try_from(b).ok().map(Key)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// 8 hex characters that tell keys apart without revealing them.
    pub fn fingerprint(&self) -> String {
        let d = Sha256::new_with_prefix(b"nanny-payroll key fingerprint")
            .chain_update(self.0)
            .finalize();
        hex(&d[..4])
    }

    /// For links: URL-safe base64 without padding.
    pub fn to_link_text(&self) -> String {
        b64url(&self.0)
    }

    pub fn from_link_text(s: &str) -> Option<Key> {
        Key::from_bytes(&unb64url(s.trim())?)
    }
}

/// What a sealed file is, inside the encryption.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub key: String,
    pub name: String,
    pub mime: String,
}

/// The opaque id under which `logical_key` is stored.
pub fn object_id(key: &Key, logical_key: &str) -> String {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&key.0).expect("any key length");
    mac.update(b"nanny-payroll object id\0");
    mac.update(logical_key.as_bytes());
    hex(&mac.finalize().into_bytes()[..16])
}

/// SHA-256 of `bytes`, so a store can tell unchanged plaintext without keeping it.
pub fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub fn seal(key: &Key, rng: &dyn Random, id: &str, header: &Header, body: &[u8]) -> Vec<u8> {
    let h = serde_json::to_vec(header).expect("header serializes");
    let mut plain = Vec::with_capacity(4 + h.len() + body.len());
    plain.extend_from_slice(&(h.len() as u32).to_le_bytes());
    plain.extend_from_slice(&h);
    plain.extend_from_slice(body);
    let mut nonce = [0u8; NONCE];
    rng.fill(&mut nonce);
    let cipher = Aes256Gcm::new(&key.0.into());
    let ct = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &plain,
                aad: id.as_bytes(),
            },
        )
        .expect("AES-GCM encrypts any length we send");
    let mut out = Vec::with_capacity(4 + NONCE + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out
}

pub fn open(key: &Key, id: &str, sealed: &[u8]) -> Result<(Header, Vec<u8>), CryptoError> {
    if sealed.len() < 4 + NONCE + 16 || &sealed[..4] != MAGIC {
        return Err(CryptoError::NotAnEnvelope);
    }
    let nonce: [u8; NONCE] = sealed[4..4 + NONCE].try_into().expect("length checked");
    let cipher = Aes256Gcm::new(&key.0.into());
    let plain = cipher
        .decrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &sealed[4 + NONCE..],
                aad: id.as_bytes(),
            },
        )
        .map_err(|_| CryptoError::DoesNotOpen)?;
    if plain.len() < 4 {
        return Err(CryptoError::BadHeader);
    }
    let n = u32::from_le_bytes(plain[..4].try_into().expect("4 bytes")) as usize;
    let h = plain.get(4..4 + n).ok_or(CryptoError::BadHeader)?;
    let header: Header = serde_json::from_slice(h).map_err(|_| CryptoError::BadHeader)?;
    Ok((header, plain[4 + n..].to_vec()))
}

/// A key written for paper: 14 groups of 4 characters.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCode(String);

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(..)")
    }
}

const B32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl RecoveryCode {
    pub fn of(key: &Key) -> RecoveryCode {
        let mut chars = base32(&key.0);
        chars.push_str(&check(&key.0));
        let groups: Vec<String> = chars
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8(c.to_vec()).expect("ascii"))
            .collect();
        RecoveryCode(groups.join("-"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Read a typed code: case, spaces and dashes don't matter; I and L read as 1, O as 0.
    pub fn parse(typed: &str) -> Result<Key, CryptoError> {
        let s: String = typed
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .map(|c| match c.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                c => c,
            })
            .collect();
        if s.len() != 56 {
            return Err(CryptoError::BadRecoveryCode("it should be 56 characters"));
        }
        let (body, sum) = s.split_at(52);
        let bytes =
            unbase32(body).ok_or(CryptoError::BadRecoveryCode("a character is not valid"))?;
        let key = Key::from_bytes(&bytes[..32]).ok_or(CryptoError::BadRecoveryCode("too short"))?;
        if check(&key.0) != sum {
            return Err(CryptoError::BadRecoveryCode("a character is mistyped"));
        }
        Ok(key)
    }
}

fn check(k: &[u8]) -> String {
    let d = Sha256::new_with_prefix(b"nanny-payroll recovery check")
        .chain_update(k)
        .finalize();
    base32(&d[..3])[..4].to_string()
}

fn base32(bytes: &[u8]) -> String {
    let mut out = String::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(B32[((acc >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

fn unbase32(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B32.iter().position(|&x| x == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Base64url without padding (RFC 4648 §5), as PKCE and JWTs use.
pub fn b64url(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().fold(0u32, |a, &b| (a << 8) | u32::from(b)) << (8 * (3 - chunk.len()));
        for i in 0..=chunk.len() {
            out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Decode [`b64url`] text (no padding); `None` on anything else.
pub fn unb64url(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = B64.iter().position(|&x| x == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// Deterministic randomness for tests only.
#[doc(hidden)]
pub struct CountingRandom(pub std::cell::Cell<u8>);

impl Random for CountingRandom {
    fn fill(&self, buf: &mut [u8]) {
        for b in buf {
            let n = self.0.get().wrapping_add(37);
            self.0.set(n);
            *b = n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rng() -> CountingRandom {
        CountingRandom(std::cell::Cell::new(1))
    }

    fn header() -> Header {
        Header {
            key: "statement/run-0001".into(),
            name: "2026/a.pdf".into(),
            mime: "application/pdf".into(),
        }
    }

    #[test]
    fn round_trip() {
        let r = rng();
        let k = Key::generate(&r);
        let id = object_id(&k, "statement/run-0001");
        assert_eq!(id.len(), 32);
        let sealed = seal(&k, &r, &id, &header(), b"%PDF-1.7 hello");
        assert_eq!(&sealed[..4], MAGIC);
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert!(!sealed.windows(9).any(|w| w == b"statement"));
        let (h, body) = open(&k, &id, &sealed).unwrap();
        assert_eq!((h, body.as_slice()), (header(), &b"%PDF-1.7 hello"[..]));
    }

    #[test]
    fn wrong_key_tampering_and_moved_ids_fail() {
        let r = rng();
        let (k, other) = (Key::generate(&r), Key::generate(&r));
        let id = object_id(&k, "a");
        let sealed = seal(&k, &r, &id, &header(), b"x");
        assert_eq!(open(&other, &id, &sealed), Err(CryptoError::DoesNotOpen));
        assert_eq!(
            open(&k, &object_id(&k, "b"), &sealed),
            Err(CryptoError::DoesNotOpen)
        );
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert_eq!(open(&k, &id, &bad), Err(CryptoError::DoesNotOpen));
        assert_eq!(
            open(&k, &id, b"PK\x03\x04 not ours at all......"),
            Err(CryptoError::NotAnEnvelope)
        );
    }

    #[test]
    fn ids_depend_on_the_key_and_nonces_differ() {
        let r = rng();
        let (a, b) = (Key::generate(&r), Key::generate(&r));
        assert_ne!(object_id(&a, "index"), object_id(&b, "index"));
        assert_eq!(object_id(&a, "index"), object_id(&a, "index"));
        let id = object_id(&a, "x");
        assert_ne!(
            seal(&a, &r, &id, &header(), b"same"),
            seal(&a, &r, &id, &header(), b"same")
        );
    }

    #[test]
    fn recovery_code_round_trip_and_typos() {
        let k = Key::generate(&rng());
        let code = RecoveryCode::of(&k);
        let s = code.as_str();
        assert_eq!(s.len(), 56 + 13);
        assert_eq!(RecoveryCode::parse(s).unwrap(), k);
        assert_eq!(
            RecoveryCode::parse(&s.to_lowercase().replace('-', " ")).unwrap(),
            k
        );
        // Change one character: rejected.
        let mut typo: Vec<char> = s.chars().collect();
        typo[5] = if typo[5] == '7' { '8' } else { '7' };
        let typo: String = typo.into_iter().collect();
        assert!(RecoveryCode::parse(&typo).is_err());
        assert!(RecoveryCode::parse("ABCD").is_err());
        assert!(!format!("{code:?}").contains(&s[..4]));
        assert!(!format!("{k:?}").contains(&s[..4]));
    }

    #[test]
    fn link_text_round_trip() {
        let k = Key::generate(&rng());
        let t = k.to_link_text();
        assert_eq!(t.len(), 43);
        assert!(
            t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(Key::from_link_text(&t), Some(k));
        assert_eq!(Key::from_link_text("short"), None);
    }
}
