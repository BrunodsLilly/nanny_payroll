//! [`NannyArchive`]: the employee's own view of the payroll, as files for her space. Only what
//! is hers: her copy of each pay statement (as PDF, without the owner's note or "recorded as
//! sent"), her W-2 copies, a small index per year, and the list of years. Never the backup, the
//! employer's taxes, or the year summaries.
//!
//! | key | what |
//! |---|---|
//! | `years` | [`NannyYears`] JSON |
//! | `index/<year>` | [`NannyIndex`] JSON |
//! | `mine/<run id>` | her statement PDF |
//! | `w2/<year>` | her W-2 copies (B, C and 2) as one PDF, once every field of the form is set |

use crate::JSON;
use nanny_app::{Archive, ArchiveError, Backup, Statement, TaxForms, YearReport};
use nanny_app::{BlobError, BlobStore};
use nanny_document::DocumentRenderer;
use nanny_domain::{Cents, Date, Hours};
use serde::{Deserialize, Serialize};

pub const YEARS_KEY: &str = "years";
pub const YEARS_NAME: &str = "years.json";

pub fn index_key(year: i32) -> String {
    format!("index/{year}")
}

pub fn index_name(year: i32) -> String {
    format!("{year}/index.json")
}

pub fn statement_key(run_id: &str) -> String {
    format!("mine/{run_id}")
}

pub fn w2_key(year: i32) -> String {
    format!("w2/{year}")
}

pub fn w2_name(year: i32) -> String {
    format!("{year}/W-2 {year}.pdf")
}

/// The years that have pay runs, newest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NannyYears {
    pub years: Vec<i32>,
}

/// How a week's pay was worked out: what the statement's lines say, as amounts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NannyDetail {
    pub hourly_rate: Cents,
    pub regular_hours: Hours,
    pub regular_pay: Cents,
    pub overtime_hours: Hours,
    pub overtime_pay: Cents,
    pub sick_hours: Hours,
    pub sick_pay: Cents,
    /// Absent (0) from an index written before it existed.
    #[serde(default)]
    pub bonus_pay: Cents,
    pub social_security: Cents,
    pub medicare: Cents,
    pub sdi: Cents,
    pub federal_income_tax: Cents,
    pub california_income_tax: Cents,
}

/// One pay statement in her index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NannyEntry {
    pub run_id: String,
    pub pay_date: Date,
    pub period_start: Date,
    pub period_end: Date,
    /// Regular, overtime and paid sick hours.
    pub hours: Hours,
    pub gross: Cents,
    pub withheld: Cents,
    pub net: Cents,
    /// Absent from an index written before it existed.
    #[serde(default)]
    pub detail: Option<NannyDetail>,
    /// The logical key of the statement PDF.
    pub file: String,
}

/// A year of her statements, newest first, with the year's totals so far.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NannyIndex {
    pub year: i32,
    pub statements: Vec<NannyEntry>,
    pub hours: Hours,
    pub gross: Cents,
    pub withheld: Cents,
    pub net: Cents,
    /// Paid sick leave available after the year's last pay run, in hundredths of an hour.
    pub sick_balance: i64,
    /// Her W-2 copies for the year are in her space. They change with each pay run, so they are
    /// final only once the year is over; her page offers them from then.
    #[serde(default)]
    pub w2: bool,
}

