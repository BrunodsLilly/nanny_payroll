//! Step 2 of `docs/designs/2026-12-19-tax-forms.md`: the identity value objects, every W-2 box
//! of the synthetic 2026 year against `fixtures/w2_2026.md` (checked by the lead against the
//! IRS and EDD sources before any code), the household W-3, and code TT as the FLSA premium only.

use nanny_domain::{
    Address, Cents, Date, Ein, Hours, KindOfEmployer, KindOfPayer, PayResult, PayRun, PaySettings,
    SsnLast4, TaxTable, W3, WeekInput, YearSummary, YearToDate, calculate, recompute_year,
};

// ---------------------------------------------------------------------------------------------
// The fixture year (see fixtures/w2_2026.md, "Synthetic inputs").

fn settings() -> PaySettings {
    PaySettings {
        hourly_rate: Cents(2850),
        sdi_bp: 130,
        withhold_federal: true,
        withhold_california: true,
        ca_allowances: 1,
        ca_ui_bp: 340,
    }
}

/// (pay date, hours, daily overtime, sick hours used), in hundredths of an hour.
const SPECIAL: [(&str, u32, u32, u32); 7] = [
    ("2026-03-06", 4500, 0, 0),
    ("2026-03-20", 3200, 0, 800),
    ("2026-04-17", 3800, 200, 0),
    ("2026-06-12", 4400, 200, 0),
    ("2026-07-31", 4800, 0, 0),
    ("2026-09-11", 4200, 300, 0),
    ("2026-10-23", 2400, 0, 1600),
];

