//! The `BlobStore` contract suite over the Drive store and a fake Drive. All data is synthetic.

mod support;

use nanny_app::ports::contract::{self, BlobProbe};
use nanny_blob_gdrive::GDriveStore;
use nanny_blob_gdrive::memory::{MemoryState, NoSleep};
use pollster::block_on;
use support::{FakeDrive, TOKEN};

type Store = GDriveStore<FakeDrive, MemoryState, NoSleep>;

/// Reads what the fake Drive holds; flushing is the store's own [`GDriveStore::flush`].
struct Probe(FakeDrive);

impl BlobProbe<Store> for Probe {
    fn peek(&self, key: &str) -> Option<(String, String, Vec<u8>)> {
        let mut live = self.0.live(&format!("file:{key}"));
        assert!(live.len() <= 1, "two live files for {key}: {live:?}");
        let file = live.pop()?;
        // The blob name is the folder path (from the parent's tag) and the file name.
        let parent = self.0.get(&file.parents[0]).expect("parent folder");
        let name = match parent.tag() {
            Some("root") => file.name.clone(),
            Some(tag) => format!("{}/{}", tag.strip_prefix("folder:").unwrap(), file.name),
            None => panic!("untagged parent {parent:?}"),
        };
        Some((name, file.mime, file.content))
    }

    async fn flush(&self, store: &Store) {
        store.flush().await;
    }
}

#[test]
fn drive_store_keeps_the_blob_store_contract() {
    block_on(contract::blob_store(|| {
        let drive = FakeDrive::default();
        let store = block_on(GDriveStore::open(
            drive.clone(),
            MemoryState::default(),
            NoSleep::default(),
        ));
        store.set_token(Some(TOKEN.to_string()));
        (store, Probe(drive))
    }));
}
