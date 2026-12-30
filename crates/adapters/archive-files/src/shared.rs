//! [`SharedArchive`]: the employee's copies as readable files, for a folder the owner shares with
//! her. Only what is hers: her copy of each pay statement (without the owner's note or "recorded
//! as sent"), and her W-2 copies once the year is over. Never the backup, the employer's taxes,
//! the CSV or the year summaries.
//!
//! The names start with `/`: a top-level folder of its own, beside the owner's archive and not
//! inside it, so sharing it shows nothing else.
//!
//! | key | name |
//! |---|---|
//! | `shared/<run id>` | `/Pay statements and tax forms/<year>/Pay statement <pay date>.pdf` |
//! | `shared-w2/<year>` | `/Pay statements and tax forms/<year>/W-2 <year>.pdf` |

use nanny_app::{Archive, ArchiveError, Backup, BlobStore, Clock, Statement, TaxForms, YearReport};
use nanny_document::DocumentRenderer;

/// The folder to share, as the start of every name.
pub const SHARED_FOLDER: &str = "/Pay statements and tax forms";

pub fn statement_key(run_id: &str) -> String {
    format!("shared/{run_id}")
}

pub fn w2_key(year: i32) -> String {
    format!("shared-w2/{year}")
}

/// [`Archive`] of the shared folder, through `P` (the PDF renderer) into any [`BlobStore`]. `C`
/// says when a year is over: a W-2 changes with each pay run, so she gets it only when final.
#[derive(Clone, Debug, Default)]
pub struct SharedArchive<B, P, C> {
    blobs: B,
    pdf: P,
    clock: C,
}

impl<B, P, C> SharedArchive<B, P, C> {
    pub fn new(blobs: B, pdf: P, clock: C) -> Self {
        SharedArchive { blobs, pdf, clock }
    }
}

impl<B: BlobStore, P: DocumentRenderer, C: Clock> Archive for SharedArchive<B, P, C> {
    /// The backup is the owner's.
    async fn save_backup(&self, _: &Backup) -> Result<(), ArchiveError> {
        Ok(())
    }

    async fn save_statement(&self, st: &Statement) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let d = st.run.input.pay_date;
        let file = self.pdf.render(&nanny_document::statement_for_employee(st));
        let name = format!(
            "{SHARED_FOLDER}/{}/Pay statement {d}.{}",
            d.year, file.extension
        );
        Ok(self
            .blobs
            .put(&statement_key(&st.run.id), &name, file.mime, &file.bytes)
            .await?)
    }

    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        Ok(self.blobs.remove(&statement_key(run_id)).await?)
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        let y = report.year();
        if !self.blobs.is_active() || self.clock.today().year <= y {
            return Ok(());
        }
        let Some(st) = report.statements.first() else {
            // Every pay run of the year was deleted, so there is no W-2 either.
            return Ok(self.blobs.remove(&w2_key(y)).await?);
        };
        // Not while anything on it would print as "(not set)".
        let forms = TaxForms::build(y, &report.runs(), &st.profile);
        let Some(f) = forms.filter(|f| f.missing.is_empty()) else {
            return Ok(());
        };
        let file = self.pdf.render(&nanny_document::w2_employee_copies(&f));
        let name = format!("{SHARED_FOLDER}/{y}/W-2 {y}.{}", file.extension);
        Ok(self
            .blobs
            .put(&w2_key(y), &name, file.mime, &file.bytes)
            .await?)
    }
}
