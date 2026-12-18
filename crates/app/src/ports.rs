//! Ports: what the use cases need from the outside world. Adapters implement these.
//!
//! Storage is async because the browser's IndexedDB is. The futures are not `Send`, since
//! WebAssembly in the browser is single-threaded; a multi-threaded adapter can still implement
//! these by blocking or by wrapping.

use crate::profile::Profile;
use nanny_domain::{Date, PayRun};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Storage error: {}", self.0)
    }
}

impl std::error::Error for StoreError {}

#[allow(async_fn_in_trait)]
pub trait PayRunStore {
    async fn list(&self) -> Result<Vec<PayRun>, StoreError>;
    /// Insert or replace by id.
    async fn put_many(&self, runs: &[PayRun]) -> Result<(), StoreError>;
    async fn delete(&self, id: &str) -> Result<(), StoreError>;
    /// Remove everything, then store `runs`, as one transaction where the adapter can.
    async fn replace_all(&self, runs: &[PayRun]) -> Result<(), StoreError>;
}

#[allow(async_fn_in_trait)]
pub trait SettingsStore {
    async fn load(&self) -> Result<Option<Profile>, StoreError>;
    async fn save(&self, profile: &Profile) -> Result<(), StoreError>;
}

pub trait Clock {
    fn today(&self) -> Date;
}

pub trait IdGenerator {
    fn next_id(&self) -> String;
}
