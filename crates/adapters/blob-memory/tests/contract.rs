//! The `BlobStore` contract suite over the in-memory store. All data is synthetic.

use nanny_app::ports::contract::{self, BlobProbe};
use nanny_app::{BlobError, BlobStore};
use nanny_blob_memory::MemoryBlobs;
use pollster::block_on;

/// Clones share the files, so the probe is a clone of the store.
struct Probe(MemoryBlobs);

impl<S> BlobProbe<S> for Probe {
    fn peek(&self, key: &str) -> Option<(String, String, Vec<u8>)> {
        self.0.get(key).map(|b| (b.name, b.mime, b.bytes))
    }
}

#[test]
fn memory_blobs_keep_the_blob_store_contract() {
    block_on(contract::blob_store(|| {
        let store = MemoryBlobs::default();
        (store.clone(), Probe(store))
    }));
}

/// A broken store whose put ignores a second write of the same key.
#[derive(Clone, Default)]
struct KeepsFirstWrite(MemoryBlobs);

impl BlobStore for KeepsFirstWrite {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        if self.0.get(key).is_some() {
            return Ok(());
        }
        self.0.put(key, name, mime, bytes).await
    }

    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        self.0.remove(key).await
    }
}

#[test]
#[should_panic(expected = "writing the same key again replaces the file")]
fn the_contract_catches_a_store_that_ignores_a_second_write() {
    block_on(contract::blob_store(|| {
        let store = KeepsFirstWrite::default();
        (store.clone(), Probe(store.0))
    }));
}
