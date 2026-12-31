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
        ..Profile::default()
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
        bonus: Cents::ZERO,
        // Filled in by `year_runs` once net is known.
        amount_sent: None,
        note: if i.is_multiple_of(7) {
            format!("Synthetic note {i} & <test>")
        } else {
            String::new()
        },
        period_start: None,
        period_end: None,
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

// ---------------------------------------------------------------------------------------------
// Tax forms: the fixture year of `crates/domain/tests/fixtures/w2_2026.md`, with fake identity.

/// Every identity field set, to the fake values the tests may use.
pub fn tax_profile() -> Profile {
    let address = nanny_domain::Address::new("1 Test Street", "Testville", "CA", "90000")
        .expect("a valid address");
    Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: PaySettings {
            hourly_rate: Cents(2850),
            sdi_bp: 130,
            withhold_federal: true,
            withhold_california: true,
            ca_allowances: 1,
            ca_ui_bp: 340,
        },
        employer_ein: nanny_domain::Ein::parse("00-0000000"),
        employer_address: Some(address.clone()),
        employee_address: Some(address),
        employee_ssn_last4: nanny_domain::SsnLast4::parse("0000"),
        employer_state_id: nanny_domain::EddAccount::parse("00000000"),
        employee_lives_in: false,
        usual_start: None,
    }
}

/// The fixture year's 52 runs for `settings`: 40 h weeks but for weekly overtime, California
/// daily overtime and sick pay in the weeks the fixture lists.
pub fn tax_year_runs(settings: &PaySettings) -> Vec<PayRun> {
    const SPECIAL: [(usize, u32, u32, u32); 7] = [
        (9, 4500, 0, 0),     // 2026-03-06
        (11, 3200, 0, 800),  // 2026-03-20
        (15, 3800, 200, 0),  // 2026-04-17
        (23, 4400, 200, 0),  // 2026-06-12
        (30, 4800, 0, 0),    // 2026-07-31
        (36, 4200, 300, 0),  // 2026-09-11
        (42, 2400, 0, 1600), // 2026-10-23
    ];
    let mut runs: Vec<PayRun> = (0..52)
        .map(|i| {
            let (h, daily, sick) = SPECIAL
                .iter()
                .find(|s| s.0 == i)
                .map(|s| (s.1, s.2, s.3))
                .unwrap_or((4000, 0, 0));
            PayRun {
                id: format!("run-{:04}", i + 1),
                input: WeekInput {
                    pay_date: friday(i),
                    hours: Hours(h),
                    daily_overtime: Hours(daily),
                    sick_hours_used: Hours(sick),
                    ..WeekInput::default()
                },
                settings: settings.clone(),
                result: PayResult::default(),
            }
        })
        .collect();
    recompute_year(&mut runs, YEAR).expect("2026 tables");
    runs
}

/// The fixture year's tax forms for `profile` (its pay settings drive the runs).
pub fn tax_forms_for(profile: &Profile) -> nanny_app::TaxForms {
    nanny_app::TaxForms::build(YEAR, &tax_year_runs(&profile.pay), profile)
        .expect("the fixture year has runs")
}

/// The fixture year's tax forms with every identity field set.
pub fn tax_forms() -> nanny_app::TaxForms {
    tax_forms_for(&tax_profile())
}
