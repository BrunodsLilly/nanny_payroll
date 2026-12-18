//! Use cases. Generic over the ports, so the same code runs in the browser, a CLI or tests.

use crate::backup::{self, Backup};
use crate::csv;
use crate::ports::{Clock, IdGenerator, PayRunStore, SettingsStore, StoreError};
use crate::profile::Profile;
use nanny_domain::{
    DomainError, PayResult, PayRun, WeekInput, YearSummary, calculate, newest_first,
    recompute_year, validate, year_to_date,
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

pub struct Payroll<R, S, C, G> {
    runs: R,
    settings: S,
    clock: C,
    ids: G,
}

impl<R: PayRunStore, S: SettingsStore, C: Clock, G: IdGenerator> Payroll<R, S, C, G> {
    pub fn new(runs: R, settings: S, clock: C, ids: G) -> Self {
        Payroll {
            runs,
            settings,
            clock,
            ids,
        }
    }

    pub fn today(&self) -> nanny_domain::Date {
        self.clock.today()
    }

    pub async fn profile(&self) -> Result<Profile> {
        Ok(self.settings.load().await?.unwrap_or_default())
    }

    pub async fn save_profile(&self, profile: &Profile) -> Result<()> {
        Ok(self.settings.save(profile).await?)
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
        self.settings.save(&b.profile).await?;
        self.runs.replace_all(&runs).await?;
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
        Ok(ImportReport {
            pay_runs: all.len(),
            ..report
        })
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
