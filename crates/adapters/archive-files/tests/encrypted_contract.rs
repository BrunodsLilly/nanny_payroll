//! `EncryptingBlobs` keeps the `BlobStore` contract: what the contract reads back is what it
//! wrote, once opened with the key. All data is synthetic.

use nanny_app::ports::contract::{self, BlobProbe};
use nanny_archive_files::{EncryptingBlobs, open_file};
use nanny_blob_memory::MemoryBlobs;
use nanny_crypto::{CountingRandom, Key, object_id};
use pollster::block_on;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone)]
struct Rng(Rc<CountingRandom>);

impl nanny_crypto::Random for Rng {
    fn fill(&self, buf: &mut [u8]) {
        self.0.fill(buf)
    }
}

struct Probe(MemoryBlobs, Key);

impl<S> BlobProbe<S> for Probe {
    fn peek(&self, key: &str) -> Option<(String, String, Vec<u8>)> {
        let sealed = self.0.get(&object_id(&self.1, key))?;
        let (h, body) = open_file(&self.1, key, &sealed.bytes).expect("opens with the key");
        Some((h.name, h.mime, body))
    }
}

#[test]
fn encrypting_blobs_keep_the_blob_store_contract() {
    block_on(contract::blob_store(|| {
        let inner = MemoryBlobs::default();
        let key = Key::from_bytes(&[7; 32]).unwrap();
        let rng = Rng(Rc::new(CountingRandom(Cell::new(0))));
        (
            EncryptingBlobs::new(inner.clone(), key.clone(), rng),
            Probe(inner, key),
        )
    }));
}
