//! Contract suites: the promises a port's docs make, checked against any adapter through the
//! port's own methods. Behind the `contract` feature; adapters run them from their tests:
//!
//! ```text
//! pollster::block_on(nanny_app::ports::contract::blob_store(|| (store(), probe())));
//! ```
//!
//! Adapter-specific checks (what a write logs, Drive file ids) stay in each adapter's own tests.

use super::BlobStore;

/// What a [`blob_store`] check needs to see behind a [`BlobStore`]: the file the store holds for
/// a key, and a way to finish writes a store queues.
#[allow(async_fn_in_trait)]
pub trait BlobProbe<S> {
    /// The `(name, mime, bytes)` stored for `key` once writes are flushed, or `None`.
    fn peek(&self, key: &str) -> Option<(String, String, Vec<u8>)>;
    /// Finish every queued write (a store that writes at once has nothing to do).
    async fn flush(&self, _store: &S) {}
}

/// Checks the [`BlobStore`] promises. Each check gets a fresh `(store, probe)` from `make`.
/// Panics, naming the promise, on the first one broken.
pub async fn blob_store<S, P, F>(make: F)
where
    S: BlobStore,
    P: BlobProbe<S>,
    F: Fn() -> (S, P),
{
    put_again_replaces_name_included(&make).await;
    remove_of_unwritten_key_is_ok(&make).await;
    remove_after_put_then_put_again(&make).await;
    is_active_is_stable(&make).await;
}

const KEY: &str = "contract/one";
const MIME: &str = "text/plain";

fn file(name: &str, bytes: &[u8]) -> Option<(String, String, Vec<u8>)> {
    Some((name.to_string(), MIME.to_string(), bytes.to_vec()))
}

async fn put_again_replaces_name_included<S: BlobStore, P: BlobProbe<S>>(
    make: &impl Fn() -> (S, P),
) {
    let (store, probe) = make();
    store
        .put(KEY, "2030/Contract/first.txt", MIME, b"first")
        .await
        .expect("put");
    probe.flush(&store).await;
    assert_eq!(
        probe.peek(KEY),
        file("2030/Contract/first.txt", b"first"),
        "BlobStore contract: put stores the name, MIME type and bytes"
    );
    store
        .put(KEY, "2031/Other/second.csv", "text/csv", b"second")
        .await
        .expect("second put");
    probe.flush(&store).await;
    assert_eq!(
        probe.peek(KEY),
        Some((
            "2031/Other/second.csv".to_string(),
            "text/csv".to_string(),
            b"second".to_vec()
        )),
        "BlobStore contract: writing the same key again replaces the file, name (folder too) and MIME type included"
    );
}

async fn remove_of_unwritten_key_is_ok<S: BlobStore, P: BlobProbe<S>>(make: &impl Fn() -> (S, P)) {
    let (store, probe) = make();
    assert_eq!(
        store.remove("contract/never-written").await,
        Ok(()),
        "BlobStore contract: removing a key that was never written is not an error"
    );
    probe.flush(&store).await;
    assert_eq!(probe.peek("contract/never-written"), None);
}

async fn remove_after_put_then_put_again<S: BlobStore, P: BlobProbe<S>>(
    make: &impl Fn() -> (S, P),
) {
    let (store, probe) = make();
    store
        .put(KEY, "2030/Contract/first.txt", MIME, b"first")
        .await
        .expect("put");
    probe.flush(&store).await;
    assert_eq!(
        store.remove(KEY).await,
        Ok(()),
        "BlobStore contract: remove after put is Ok"
    );
    probe.flush(&store).await;
    assert_eq!(
        probe.peek(KEY),
        None,
        "BlobStore contract: a removed key holds no file"
    );
    store
        .put(KEY, "2030/Contract/first.txt", MIME, b"again")
        .await
        .expect("put after remove");
    probe.flush(&store).await;
    assert_eq!(
        probe.peek(KEY),
        file("2030/Contract/first.txt", b"again"),
        "BlobStore contract: a put after a remove works"
    );
}

/// Only stability: what `is_active` means is adapter policy, described in the trait's docs.
async fn is_active_is_stable<S: BlobStore, P: BlobProbe<S>>(make: &impl Fn() -> (S, P)) {
    let (store, probe) = make();
    let first = store.is_active();
    assert_eq!(
        store.is_active(),
        first,
        "BlobStore contract: is_active is stable across calls"
    );
    store
        .put(KEY, "2030/Contract/first.txt", MIME, b"first")
        .await
        .expect("put");
    probe.flush(&store).await;
    assert_eq!(
        store.is_active(),
        first,
        "BlobStore contract: is_active is stable across writes"
    );
}
