//! "Done when" of `docs/designs/2026-12-31-bonus-line.md`: a bonus is wages taxed with the
//! week's pay, never hours or overtime. Made-up figures only.

use nanny_domain::{
    Cents, Date, Hours, PayResult, PayRun, PaySettings, TaxTable, WeekInput, YearSummary,
    YearToDate, calculate, recompute_year, validate,
};

const BONUS: Cents = Cents(100_000);

fn settings() -> PaySettings {
    PaySettings {
        hourly_rate: Cents(2500),
        sdi_bp: 140,
        withhold_federal: true,
        withhold_california: true,
        ca_allowances: 1,
        ca_ui_bp: 340,
    }
}

fn week(date: &str, hours: u32, bonus: Cents) -> WeekInput {
    WeekInput {
        pay_date: Date::parse(date).unwrap(),
        hours: Hours(hours),
        bonus,
        ..WeekInput::default()
    }
}

fn pay(input: &WeekInput, ytd: i64) -> PayResult {
    calculate(
        input,
        &settings(),
        YearToDate { gross: Cents(ytd) },
        &TaxTable::for_year(input.pay_date.year).unwrap(),
    )
}

fn runs(weeks: &[WeekInput]) -> Vec<PayRun> {
    let mut runs: Vec<PayRun> = weeks
        .iter()
        .enumerate()
        .map(|(i, w)| PayRun {
            id: format!("run-{i:02}"),
            input: w.clone(),
            settings: settings(),
            result: PayResult::default(),
        })
        .collect();
    recompute_year(&mut runs, 2027).unwrap();
    runs
}

