//! Nanny payroll application layer: use cases ([`Payroll`]) and ports ([`ports`]).
//! Knows nothing about browsers, files or terminals.

pub mod backup;
pub mod csv;
pub mod ports;
pub mod profile;
pub mod report;
pub mod service;
pub mod tax;
pub mod times;

pub use backup::Backup;
pub use ports::{
    Archive, ArchiveError, BlobError, BlobStore, Clock, IdGenerator, NoArchive, PayRunStore,
    SettingsStore, StoreError, WorkdayStore,
};
pub use profile::Profile;
pub use report::{Statement, YearReport};
pub use service::{AppError, ImportReport, Payroll, TimesImport};
pub use tax::{MissingField, TaxForms};
