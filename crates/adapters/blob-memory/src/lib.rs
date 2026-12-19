//! In-memory [`BlobStore`] for tests. Clones share the same files and log.
//!
//! Like the Drive adapter, a `put` of bytes the store already holds for that key (and name)
//! changes nothing; the log records it as unchanged, so tests can tell which files a change
//! actually rewrote.

use nanny_archive_files::{BlobError, BlobStore};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub name: String,
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl Blob {
    pub fn text(&self) -> &str {
        std::str::from_utf8(&self.bytes).expect("utf-8")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// `changed` is false when the key already held these exact bytes under this name.
    Put {
        key: String,
        changed: bool,
    },
    Remove {
        key: String,
    },
}

#[derive(Clone, Default)]
pub struct MemoryBlobs {
    files: Rc<RefCell<BTreeMap<String, Blob>>>,
    log: Rc<RefCell<Vec<Write>>>,
    failing: Rc<Cell<bool>>,
}

impl MemoryBlobs {
    /// From now on, every write fails (or, with `false`, works again).
    pub fn set_failing(&self, failing: bool) {
        self.failing.set(failing);
    }

    pub fn get(&self, key: &str) -> Option<Blob> {
        self.files.borrow().get(key).cloned()
    }

    pub fn keys(&self) -> Vec<String> {
        self.files.borrow().keys().cloned().collect()
    }

    /// Every write since the last call, in order.
    pub fn take_log(&self) -> Vec<Write> {
        std::mem::take(&mut self.log.borrow_mut())
    }

    /// Keys whose content changed since the last [`take_log`](Self::take_log), sorted, and keys
    /// removed, sorted. Clears the log.
    pub fn take_changes(&self) -> (Vec<String>, Vec<String>) {
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for w in self.take_log() {
            match w {
                Write::Put { key, changed: true } => changed.push(key),
                Write::Put { .. } => {}
                Write::Remove { key } => removed.push(key),
            }
        }
        changed.sort();
        changed.dedup();
        removed.sort();
        removed.dedup();
        (changed, removed)
    }
}

impl BlobStore for MemoryBlobs {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        if self.failing.get() {
            return Err(BlobError(format!("write of {key} failed")));
        }
        let blob = Blob {
            name: name.to_string(),
            mime: mime.to_string(),
            bytes: bytes.to_vec(),
        };
        let mut files = self.files.borrow_mut();
        let changed = files.get(key) != Some(&blob);
        files.insert(key.to_string(), blob);
        self.log.borrow_mut().push(Write::Put {
            key: key.to_string(),
            changed,
        });
        Ok(())
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        if self.failing.get() {
            return Err(BlobError(format!("removal of {key} failed")));
        }
        self.files.borrow_mut().remove(key);
        self.log.borrow_mut().push(Write::Remove {
            key: key.to_string(),
        });
        Ok(())
    }
}
