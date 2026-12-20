//! [`EncryptingBlobs`]: a [`BlobStore`] decorator that seals every file before it leaves the
//! device. The inner store sees only an opaque id (HMAC of the logical key) as both key and name,
//! `application/octet-stream`, and an `NPE1` envelope; the real key, name and type are inside.

use nanny_app::{BlobError, BlobStore};
use nanny_crypto::{CryptoError, Header, Key, Random, digest, object_id, open, seal};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const SEALED: &str = "application/octet-stream";

/// Seals with `key` and writes through `B`. Each seal draws a fresh nonce, so the ciphertext of
/// the same file differs every time; to keep "unchanged files are not rewritten" this keeps the
/// SHA-256 of each key's last written plaintext (and name, type) and skips a put that matches.
/// Clones share that memory.
#[derive(Clone)]
pub struct EncryptingBlobs<B, R> {
    inner: B,
    key: Key,
    rng: R,
    written: Rc<RefCell<HashMap<String, [u8; 32]>>>,
}

impl<B, R> EncryptingBlobs<B, R> {
    pub fn new(inner: B, key: Key, rng: R) -> Self {
        EncryptingBlobs {
            inner,
            key,
            rng,
            written: Rc::default(),
        }
    }

    pub fn inner(&self) -> &B {
        &self.inner
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    /// The id under which `logical_key` is stored in the inner store.
    pub fn id_of(&self, logical_key: &str) -> String {
        object_id(&self.key, logical_key)
    }

    /// Forget what was written, so the next sync writes everything again (after a restore, or
    /// when the inner store may have lost files).
    pub fn forget(&self) {
        self.written.borrow_mut().clear();
    }

    /// How many keys this store has written (or confirmed) since it was made or last forgot.
    pub fn written_count(&self) -> usize {
        self.written.borrow().len()
    }
}

fn fingerprint(name: &str, mime: &str, bytes: &[u8]) -> [u8; 32] {
    let mut all = Vec::with_capacity(name.len() + mime.len() + bytes.len() + 2);
    all.extend_from_slice(name.as_bytes());
    all.push(0);
    all.extend_from_slice(mime.as_bytes());
    all.push(0);
    all.extend_from_slice(bytes);
    digest(&all)
}

impl<B: BlobStore, R: Random> BlobStore for EncryptingBlobs<B, R> {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        let fp = fingerprint(name, mime, bytes);
        if self.written.borrow().get(key) == Some(&fp) {
            return Ok(());
        }
        let id = self.id_of(key);
        let header = Header {
            key: key.to_string(),
            name: name.to_string(),
            mime: mime.to_string(),
        };
        let sealed = seal(&self.key, &self.rng, &id, &header, bytes);
        self.inner.put(&id, &id, SEALED, &sealed).await?;
        self.written.borrow_mut().insert(key.to_string(), fp);
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        self.inner.remove(&self.id_of(key)).await?;
        self.written.borrow_mut().remove(key);
        Ok(())
    }

    fn is_active(&self) -> bool {
        self.inner.is_active()
    }
}

/// Open the sealed file stored for `logical_key`: it must open under `key` with that key's id,
/// and its header must name the same logical key.
pub fn open_file(
    key: &Key,
    logical_key: &str,
    sealed: &[u8],
) -> Result<(Header, Vec<u8>), CryptoError> {
    let (header, body) = open(key, &object_id(key, logical_key), sealed)?;
    if header.key != logical_key {
        return Err(CryptoError::BadHeader);
    }
    Ok((header, body))
}
