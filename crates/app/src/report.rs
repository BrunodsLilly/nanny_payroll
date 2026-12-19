//! Read models: what a pay statement and a year's report show, gathered from the store so
//! every output (the page, archive files, downloads) starts from the same values. Plain domain
//! types; no formatting.

use crate::profile::Profile;
use nanny_domain::{PayRun, Totals, YearSummary, newest_first, statement_ytd};

/// One week's pay statement: the run, who is paid, and the year to date through this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub run: PayRun,
    pub profile: Profile,
    pub ytd: Totals,
}

impl Statement {
    /// The statement of `run`, with its year to date from `all` (every stored run).
    pub fn build(all: &[PayRun], run: &PayRun, profile: &Profile) -> Statement {
        Statement {
            run: run.clone(),
            profile: profile.clone(),
            ytd: statement_ytd(all, run),
        }
    }
}

/// A year: its summary by quarter and every statement, in pay-date order, each with its own
/// year to date.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YearReport {
    pub summary: YearSummary,
    pub statements: Vec<Statement>,
}

impl YearReport {
    /// The report for `year` from `all` (every stored run). A year with no runs has an empty
    /// summary and no statements.
    pub fn build(year: i32, all: &[PayRun], profile: &Profile) -> YearReport {
        let mut runs: Vec<PayRun> = all
            .iter()
            .filter(|r| r.input.pay_date.year == year)
            .cloned()
            .collect();
        // Pay-date order, then id: the reverse of `newest_first`.
        newest_first(&mut runs);
        runs.reverse();
        YearReport {
            summary: YearSummary::build(year, all),
            statements: runs
                .iter()
                .map(|r| Statement::build(all, r, profile))
                .collect(),
        }
    }

    pub fn year(&self) -> i32 {
        self.summary.year
    }

    /// The year's runs, in pay-date order.
    pub fn runs(&self) -> Vec<PayRun> {
        self.statements.iter().map(|s| s.run.clone()).collect()
    }
}
