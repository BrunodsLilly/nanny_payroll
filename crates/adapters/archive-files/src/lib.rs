//! The payroll [`Archive`] as a set of files, written through a [`BlobStore`].
//!
//! Two layers: [`FilesArchive`] speaks payroll (a statement, a year) and turns it into named
//! files through a [`DocumentRenderer`] (the port in `nanny_document`; the HTML one is
//! `nanny_render::HtmlRenderer`); a [`BlobStore`] only stores bytes under a stable key. So
//! Google Drive, memory, a local folder or S3 are each a small blob adapter, and the file layout
//! lives here once. The CSV still comes from `nanny_render::csv`.
//!
//! Layout, relative to the archive's folder:
//!
//! | key | name |
//! |---|---|
//! | `backup` | `nanny-payroll-backup.json` |
//! | `statement/<run id>` | `<year>/Pay statements/<pay date> <run id>.html` |
//! | `year/<year>/summary` | `<year>/Year summary <year>.html` |
//! | `year/<year>/csv` | `<year>/Pay runs <year>.csv` |

use nanny_app::{Archive, ArchiveError, Backup, Statement, YearReport};
use nanny_document::DocumentRenderer;
use std::fmt;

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
}

pub const JSON: &str = "application/json";
pub const CSV: &str = "text/csv";

/// Keys and names of every file in the archive.
pub mod layout {
    use nanny_domain::PayRun;

    pub const BACKUP_KEY: &str = "backup";
    pub const BACKUP_NAME: &str = "nanny-payroll-backup.json";

    pub fn statement_key(run_id: &str) -> String {
        format!("statement/{run_id}")
    }

    /// `ext` without the dot, as the renderer gives it ("html").
    pub fn statement_name(run: &PayRun, ext: &str) -> String {
        let d = run.input.pay_date;
        format!("{}/Pay statements/{d} {}.{ext}", d.year, safe(&run.id))
    }

    pub fn year_summary_key(year: i32) -> String {
        format!("year/{year}/summary")
    }

    /// `ext` without the dot, as the renderer gives it ("html").
    pub fn year_summary_name(year: i32, ext: &str) -> String {
        format!("{year}/Year summary {year}.{ext}")
    }

    pub fn year_csv_key(year: i32) -> String {
        format!("year/{year}/csv")
    }

    pub fn year_csv_name(year: i32) -> String {
        format!("{year}/Pay runs {year}.csv")
    }

    /// Run ids come from the app, but a restored backup could carry anything; keep names to one
    /// path segment of plain characters.
    fn safe(id: &str) -> String {
        id.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }
}

/// [`Archive`] over any [`BlobStore`], with statements and year summaries rendered by `H`.
#[derive(Clone, Debug, Default)]
pub struct FilesArchive<B, H> {
    blobs: B,
    html: H,
}

impl<B, H> FilesArchive<B, H> {
    pub fn new(blobs: B, html: H) -> Self {
        FilesArchive { blobs, html }
    }

    pub fn blobs(&self) -> &B {
        &self.blobs
    }
}

impl<B: BlobStore, H: DocumentRenderer> Archive for FilesArchive<B, H> {
    async fn save_backup(&self, backup: &Backup) -> Result<(), ArchiveError> {
        let json = backup.to_json();
        Ok(self
            .blobs
            .put(
                layout::BACKUP_KEY,
                layout::BACKUP_NAME,
                JSON,
                json.as_bytes(),
            )
            .await?)
    }

    async fn save_statement(&self, st: &Statement) -> Result<(), ArchiveError> {
        let file = self.html.render(&nanny_document::statement(st));
        Ok(self
            .blobs
            .put(
                &layout::statement_key(&st.run.id),
                &layout::statement_name(&st.run, file.extension),
                file.mime,
                &file.bytes,
            )
            .await?)
    }

    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError> {
        Ok(self.blobs.remove(&layout::statement_key(run_id)).await?)
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        let y = report.year();
        let file = self.html.render(&nanny_document::year(report));
        let csv = nanny_render::csv::pay_runs(&report.runs());
        // Write both, then report the first failure.
        let a = self
            .blobs
            .put(
                &layout::year_summary_key(y),
                &layout::year_summary_name(y, file.extension),
                file.mime,
                &file.bytes,
            )
            .await;
        let b = self
            .blobs
            .put(
                &layout::year_csv_key(y),
                &layout::year_csv_name(y),
                CSV,
                csv.as_bytes(),
            )
            .await;
        a?;
        Ok(b?)
    }
}
