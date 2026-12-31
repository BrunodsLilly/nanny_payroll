//! A pay run: one week's input, the settings in force, and the computed result.

use crate::date::Date;
use crate::money::Cents;
use crate::pay::{PayResult, PaySettings, WeekInput, YearToDate, calculate};
use crate::table::TaxTable;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayRun {
    pub id: String,
    pub input: WeekInput,
    pub settings: PaySettings,
    /// Stored so history reads without recomputing; refreshed by `recompute_year`.
    pub result: PayResult,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomainError {
    NoTaxTable {
        year: i32,
    },
    NothingToPay,
    /// [`DomainError::NothingToPay`] when a bonus was entered: it needs a week's pay beside it.
    OnlyBonus,
    NegativeBonus,
    NoHourlyRate,
    BadPeriod,
    /// A workday with neither time.
    NoTimes,
    LeftBeforeArriving,
    /// "Left" with no arrival recorded that day.
    NotArrived,
    /// Another record already holds that date.
    DayTaken(Date),
    /// The time was already recorded that day; correcting it is an edit.
    AlreadyRecorded,
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DomainError::NoTaxTable { year } => write!(
                f,
                "There are no tax tables for {year} yet, so a pay date in {year} can't be calculated. Add the {year} tables first."
            ),
            DomainError::NothingToPay => f.write_str("Enter the hours worked or sick hours used."),
            DomainError::OnlyBonus => f.write_str(
                "Enter the hours worked or sick hours used. A bonus is paid with a week's pay.",
            ),
            DomainError::NegativeBonus => f.write_str("The bonus can't be less than zero."),
            DomainError::NoHourlyRate => f.write_str("Set the hourly rate in Settings first."),
            DomainError::BadPeriod => f.write_str(
                "The pay period must start on or before it ends, end on or before the pay date, and last at most 31 days.",
            ),
            DomainError::NoTimes => f.write_str("Enter an arrival or a departure time."),
            DomainError::LeftBeforeArriving => {
                f.write_str("The departure must be after the arrival, on the same day.")
            }
            DomainError::NotArrived => {
                f.write_str("No arrival is recorded today. Add it on the Times page first.")
            }
            DomainError::DayTaken(d) => {
                write!(f, "{d} already has times. Edit that day instead.")
            }
            DomainError::AlreadyRecorded => {
                f.write_str("That time is already recorded today. Correct it on the Times page.")
            }
        }
    }
}

impl std::error::Error for DomainError {}

impl PayRun {
    /// This week's FLSA overtime premium (code TT), from the hours worked and the rate it was
    /// paid at: never from the stored result, which runs saved before TT existed lack.
    pub fn flsa_overtime_premium(&self) -> Cents {
        crate::pay::flsa_overtime_premium(self.input.hours, self.settings.hourly_rate)
    }
}

/// Check a week before it is calculated or stored.
pub fn validate(input: &WeekInput, settings: &PaySettings) -> Result<TaxTable, DomainError> {
    let year = input.pay_date.year;
    let table = TaxTable::for_year(year).ok_or(DomainError::NoTaxTable { year })?;
    if settings.hourly_rate <= Cents::ZERO {
        return Err(DomainError::NoHourlyRate);
    }
    if input.hours.0 == 0 && input.sick_hours_used.0 == 0 {
        return Err(if input.bonus == Cents::ZERO {
            DomainError::NothingToPay
        } else {
            DomainError::OnlyBonus
        });
    }
    if input.bonus < Cents::ZERO {
        return Err(DomainError::NegativeBonus);
    }
    let (start, end) = input.period();
    let span = end.days_since_epoch() - start.days_since_epoch();
    if start > end || end > input.pay_date || span > 30 {
        return Err(DomainError::BadPeriod);
    }
    Ok(table)
}

/// Year-to-date wages paid before `date` (and, on the same date, before `id`) in that year.
pub fn year_to_date(runs: &[PayRun], date: Date, id: &str) -> YearToDate {
    let gross = runs
        .iter()
        .filter(|r| r.input.pay_date.year == date.year)
        .filter(|r| (r.input.pay_date, r.id.as_str()) < (date, id))
        .map(|r| r.result.gross)
        .sum();
    YearToDate { gross }
}

