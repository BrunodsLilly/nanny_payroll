//! Synthetic payroll for the renderers' tests (feature `test-support`). Made-up names and
//! figures only.

use nanny_app::{Profile, Statement, YearReport};
use nanny_domain::{Cents, Date, Hours, PayResult, PayRun, PaySettings, WeekInput, recompute_year};

/// The synthetic year: 2026, which has tax tables.
pub const YEAR: i32 = 2026;

pub fn profile() -> Profile {
    Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: PaySettings {
            hourly_rate: Cents(2550),
            ..PaySettings::default()
        },
    }
}

/// The `i`th Friday of 2026, from January 2 (`i` below 52).
pub fn friday(i: usize) -> Date {
    const DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut day = 2 + 7 * i as u32;
    let mut month = 0;
    while day > DAYS[month] {
        day -= DAYS[month];
        month += 1;
    }
    Date::new(YEAR, month as u8 + 1, day as u8).expect("a 2026 date")
}

/// Week `i` of the synthetic year: overtime every third week, sick hours every fifth, an
/// amount sent every second (different from net every fourth), a note every seventh.
pub fn week(i: usize) -> WeekInput {
    WeekInput {
        pay_date: friday(i),
        hours: Hours(if i.is_multiple_of(3) {
            4650
        } else {
            3800 + (i as u32 % 4) * 50
        }),
        daily_overtime: Hours(if i.is_multiple_of(3) { 150 } else { 0 }),
        sick_hours_used: Hours(if i.is_multiple_of(5) { 400 } else { 0 }),
        // Filled in by `year_runs` once net is known.
        amount_sent: None,
        note: if i.is_multiple_of(7) {
            format!("Synthetic note {i} & <test>")
        } else {
            String::new()
        },
    }
}

/// `weeks` runs of the synthetic year (at most 52), computed in order, with `settings`.
pub fn year_runs(weeks: usize, settings: &PaySettings) -> Vec<PayRun> {
    let mut runs: Vec<PayRun> = (0..weeks)
        .map(|i| PayRun {
            id: format!("run-{:04}", i + 1),
            input: week(i),
            settings: settings.clone(),
            result: PayResult::default(),
        })
        .collect();
    recompute_year(&mut runs, YEAR).expect("2026 tables");
    for (i, r) in runs.iter_mut().enumerate() {
        if i.is_multiple_of(2) {
            let off = if i.is_multiple_of(4) {
                Cents(-1234)
            } else {
                Cents::ZERO
            };
            r.input.amount_sent = Some(r.result.net + off);
        }
    }
    // Amounts sent change the warnings, so compute once more.
    recompute_year(&mut runs, YEAR).expect("2026 tables");
    runs
}

/// A synthetic year of `weeks` statements (at most 52) for [`profile`].
pub fn year(weeks: usize) -> YearReport {
    let p = profile();
    YearReport::build(YEAR, &year_runs(weeks, &p.pay), &p)
}

/// One statement: the first week of a synthetic year with `profile`'s names and settings.
pub fn statement(profile: &Profile, input: WeekInput) -> Statement {
    let mut runs = vec![PayRun {
        id: "run-0001".into(),
        input,
        settings: profile.pay.clone(),
        result: PayResult::default(),
    }];
    recompute_year(&mut runs, YEAR).expect("2026 tables");
    Statement::build(&runs, &runs[0], profile)
}
