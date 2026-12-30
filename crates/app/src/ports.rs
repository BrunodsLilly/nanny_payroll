//! Ports: what the use cases need from the outside world. Adapters implement these.
//!
//! Storage is async because the browser's IndexedDB is. The futures are not `Send`, since
//! WebAssembly in the browser is single-threaded; a multi-threaded adapter can still implement
//! these by blocking or by wrapping.

use crate::backup::Backup;
use crate::profile::Profile;
use crate::report::{Statement, YearReport};
use nanny_domain::{Date, PayRun, Workday};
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

/// Arrival and departure times, at most one record per date. There are a few hundred a year, so
/// the whole list is read and written at once.
#[allow(async_fn_in_trait)]
pub trait WorkdayStore {
    async fn workdays(&self) -> Result<Vec<Workday>, StoreError>;
    async fn save_workdays(&self, days: &[Workday]) -> Result<(), StoreError>;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveError(pub String);

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Archive error: {}", self.0)
    }
}

impl std::error::Error for ArchiveError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlobError(pub String);

impl fmt::Display for BlobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BlobError {}

impl From<BlobError> for ArchiveError {
    fn from(e: BlobError) -> Self {
        ArchiveError(e.0)
    }
}

/// Port: somewhere to keep named files. `key` is a stable logical id that never changes for the
/// same thing; `name` is a `/`-separated path under the store's folder and may change (a run
/// whose pay date was edited keeps its key and gets a new name). Writing the same key again
/// replaces the file, name included. Implementations may skip bytes they already hold.
#[allow(async_fn_in_trait)]
pub trait BlobStore {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError>;
    /// Removing a key that was never written is not an error.
    async fn remove(&self, key: &str) -> Result<(), BlobError>;
    /// False while the store keeps nothing (Drive off), so the archive skips rendering files
    /// that would be dropped. Whoever turns it on syncs the whole archive; that sync only
    /// writes, so removals skipped while inactive are not replayed.
    fn is_active(&self) -> bool {
        true
    }
}

/// A readable copy of the payroll kept outside the store of record (for example, files in the
/// owner's cloud drive). The use cases call it after each change and ignore its errors: an
/// archive that fails never fails payroll. Adapters keep track of what they could not write.
#[allow(async_fn_in_trait)]
pub trait Archive {
    /// Everything, in the backup format.
    async fn save_backup(&self, backup: &Backup) -> Result<(), ArchiveError>;
    /// One run's pay statement, with its year-to-date totals.
    async fn save_statement(&self, statement: &Statement) -> Result<(), ArchiveError>;
    /// The statement of a run that no longer exists.
    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError>;
    /// A year's summary and its statements, in pay-date order.
    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError>;
}

/// Two archives as one: every call goes to both, in order; the first failure is reported after
/// both ran (the owner's archive and the employee's, say).
impl<A: Archive, B: Archive> Archive for (A, B) {
    async fn save_backup(&self, backup: &Backup) -> Result<(), ArchiveError> {
        let a = self.0.save_backup(backup).await;
        let b = self.1.save_backup(backup).await;
        a.and(b)
    }

    async fn save_statement(&self, statement: &Statement) -> Result<(), ArchiveError> {
        let a = self.0.save_statement(statement).await;
        let b = self.1.save_statement(statement).await;
        a.and(b)
    }

    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError> {
        let a = self.0.remove_statement(run_id).await;
        let b = self.1.remove_statement(run_id).await;
        a.and(b)
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        let a = self.0.save_year(report).await;
        let b = self.1.save_year(report).await;
        a.and(b)
    }
}

/// No archive: the default, which keeps nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoArchive;

impl Archive for NoArchive {
    async fn save_backup(&self, _: &Backup) -> Result<(), ArchiveError> {
        Ok(())
    }

    async fn save_statement(&self, _: &Statement) -> Result<(), ArchiveError> {
        Ok(())
    }

    async fn remove_statement(&self, _: &str) -> Result<(), ArchiveError> {
        Ok(())
    }

    async fn save_year(&self, _: &YearReport) -> Result<(), ArchiveError> {
        Ok(())
    }
}

#[cfg(feature = "contract")]
pub mod contract;