/// Recompute every run in `year`, in pay-date order, so wage-base caps follow the corrected
/// history. Runs from other years are left alone. Returns the ids whose results changed.
pub fn recompute_year(runs: &mut [PayRun], year: i32) -> Result<Vec<String>, DomainError> {
    let table = TaxTable::for_year(year).ok_or(DomainError::NoTaxTable { year })?;
    let mut idx: Vec<usize> = (0..runs.len())
        .filter(|&i| runs[i].input.pay_date.year == year)
        .collect();
    idx.sort_by(|&a, &b| {
        (runs[a].input.pay_date, &runs[a].id).cmp(&(runs[b].input.pay_date, &runs[b].id))
    });
    let mut ytd = YearToDate::default();
    let mut changed = Vec::new();
    for i in idx {
        let r = &mut runs[i];
        let fresh = calculate(&r.input, &r.settings, ytd, &table);
        ytd.gross += fresh.gross;
        if fresh != r.result {
            r.result = fresh;
            changed.push(r.id.clone());
        }
    }
    Ok(changed)
}

/// Sort newest first, for history lists.
pub fn newest_first(runs: &mut [PayRun]) {
    runs.sort_by(|a, b| (b.input.pay_date, &b.id).cmp(&(a.input.pay_date, &a.id)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::Hours;

    pub(crate) fn run(id: &str, date: &str, hours: u32) -> PayRun {
        PayRun {
            id: id.into(),
            input: WeekInput {
                pay_date: Date::parse(date).unwrap(),
                hours: Hours(hours),
                ..WeekInput::default()
            },
            settings: PaySettings {
                hourly_rate: Cents(2500),
                ..PaySettings::default()
            },
            result: PayResult::default(),
        }
    }

    #[test]
    fn recompute_applies_caps_in_date_order() {
        // Eight 40-hour weeks at $25 = $1,000 each; FUTA stops after $7,000.
        let mut runs: Vec<PayRun> = (1..=8)
            .rev()
            .map(|w| run(&format!("r{w}"), &format!("2026-02-{:02}", w), 4000))
            .collect();
        recompute_year(&mut runs, 2026).unwrap();
        let by_id = |id: &str| runs.iter().find(|r| r.id == id).unwrap().result.clone();
        assert_eq!(by_id("r7").futa, Cents(2100));
        assert_eq!(by_id("r8").futa, Cents::ZERO);
        // Delete an early week: the last week now falls under the cap again.
        runs.retain(|r| r.id != "r1");
        let changed = recompute_year(&mut runs, 2026).unwrap();
        assert_eq!(changed, vec!["r8".to_string()]);
        assert_eq!(
            runs.iter().find(|r| r.id == "r8").unwrap().result.futa,
            Cents(2100)
        );
    }

    #[test]
    fn pay_period_defaults_and_validation() {
        let mut r = run("a", "2026-01-09", 4000);
        let (s, e) = r.input.period();
        assert_eq!(
            (s.to_string(), e.to_string()),
            ("2026-01-03".into(), "2026-01-09".into())
        );
        assert!(validate(&r.input, &r.settings).is_ok());
        r.input.period_start = Date::parse("2026-01-05");
        r.input.period_end = Date::parse("2026-01-04");
        assert_eq!(validate(&r.input, &r.settings), Err(DomainError::BadPeriod));
        r.input.period_end = Date::parse("2026-01-10");
        assert_eq!(validate(&r.input, &r.settings), Err(DomainError::BadPeriod));
        r.input.period_start = Date::parse("2025-12-01");
        r.input.period_end = Date::parse("2026-01-08");
        assert_eq!(validate(&r.input, &r.settings), Err(DomainError::BadPeriod));
        r.input.period_start = Date::parse("2025-12-27");
        r.input.period_end = Date::parse("2026-01-02");
        assert!(validate(&r.input, &r.settings).is_ok());
    }

    #[test]
    fn validation() {
        let r = run("a", "2028-01-07", 4000);
        assert_eq!(
            validate(&r.input, &r.settings),
            Err(DomainError::NoTaxTable { year: 2028 })
        );
        let r = run("a", "2026-01-08", 0);
        assert_eq!(
            validate(&r.input, &r.settings),
            Err(DomainError::NothingToPay)
        );
        let mut r = run("a", "2026-01-08", 100);
        r.settings.hourly_rate = Cents::ZERO;
        assert_eq!(
            validate(&r.input, &r.settings),
            Err(DomainError::NoHourlyRate)
        );
    }

    #[test]
    fn ytd_counts_earlier_runs_only() {
        let mut runs = vec![run("a", "2026-01-02", 4000), run("b", "2026-01-09", 4000)];
        recompute_year(&mut runs, 2026).unwrap();
        let d = Date::parse("2026-01-09").unwrap();
        assert_eq!(year_to_date(&runs, d, "b").gross, Cents(100_000));
        assert_eq!(year_to_date(&runs, d, "zz").gross, Cents(200_000));
    }
}