/// 1. Each tax on the week's pay plus the bonus, as one weekly paycheck.
#[test]
fn a_bonus_is_taxed_with_the_weeks_pay() {
    let r = pay(&week("2027-01-08", 4000, BONUS), 0);
    assert_eq!(r.regular_pay, Cents(100_000));
    assert_eq!(r.bonus_pay, BONUS);
    assert_eq!(r.gross, Cents(200_000));
    assert_eq!(r.social_security, Cents(12_400));
    assert_eq!(r.medicare, Cents(2_900));
    assert_eq!(r.sdi, Cents(2_800));
    assert_eq!(r.federal_income_tax, Cents(26_480));
    assert_eq!(r.california_income_tax, Cents(11_175));
    assert_eq!(r.net, Cents(144_245));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// 2. The same hours, overtime, sick leave and code TT premium as without it.
#[test]
fn a_bonus_is_never_hours_or_overtime() {
    for (hours, daily, sick) in [(4000, 0, 0), (4650, 150, 400), (0, 0, 800)] {
        let with = |bonus| {
            let mut w = week("2027-01-08", hours, bonus);
            w.daily_overtime = Hours(daily);
            w.sick_hours_used = Hours(sick);
            pay(&w, 0)
        };
        let (plain, bonus) = (with(Cents::ZERO), with(BONUS));
        assert_eq!(bonus.gross, plain.gross + BONUS);
        assert_eq!(bonus.regular_hours, plain.regular_hours);
        assert_eq!(bonus.regular_pay, plain.regular_pay);
        assert_eq!(bonus.overtime_hours, plain.overtime_hours);
        assert_eq!(bonus.overtime_pay, plain.overtime_pay);
        assert_eq!(bonus.sick_hours, plain.sick_hours);
        assert_eq!(bonus.sick_pay, plain.sick_pay);
        assert_eq!(bonus.sick_hours_accrued, plain.sick_hours_accrued);
        assert_eq!(bonus.flsa_overtime_premium, plain.flsa_overtime_premium);
    }
}

/// 4. The $7,000 FUTA and UI bases count the bonus, in its week and in the weeks after.
#[test]
fn a_bonus_counts_toward_the_futa_and_ui_bases() {
    // $5,500 already paid: $1,500 of the base is left, more than the week's $1,000 of hours.
    let r = pay(&week("2027-02-12", 4000, BONUS), 550_000);
    assert_eq!(r.futa_wages, Cents(150_000));
    assert_eq!(r.ca_ui_wages, Cents(150_000));

    // $2,000 in week 1, then $1,000 a week: the base is used up by week 6, not week 7.
    let weeks: Vec<WeekInput> = (1..=7)
        .map(|d| {
            let bonus = if d == 1 { BONUS } else { Cents::ZERO };
            week(&format!("2027-02-{d:02}"), 4000, bonus)
        })
        .collect();
    let runs = runs(&weeks);
    assert_eq!(runs[0].result.futa_wages, Cents(200_000));
    assert_eq!(runs[5].result.futa_wages, Cents(100_000));
    assert_eq!(runs[6].result.futa_wages, Cents::ZERO);
    assert_eq!(runs[6].result.ca_ui_wages, Cents::ZERO);
}

/// 5. A bonus needs a week's pay beside it, and is never negative.
#[test]
fn a_bonus_alone_or_below_zero_is_refused() {
    let says = |w: &WeekInput| validate(w, &settings()).unwrap_err().to_string();
    let alone = "Enter the hours worked or sick hours used. A bonus is paid with a week's pay.";
    assert_eq!(says(&week("2027-01-08", 0, BONUS)), alone);
    // Nothing to pay is checked first.
    assert_eq!(says(&week("2027-01-08", 0, Cents(-1))), alone);
    assert_eq!(
        says(&week("2027-01-08", 0, Cents::ZERO)),
        "Enter the hours worked or sick hours used."
    );
    assert_eq!(
        says(&week("2027-01-08", 4000, Cents(-1))),
        "The bonus can't be less than zero."
    );
    assert!(validate(&week("2027-01-08", 4000, BONUS), &settings()).is_ok());
    let mut sick = week("2027-01-08", 0, BONUS);
    sick.sick_hours_used = Hours(800);
    assert!(validate(&sick, &settings()).is_ok());
}

/// 6. A run saved before bonuses existed loads with none.
#[test]
fn a_run_saved_without_the_bonus_fields_loads_with_zero() {
    let run = runs(&[week("2027-01-08", 4000, Cents::ZERO)]).remove(0);
    let mut json = serde_json::to_value(&run).unwrap();
    for (part, field) in [("input", "bonus"), ("result", "bonus_pay")] {
        let removed = json[part].as_object_mut().unwrap().remove(field);
        assert_eq!(removed, Some(0.into()), "{part}.{field} is saved");
    }
    let old: PayRun = serde_json::from_value(json).unwrap();
    assert_eq!(old.input.bonus, Cents::ZERO);
    assert_eq!(old.result.bonus_pay, Cents::ZERO);
    assert_eq!(old, run);
}

/// 9. W-2 boxes 1, 3, 5 and 16 include the bonus; box 12 TT does not change.
#[test]
fn the_w2_counts_the_bonus_as_wages_but_not_as_overtime() {
    let w2 = |bonus| {
        let weeks = [
            week("2027-01-08", 4500, bonus),
            week("2027-01-15", 4000, Cents::ZERO),
        ];
        YearSummary::build(2027, &runs(&weeks)).w2()
    };
    let (plain, bonus) = (w2(Cents::ZERO), w2(BONUS));
    // 45 h: $1,000.00 + 5 h at $37.50 = $1,187.50; then $1,000.00.
    assert_eq!(plain.box1_wages, Cents(218_750));
    for wages in [
        bonus.box1_wages,
        bonus.box3_social_security_wages,
        bonus.box5_medicare_wages,
        bonus.box16_state_wages,
    ] {
        assert_eq!(wages, Cents(318_750));
    }
    // 5 h at half of $25.00.
    assert_eq!(plain.box12_tt_qualified_overtime, Cents(6_250));
    assert_eq!(bonus.box12_tt_qualified_overtime, Cents(6_250));
}