impl NannyIndex {
    pub fn of(report: &YearReport) -> NannyIndex {
        let mut statements: Vec<NannyEntry> = report
            .statements
            .iter()
            .map(|st| {
                let r = &st.run.result;
                let (period_start, period_end) = st.run.input.period();
                NannyEntry {
                    run_id: st.run.id.clone(),
                    pay_date: st.run.input.pay_date,
                    period_start,
                    period_end,
                    hours: Hours(r.regular_hours.0 + r.overtime_hours.0 + r.sick_hours.0),
                    gross: r.gross,
                    withheld: r.withheld,
                    net: r.net,
                    detail: Some(NannyDetail {
                        hourly_rate: st.run.settings.hourly_rate,
                        regular_hours: r.regular_hours,
                        regular_pay: r.regular_pay,
                        overtime_hours: r.overtime_hours,
                        overtime_pay: r.overtime_pay,
                        sick_hours: r.sick_hours,
                        sick_pay: r.sick_pay,
                        bonus_pay: Cents::ZERO,
                        social_security: r.social_security,
                        medicare: r.medicare,
                        sdi: r.sdi,
                        federal_income_tax: r.federal_income_tax,
                        california_income_tax: r.california_income_tax,
                    }),
                    file: statement_key(&st.run.id),
                }
            })
            .collect();
        statements.reverse();
        let t = &report.summary.year_total;
        NannyIndex {
            year: report.year(),
            statements,
            hours: t.hours,
            gross: t.gross,
            withheld: t.withheld,
            net: t.net,
            sick_balance: report
                .statements
                .last()
                .map(|st| st.ytd.sick_balance())
                .unwrap_or(0),
            w2: w2_forms(report).is_some(),
        }
    }
}

/// The year's W-2, only when nothing on it would print as "(not set)".
pub(crate) fn w2_forms(report: &YearReport) -> Option<TaxForms> {
    let profile = &report.statements.first()?.profile;
    TaxForms::build(report.year(), &report.runs(), profile).filter(|f| f.missing.is_empty())
}

/// [`Archive`] of her space: statements through `P` (the PDF renderer) into any [`BlobStore`]
/// (in the app, an [`crate::EncryptingBlobs`] under her key).
#[derive(Clone, Debug, Default)]
pub struct NannyArchive<B, P> {
    blobs: B,
    pdf: P,
}

impl<B, P> NannyArchive<B, P> {
    pub fn new(blobs: B, pdf: P) -> Self {
        NannyArchive { blobs, pdf }
    }

    pub fn blobs(&self) -> &B {
        &self.blobs
    }
}

impl<B: BlobStore, P: DocumentRenderer> NannyArchive<B, P> {
    async fn put_json(
        &self,
        key: &str,
        name: &str,
        value: &impl Serialize,
    ) -> Result<(), BlobError> {
        let json = serde_json::to_vec(value).expect("index serializes");
        self.blobs.put(key, name, JSON, &json).await
    }
}

impl<B: BlobStore, P: DocumentRenderer> Archive for NannyArchive<B, P> {
    /// Not the backup itself (that is the owner's): only the list of years, which the backup
    /// is the one place to see whole.
    async fn save_backup(&self, backup: &Backup) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let mut years: Vec<i32> = backup.runs.iter().map(|r| r.input.pay_date.year).collect();
        years.sort_unstable_by(|a, b| b.cmp(a));
        years.dedup();
        Ok(self
            .put_json(YEARS_KEY, YEARS_NAME, &NannyYears { years })
            .await?)
    }

    async fn save_statement(&self, st: &Statement) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let d = st.run.input.pay_date;
        let file = self.pdf.render(&nanny_document::statement_for_employee(st));
        Ok(self
            .blobs
            .put(
                &statement_key(&st.run.id),
                &format!("{0}/Pay statement {1}.{2}", d.year, d, file.extension),
                file.mime,
                &file.bytes,
            )
            .await?)
    }

    async fn remove_statement(&self, run_id: &str) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        Ok(self.blobs.remove(&statement_key(run_id)).await?)
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        if !self.blobs.is_active() {
            return Ok(());
        }
        let y = report.year();
        // Before the index, which says it is there. A W-2 that stops being complete stays in her
        // space, unlisted, until it is written again.
        if let Some(f) = w2_forms(report) {
            let file = self.pdf.render(&nanny_document::w2_employee_copies(&f));
            self.blobs
                .put(&w2_key(y), &w2_name(y), file.mime, &file.bytes)
                .await?;
        }
        Ok(self
            .put_json(&index_key(y), &index_name(y), &NannyIndex::of(report))
            .await?)
    }
}
