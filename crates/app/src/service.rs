//! Use cases. Generic over the ports, so the same code runs in the browser, a CLI or tests.

use crate::backup::{self, Backup};
use crate::csv;
use crate::ports::{
    Archive, Clock, IdGenerator, NoArchive, PayRunStore, SettingsStore, StoreError,
};
use crate::profile::Profile;
use crate::report::{Statement, YearReport};
use crate::tax::TaxForms;
use nanny_domain::{
    DomainError, PayResult, PayRun, WeekInput, YearSummary, calculate, newest_first,
    recompute_year, validate, year_to_date, years_with_runs,
};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppError {
    Domain(DomainError),
    Store(StoreError),
    NotFound(String),
    BadFile(String),
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Domain(e) => e.fmt(f),
            AppError::Store(e) => e.fmt(f),
            AppError::NotFound(id) => write!(f, "No pay run with id {id}."),
            AppError::BadFile(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for AppError {}

impl From<DomainError> for AppError {
    fn from(e: DomainError) -> Self {
        AppError::Domain(e)
    }
}

impl From<StoreError> for AppError {
    fn from(e: StoreError) -> Self {
        AppError::Store(e)
    }
}

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub pay_runs: usize,
    /// Years that could not be recomputed because no tax table exists for them.
    pub years_without_tables: Vec<i32>,
}

/// The use cases. `A` is the optional [`Archive`]; [`Payroll::new`] starts with none.
pub struct Payroll<R, S, C, G, A = NoArchive> {
    runs: R,
    settings: S,
    clock: C,
    ids: G,
    archive: A,
}

impl<R, S, C, G> Payroll<R, S, C, G, NoArchive> {
    pub fn new(runs: R, settings: S, clock: C, ids: G) -> Self {
        Payroll {
            runs,
            settings,
            clock,
            ids,
            archive: NoArchive,
        }
    }
}

impl<R, S, C, G, A> Payroll<R, S, C, G, A> {
    /// Keep a copy of every change in `archive`.
    pub fn with_archive<B: Archive>(self, archive: B) -> Payroll<R, S, C, G, B> {
        Payroll {
            runs: self.runs,
            settings: self.settings,
            clock: self.clock,
            ids: self.ids,
            archive,
        }
    }

    pub fn archive(&self) -> &A {
        &self.archive
    }
}

impl<R: PayRunStore, S: SettingsStore, C: Clock, G: IdGenerator, A: Archive>
    Payroll<R, S, C, G, A>
{
    pub fn today(&self) -> nanny_domain::Date {
        self.clock.today()
    }

    pub async fn profile(&self) -> Result<Profile> {
        Ok(self.settings.load().await?.unwrap_or_default())
    }

    /// Names appear on every statement, so the whole archive is refreshed.
    pub async fn save_profile(&self, profile: &Profile) -> Result<()> {
        self.settings.save(profile).await?;
        self.archive_everything().await;
        Ok(())
    }

    /// What a week would pay with the current settings, without saving. `editing` excludes that
    /// run from year-to-date so an edit previews correctly.
    pub async fn preview(&self, input: &WeekInput, editing: Option<&str>) -> Result<PayResult> {
        let profile = self.profile().await?;
        let table = validate(input, &profile.pay)?;
        let runs: Vec<PayRun> = self
            .runs
            .list()
            .await?
            .into_iter()
            .filter(|r| Some(r.id.as_str()) != editing)
            .collect();
        let id = editing.unwrap_or("\u{10FFFF}");
        let ytd = year_to_date(&runs, input.pay_date, id);
        Ok(calculate(input, &profile.pay, ytd, &table))
    }

    /// Save a new week, or replace an existing one when `id` is given. Recomputes the year.
    pub async fn record(&self, input: WeekInput, id: Option<String>) -> Result<PayRun> {
        let profile = self.profile().await?;
        validate(&input, &profile.pay)?;
        let mut all = self.runs.list().await?;
        let mut years = Vec::new();
        let id = match id {
            Some(id) => {
                let pos = all
                    .iter()
                    .position(|r| r.id == id)
                    .ok_or(AppError::NotFound(id.clone()))?;
                let old_year = all[pos].input.pay_date.year;
                all[pos].input = input;
                all[pos].settings = profile.pay.clone();
                if old_year != all[pos].input.pay_date.year {
                    let _ = recompute_year(&mut all, old_year);
                    years.push(old_year);
                }
                id
            }
            None => {
                let id = self.ids.next_id();
                all.push(PayRun {
                    id: id.clone(),
                    input,
                    settings: profile.pay.clone(),
                    result: PayResult::default(),
                });
                id
            }
        };
        let year = all
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.input.pay_date.year)
            .unwrap_or_default();
        recompute_year(&mut all, year)?;
        self.runs.put_many(&all).await?;
        years.push(year);
        self.archive_years(&all, &profile, &years).await;
        self.archive_backup().await;
        Ok(all.into_iter().find(|r| r.id == id).expect("just stored"))
    }

    pub async fn delete(&self, id: &str) -> Result<()> {
        let mut all = self.runs.list().await?;
        let year = all
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.input.pay_date.year)
            .ok_or(AppError::NotFound(id.to_string()))?;
        all.retain(|r| r.id != id);
        self.runs.delete(id).await?;
        if recompute_year(&mut all, year).is_ok() {
            self.runs.put_many(&all).await?;
        }
        let _ = self.archive.remove_statement(id).await;
        if let Ok(profile) = self.profile().await {
            self.archive_years(&all, &profile, &[year]).await;
        }
        self.archive_backup().await;
        Ok(())
    }

    pub async fn history(&self) -> Result<Vec<PayRun>> {
        let mut all = self.runs.list().await?;
        newest_first(&mut all);
        Ok(all)
    }

    pub async fn get(&self, id: &str) -> Result<PayRun> {
        self.runs
            .list()
            .await?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or(AppError::NotFound(id.to_string()))
    }

    pub async fn year_summary(&self, year: i32) -> Result<YearSummary> {
        Ok(YearSummary::build(year, &self.runs.list().await?))
    }

    /// One run's pay statement, with its year to date. A missing id is [`AppError::NotFound`].
    pub async fn statement(&self, id: &str) -> Result<Statement> {
        let all = self.runs.list().await?;
        let run = all
            .iter()
            .find(|r| r.id == id)
            .ok_or(AppError::NotFound(id.to_string()))?;
        Ok(Statement::build(&all, run, &self.profile().await?))
    }

    /// A year's summary and every statement in it, in pay-date order. A year with no runs has
    /// no statements.
    pub async fn year_report(&self, year: i32) -> Result<YearReport> {
        let all = self.runs.list().await?;
        Ok(YearReport::build(year, &all, &self.profile().await?))
    }

    /// The year's W-2 and W-3 and what Settings still lacks for them; `None` for a year with
    /// no runs.
    pub async fn tax_forms(&self, year: i32) -> Result<Option<TaxForms>> {
        let all = self.runs.list().await?;
        Ok(TaxForms::build(year, &all, &self.profile().await?))
    }

    pub async fn export(&self) -> Result<Backup> {
        let mut runs = self.runs.list().await?;
        newest_first(&mut runs);
        runs.reverse();
        Ok(Backup {
            format: backup::FORMAT.into(),
            version: backup::VERSION,
            exported_on: self.clock.today(),
            profile: self.profile().await?,
            runs,
        })
    }

    /// Replace everything with the backup's contents.
    pub async fn import_backup(&self, json: &str) -> Result<ImportReport> {
        let b = Backup::from_json(json).map_err(AppError::BadFile)?;
        let mut runs = b.runs;
        let report = recompute_all(&mut runs);
        let before = self.runs.list().await?;
        self.settings.save(&b.profile).await?;
        self.runs.replace_all(&runs).await?;
        for old in before.iter().filter(|o| !runs.iter().any(|r| r.id == o.id)) {
            let _ = self.archive.remove_statement(&old.id).await;
        }
        self.archive_everything().await;
        Ok(report)
    }

    /// Add past weeks from CSV, using the current settings (and the row's rate when given).
    pub async fn import_csv(&self, text: &str) -> Result<ImportReport> {
        let rows = csv::parse(text).map_err(AppError::BadFile)?;
        let profile = self.profile().await?;
        let mut all = self.runs.list().await?;
        for row in rows {
            let mut settings = profile.pay.clone();
            if let Some(rate) = row.hourly_rate {
                settings.hourly_rate = rate;
            }
            validate(&row.input, &settings)
                .map_err(|e| AppError::BadFile(format!("Pay date {}: {e}", row.input.pay_date)))?;
            all.push(PayRun {
                id: self.ids.next_id(),
                input: row.input,
                settings,
                result: PayResult::default(),
            });
        }
        let report = recompute_all(&mut all);
        self.runs.put_many(&all).await?;
        self.archive_everything().await;
        Ok(ImportReport {
            pay_runs: all.len(),
            ..report
        })
    }

    /// Write the whole archive again: the backup, every statement and every year. For
    /// "sync now" and after an archive was connected. Only reading the store can fail this.
    ///
    /// With no pay weeks it leaves the backup alone: a browser that has none (a phone, a new
    /// computer) must not replace the archived backup of one that has them. Deleting the last
    /// week still writes the empty backup, since that is what the owner did.
    pub async fn sync_archive(&self) -> Result<()> {
        let all = self.runs.list().await?;
        let profile = self.profile().await?;
        self.archive_years(&all, &profile, &years_with_runs(&all))
            .await;
        if !all.is_empty() {
            self.archive_backup().await;
        }
        Ok(())
    }

    async fn archive_everything(&self) {
        let _ = self.sync_archive().await;
    }

    async fn archive_backup(&self) {
        if let Ok(b) = self.export().await {
            let _ = self.archive.save_backup(&b).await;
        }
    }

    /// Every statement of each year, in pay-date order, then the year's summary and runs.
    async fn archive_years(&self, all: &[PayRun], profile: &Profile, years: &[i32]) {
        let mut years = years.to_vec();
        years.sort_unstable();
        years.dedup();
        for y in years {
            let report = YearReport::build(y, all, profile);
            for st in &report.statements {
                let _ = self.archive.save_statement(st).await;
            }
            let _ = self.archive.save_year(&report).await;
        }
    }
}

fn recompute_all(runs: &mut [PayRun]) -> ImportReport {
    let mut years: Vec<i32> = runs.iter().map(|r| r.input.pay_date.year).collect();
    years.sort_unstable();
    years.dedup();
    let years_without_tables = years
        .into_iter()
        .filter(|&y| recompute_year(runs, y).is_err())
        .collect();
    ImportReport {
        pay_runs: runs.len(),
        years_without_tables,
    }
}
