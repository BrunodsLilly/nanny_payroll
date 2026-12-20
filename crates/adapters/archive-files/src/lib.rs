//! The payroll [`Archive`] as a set of files, written through a [`BlobStore`].
//!
//! Two layers: [`FilesArchive`] speaks payroll (a statement, a year) and turns it into named
//! files through two [`DocumentRenderer`]s (the port in `nanny_document`): one for the HTML
//! files (`nanny_render::HtmlRenderer`) and one for the PDFs (`nanny_render_pdf::PdfRenderer`,
//! which this crate never depends on); a [`BlobStore`] only stores bytes under a stable key. So
//! Google Drive, memory, a local folder or S3 are each a small blob adapter, and the file layout
//! lives here once. The CSV still comes from `nanny_render::csv`.
//!
//! Layout, relative to the archive's folder:
//!
//! | key | name |
//! |---|---|
//! | `backup` | `nanny-payroll-backup.json` |
//! | `statement/<run id>` | `<year>/Pay statements/<pay date> <run id>.html` |
//! | `statement-pdf/<run id>` | `<year>/Pay statements/<pay date> <run id>.pdf` |
//! | `year/<year>/summary` | `<year>/Year summary <year>.html` |
//! | `year/<year>/summary-pdf` | `<year>/Year summary <year>.pdf` |
//! | `year/<year>/csv` | `<year>/Pay runs <year>.csv` |

mod encrypted;
mod nanny;

pub use encrypted::{EncryptingBlobs, SEALED, open_file};
pub use nanny::{
    NannyArchive, NannyEntry, NannyIndex, NannyYears, YEARS_KEY, YEARS_NAME, index_key, index_name,
    statement_key as nanny_statement_key,
};

use nanny_app::{Archive, ArchiveError, Backup, Statement, YearReport};
use nanny_document::{Document, DocumentRenderer};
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
    /// False while the store keeps nothing (Drive off), so the archive skips rendering files
    /// that would be dropped. Whoever turns it on syncs the whole archive; that sync only
    /// writes, so removals skipped while inactive are not replayed.
    fn is_active(&self) -> bool {
        true
    }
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

    pub fn statement_pdf_key(run_id: &str) -> String {
        format!("statement-pdf/{run_id}")
    }

    /// `ext` without the dot, as the renderer gives it ("html", "pdf").
    pub fn statement_name(run: &PayRun, ext: &str) -> String {
        let d = run.input.pay_date;
        format!("{}/Pay statements/{d} {}.{ext}", d.year, safe(&run.id))
    }

    pub fn year_summary_key(year: i32) -> String {
        format!("year/{year}/summary")
    }

    pub fn year_summary_pdf_key(year: i32) -> String {
        format!("year/{year}/summary-pdf")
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
    /// path segment of plain characters. Also used for the names of downloads.
    pub fn safe(id: &str) -> String {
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

/// [`Archive`] over any [`BlobStore`], with statements and year summaries rendered twice: by
/// `H` (the HTML files) and by `P` (the PDFs).
#[derive(Clone, Debug, Default)]
pub struct FilesArchive<B, H, P> {
    blobs: B,
    html: H,
    pdf: P,
}

impl<B, H, P> FilesArchive<B, H, P> {
    pub fn new(blobs: B, html: H, pdf: P) -> Self {
        FilesArchive { blobs, html, pdf }
    }

    pub fn blobs(&self) -> &B {
        &self.blobs
    }
}

impl<B: BlobStore, H: DocumentRenderer, P: DocumentRenderer> FilesArchive<B, H, P> {
    /// Write `doc` through `renderer` under `key`, named by `name` from the file's extension.
    async fn put_doc(
        &self,
        renderer: &dyn DocumentRenderer,
        doc: &Document,
        key: &str,
        name: impl Fn(&str) -> String,
    ) -> Result<(), BlobError> {
        let file = renderer.render(doc);
        self.blobs
            .put(key, &name(file.extension), file.mime, &file.bytes)
            .await
    }
}

impl<B: BlobStore, H: DocumentRenderer, P: DocumentRenderer> Archive for FilesArchive<B, H, P> {
    async fn save_backup(&self, backup: &Backup) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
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
        if !self.blobs.is_active() {
            return Ok(());
        }
        let doc = nanny_document::statement(st);
        let name = |ext: &str| layout::statement_name(&st.run, ext);
        // Write both, then report the first failure.
        let a = self
            .put_doc(&self.html, &doc, &layout::statement_key(&st.run.id), name)
            .await;
        let b = self
            .put_doc(
                &self.pdf,
                &doc,
                &layout::statement_pdf_key(&st.run.id),
                name,
            )
            .await;
        a?;
        Ok(b?)
    }

    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let a = self.blobs.remove(&layout::statement_key(run_id)).await;
        let b = self.blobs.remove(&layout::statement_pdf_key(run_id)).await;
        a?;
        Ok(b?)
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let y = report.year();
        let doc = nanny_document::year(report);
        let name = |ext: &str| layout::year_summary_name(y, ext);
        let csv = nanny_render::csv::pay_runs(&report.runs());
        // Write all three, then report the first failure.
        let a = self
            .put_doc(&self.html, &doc, &layout::year_summary_key(y), name)
            .await;
        let b = self
            .put_doc(&self.pdf, &doc, &layout::year_summary_pdf_key(y), name)
            .await;
        let c = self
            .blobs
            .put(
                &layout::year_csv_key(y),
                &layout::year_csv_name(y),
                CSV,
                csv.as_bytes(),
            )
            .await;
        a?;
        b?;
        Ok(c?)
    }
}