/// The `i`th Friday of 2026, from January 2.
fn friday(i: usize) -> Date {
    const DAYS: [u32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut day = 2 + 7 * i as u32;
    let mut month = 0;
    while day > DAYS[month] {
        day -= DAYS[month];
        month += 1;
    }
    Date::new(2026, month as u8 + 1, day as u8).unwrap()
}

fn input(date: Date, hours: u32, daily: u32, sick: u32) -> WeekInput {
    WeekInput {
        pay_date: date,
        hours: Hours(hours),
        daily_overtime: Hours(daily),
        sick_hours_used: Hours(sick),
        ..WeekInput::default()
    }
}

fn fixture_runs() -> Vec<PayRun> {
    let mut runs: Vec<PayRun> = (0..52)
        .map(|i| {
            let d = friday(i);
            let ds = d.to_string();
            let (h, daily, sick) = SPECIAL
                .iter()
                .find(|s| s.0 == ds)
                .map(|s| (s.1, s.2, s.3))
                .unwrap_or((4000, 0, 0));
            PayRun {
                id: format!("r{i:02}"),
                input: input(d, h, daily, sick),
                settings: settings(),
                result: PayResult::default(),
            }
        })
        .collect();
    recompute_year(&mut runs, 2026).unwrap();
    runs
}

fn fixture_summary() -> YearSummary {
    YearSummary::build(2026, &fixture_runs())
}

fn week(date: &str, hours: u32, daily: u32, sick: u32) -> PayResult {
    calculate(
        &input(Date::parse(date).unwrap(), hours, daily, sick),
        &settings(),
        YearToDate::default(),
        &TaxTable::for_year(2026).unwrap(),
    )
}

// ---------------------------------------------------------------------------------------------
// Value objects.

#[test]
fn ein_takes_nine_digits_and_shows_them_untruncated() {
    let e = Ein::parse("00-0000000").unwrap();
    assert_eq!(e.to_string(), "00-0000000");
    assert_eq!(Ein::parse("000000000"), Some(e.clone()));
    assert_eq!(Ein::parse(" 00-0000000 "), Some(e));
    for bad in [
        "",
        "00000000",
        "0000000000",
        "00-000000",
        "00-00000000",
        "0a-0000000",
        "00-000000x",
        "000-000000",
        "00 0000000",
    ] {
        assert_eq!(Ein::parse(bad), None, "{bad:?} should be rejected");
    }
}

#[test]
fn ssn_last4_takes_four_digits_and_shows_only_them() {
    let s = SsnLast4::parse("0000").unwrap();
    assert_eq!(s.to_string(), "XXX-XX-0000");
    assert_eq!(s.digits(), "0000");
    assert_eq!(SsnLast4::parse(" 0000 "), Some(s));
    // A whole SSN is refused (built at run time: no SSN-shaped literal in the repo).
    let whole = ["000", "00", "0000"].join("-");
    for bad in ["", "000", "00000", "00a0", whole.as_str(), "XXX-XX-0000"] {
        assert_eq!(SsnLast4::parse(bad), None, "{bad:?} should be rejected");
    }
}

#[test]
fn address_needs_street_city_two_letter_state_and_zip() {
    let a = Address::new("1 Test Street", "Testville", "CA", "90000").unwrap();
    assert_eq!(a.to_string(), "1 Test Street, Testville, CA 90000");
    assert_eq!(
        (a.street(), a.city(), a.state(), a.zip()),
        ("1 Test Street", "Testville", "CA", "90000")
    );
    // Trimmed, and the state upper-cased; ZIP+4 is allowed.
    let b = Address::new(" 1 Test Street ", " Testville ", "ca", "90000-0000").unwrap();
    assert_eq!(b.to_string(), "1 Test Street, Testville, CA 90000-0000");
    for (street, city, state, zip) in [
        ("", "Testville", "CA", "90000"),
        ("1 Test Street", "", "CA", "90000"),
        ("1 Test Street", "Testville", "California", "90000"),
        ("1 Test Street", "Testville", "C1", "90000"),
        ("1 Test Street", "Testville", "CA", "9000"),
        ("1 Test Street", "Testville", "CA", "900000"),
        ("1 Test Street", "Testville", "CA", "9000a"),
        ("1 Test Street", "Testville", "CA", "90000-000"),
    ] {
        assert_eq!(
            Address::new(street, city, state, zip),
            None,
            "{street:?} {city:?} {state:?} {zip:?} should be rejected"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Code TT: the FLSA premium only (fixture "Per-run results").

#[test]
fn tt_is_half_the_rate_for_each_hour_over_forty_in_the_week() {
    // 45 h, no daily overtime: 5 h x $14.25.
    assert_eq!(
        week("2026-03-06", 4500, 0, 0).flsa_overtime_premium,
        Cents(7125)
    );
    // 48 h: 8 h x $14.25.
    assert_eq!(
        week("2026-07-31", 4800, 0, 0).flsa_overtime_premium,
        Cents(11_400)
    );
    // 44 h with 2 h past 9 in a day: still 4 h over 40, not the 2 "weekly" hours of pay.rs.
    assert_eq!(
        week("2026-06-12", 4400, 200, 0).flsa_overtime_premium,
        Cents(5700)
    );
    // 42 h with 3 daily: 2 h over 40, not the 3 h paid as daily overtime.
    assert_eq!(
        week("2026-09-11", 4200, 300, 0).flsa_overtime_premium,
        Cents(2850)
    );
    // Rounded like overtime pay: 0.01 h over at $28.50 is 14.25 cents, so 14.
    assert_eq!(
        week("2026-01-02", 4001, 0, 0).flsa_overtime_premium,
        Cents(14)
    );
}

#[test]
fn california_daily_overtime_alone_gives_no_tt() {
    let r = week("2026-04-17", 3800, 200, 0);
    assert_eq!(r.overtime_hours, Hours(200));
    assert_eq!(r.overtime_pay, Cents(8550));
    assert_eq!(r.flsa_overtime_premium, Cents::ZERO);
    let mut runs = vec![PayRun {
        id: "only".into(),
        input: input(Date::parse("2026-04-17").unwrap(), 3800, 200, 0),
        settings: settings(),
        result: PayResult::default(),
    }];
    recompute_year(&mut runs, 2026).unwrap();
    let w2 = YearSummary::build(2026, &runs).w2();
    assert_eq!(w2.box12_tt_qualified_overtime, Cents::ZERO);
}

#[test]
fn sick_hours_are_not_hours_worked_for_tt() {
    // 40 h worked plus 8 sick: nothing over 40.
    assert_eq!(
        week("2026-03-20", 4000, 0, 800).flsa_overtime_premium,
        Cents::ZERO
    );
}

// ---------------------------------------------------------------------------------------------
// Every W-2 box of the fixture year.

#[test]
fn fixture_year_totals() {
    let runs = fixture_runs();
    assert_eq!(runs.len(), 52);
    assert_eq!(runs[0].input.pay_date.to_string(), "2026-01-02");
    assert_eq!(runs[51].input.pay_date.to_string(), "2026-12-25");
    let t = fixture_summary().year_total;
    assert_eq!(t.pay_runs, 52);
    assert_eq!(t.hours, Hours(207_300));
    assert_eq!(t.gross, Cents(6_007_800));
    assert_eq!(t.flsa_overtime_premium, Cents(27_075));
    let overtime: i64 = runs.iter().map(|r| r.result.overtime_pay.0).sum();
    let sick: i64 = runs.iter().map(|r| r.result.sick_pay.0).sum();
    assert_eq!((overtime, sick), (94_050, 68_400));
    let q: Vec<Cents> = fixture_summary().quarters.iter().map(|q| q.gross).collect();
    assert_eq!(
        q,
        vec![
            Cents(1_503_375),
            Cents(1_496_250),
            Cents(1_526_175),
            Cents(1_482_000)
        ]
    );
}

#[test]
fn every_w2_box_equals_the_fixture() {
    let w2 = fixture_summary().w2();
    assert_eq!(w2.box1_wages, Cents(6_007_800));
    assert_eq!(w2.box2_federal_income_tax, Cents(506_053));
    assert_eq!(w2.box3_social_security_wages, Cents(6_007_800));
    assert_eq!(w2.box4_social_security_tax, Cents(372_482));
    assert_eq!(w2.box5_medicare_wages, Cents(6_007_800));
    assert_eq!(w2.box6_medicare_tax, Cents(87_114));
    assert_eq!(w2.box12_tt_qualified_overtime, Cents(27_075));
    // Box 14a, labeled CASDI.
    assert_eq!(w2.box14_ca_sdi, Cents(78_102));
    assert_eq!(w2.box16_state_wages, Cents(6_007_800));
    assert_eq!(w2.box17_state_income_tax, Cents(182_018));
}

#[test]
fn a_live_in_employee_has_no_tt_and_every_other_box_unchanged() {
    let w2 = fixture_summary().w2();
    let live_in = w2.clone().live_in();
    assert_eq!(live_in.box12_tt_qualified_overtime, Cents::ZERO);
    assert_eq!(
        nanny_domain::W2 {
            box12_tt_qualified_overtime: w2.box12_tt_qualified_overtime,
            ..live_in
        },
        w2
    );
}

// ---------------------------------------------------------------------------------------------
// The W-3 (fixture "Form W-3").

#[test]
fn w3_for_one_household_employee_equals_the_w2() {
    let w2 = fixture_summary().w2();
    let w3 = W3::household(std::slice::from_ref(&w2));
    assert_eq!(w3.kind_of_payer, KindOfPayer::Household);
    assert_eq!(w3.kind_of_payer.label(), "Hshld. emp.");
    assert_eq!(w3.kind_of_employer, KindOfEmployer::NoneApply);
    assert_eq!(w3.kind_of_employer.label(), "None apply");
    assert_eq!(w3.forms, 1);
    assert_eq!(w3.box1_wages, w2.box1_wages);
    assert_eq!(w3.box2_federal_income_tax, w2.box2_federal_income_tax);
    assert_eq!(w3.box3_social_security_wages, w2.box3_social_security_wages);
    assert_eq!(w3.box4_social_security_tax, w2.box4_social_security_tax);
    assert_eq!(w3.box5_medicare_wages, w2.box5_medicare_wages);
    assert_eq!(w3.box6_medicare_tax, w2.box6_medicare_tax);
    assert_eq!(w3.box16_state_wages, w2.box16_state_wages);
    assert_eq!(w3.box17_state_income_tax, w2.box17_state_income_tax);
}

#[test]
fn w3_adds_up_several_w2s() {
    let w2 = fixture_summary().w2();
    let w3 = W3::household(&[w2.clone(), w2.clone()]);
    assert_eq!(w3.forms, 2);
    assert_eq!(w3.box1_wages, Cents(2 * 6_007_800));
    assert_eq!(w3.box17_state_income_tax, Cents(2 * 182_018));
}

#[test]
fn year_tt_counts_only_worked_hours_over_forty_not_sick_hours() {
    // 40 h worked + 8 sick: no TT. 42 h worked + 8 sick: 2 h x $14.25.
    let mut runs: Vec<PayRun> = [("2026-05-01", 4000, 800), ("2026-05-08", 4200, 800)]
        .iter()
        .map(|(d, h, sick)| PayRun {
            id: (*d).into(),
            input: input(Date::parse(d).unwrap(), *h, 0, *sick),
            settings: settings(),
            result: PayResult::default(),
        })
        .collect();
    recompute_year(&mut runs, 2026).unwrap();
    let s = YearSummary::build(2026, &runs);
    assert_eq!(s.year_total.flsa_overtime_premium, Cents(2850));
    assert_eq!(s.w2().box12_tt_qualified_overtime, Cents(2850));
}
