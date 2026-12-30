//! Step 3 of `docs/designs/2026-12-19-tax-forms.md`: the `tax_forms(year)` use case lists
//! exactly the missing identity fields, carries the W-2 and household W-3, zeroes code TT for a
//! live-in employee, and the backup round-trips the new fields while old backups still import.
//! Fake identity values only.

use nanny_app::{MissingField, Payroll, Profile, TaxForms};
use nanny_domain::{
    Address, Cents, Date, EddAccount, Ein, Hours, KindOfPayer, PaySettings, SsnLast4, W3,
    WeekInput, YearSummary,
};
use nanny_store_memory::{FixedClock, MemoryStore, SequentialIds};
use pollster::block_on;

fn app() -> Payroll<MemoryStore, MemoryStore, FixedClock, SequentialIds> {
    let store = MemoryStore::default();
    Payroll::new(
        store.clone(),
        store,
        FixedClock(Date::new(2026, 12, 19).unwrap()),
        SequentialIds::default(),
    )
}

fn pay() -> PaySettings {
    PaySettings {
        hourly_rate: Cents(2850),
        ..PaySettings::default()
    }
}

/// Only the pay settings: every identity field unset.
fn bare() -> Profile {
    Profile {
        pay: pay(),
        ..Profile::default()
    }
}

fn address() -> Address {
    Address::new("1 Test Street", "Testville", "CA", "90000").unwrap()
}

/// Every identity field set, to fake values.
fn full() -> Profile {
    Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: pay(),
        employer_ein: Ein::parse("00-0000000"),
        employer_address: Some(address()),
        employee_address: Some(address()),
        employee_ssn_last4: SsnLast4::parse("0000"),
        employer_state_id: EddAccount::parse("00000000"),
        employee_lives_in: false,
        usual_start: None,
    }
}

fn week(date: &str, hours: u32) -> WeekInput {
    WeekInput {
        pay_date: Date::parse(date).unwrap(),
        hours: Hours(hours),
        ..WeekInput::default()
    }
}

/// Three weeks, one with 5 h over 40 (TT $71.25 at $28.50).
fn record_weeks(a: &Payroll<MemoryStore, MemoryStore, FixedClock, SequentialIds>) {
    for (d, h) in [
        ("2026-03-06", 4500),
        ("2026-03-13", 4000),
        ("2026-03-20", 3200),
    ] {
        block_on(a.record(week(d, h), None)).unwrap();
    }
}

#[test]
fn missing_fields_have_labels() {
    use MissingField::*;
    let labels: Vec<&str> = [
        EmployerName,
        EmployerEin,
        EmployerAddress,
        EmployerStateId,
        EmployeeName,
        EmployeeAddress,
        EmployeeSsnLast4,
    ]
    .iter()
    .map(MissingField::label)
    .collect();
    assert_eq!(
        labels,
        vec![
            "Employer name",
            "Employer EIN",
            "Employer address",
            "EDD employer account number",
            "Employee name",
            "Employee address",
            "Employee SSN last 4",
        ]
    );
}

#[test]
fn with_nothing_set_every_identity_field_is_missing_in_order() {
    let a = app();
    block_on(a.save_profile(&bare())).unwrap();
    record_weeks(&a);
    let forms = block_on(a.tax_forms(2026)).unwrap().expect("2026 has runs");
    use MissingField::*;
    assert_eq!(
        forms.missing,
        vec![
            EmployerName,
            EmployerEin,
            EmployerAddress,
            EmployerStateId,
            EmployeeName,
            EmployeeAddress,
            EmployeeSsnLast4,
        ]
    );
}

#[test]
fn exactly_the_unset_fields_are_missing() {
    let a = app();
    let p = Profile {
        employer_ein: None,
        employee_address: None,
        ..full()
    };
    block_on(a.save_profile(&p)).unwrap();
    record_weeks(&a);
    let forms = block_on(a.tax_forms(2026)).unwrap().unwrap();
    assert_eq!(
        forms.missing,
        vec![MissingField::EmployerEin, MissingField::EmployeeAddress]
    );
    // A name of only spaces counts as missing.
    let p = Profile {
        employee_name: "   ".into(),
        ..full()
    };
    block_on(a.save_profile(&p)).unwrap();
    let forms = block_on(a.tax_forms(2026)).unwrap().unwrap();
    assert_eq!(forms.missing, vec![MissingField::EmployeeName]);
}

#[test]
fn with_everything_set_nothing_is_missing_and_forms_match_the_year() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    record_weeks(&a);
    let forms = block_on(a.tax_forms(2026)).unwrap().unwrap();
    assert!(forms.missing.is_empty(), "{:?}", forms.missing);
    assert_eq!(forms.year, 2026);
    assert_eq!(forms.profile, full());
    let w2 = block_on(a.year_summary(2026)).unwrap().w2();
    assert_eq!(forms.w2, w2);
    assert_eq!(forms.w2.box12_tt_qualified_overtime, Cents(7125));
    assert_eq!(forms.w3, W3::household(std::slice::from_ref(&w2)));
    assert_eq!(forms.w3.kind_of_payer, KindOfPayer::Household);
}

#[test]
fn a_live_in_employee_gets_no_tt() {
    let a = app();
    let p = Profile {
        employee_lives_in: true,
        usual_start: None,
        ..full()
    };
    block_on(a.save_profile(&p)).unwrap();
    record_weeks(&a);
    let forms = block_on(a.tax_forms(2026)).unwrap().unwrap();
    assert_eq!(forms.w2.box12_tt_qualified_overtime, Cents::ZERO);
    let sum = block_on(a.year_summary(2026)).unwrap();
    assert_eq!(forms.w2, sum.w2().live_in());
    assert_eq!(forms.w2.box1_wages, sum.year_total.gross);
}

#[test]
fn a_year_with_no_runs_has_no_tax_forms() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    record_weeks(&a);
    assert_eq!(block_on(a.tax_forms(2025)).unwrap(), None);
    assert!(TaxForms::build(2027, &[], &full()).is_none());
}

#[test]
fn build_is_the_use_case_without_storage() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    record_weeks(&a);
    let runs = block_on(a.history()).unwrap();
    let built = TaxForms::build(2026, &runs, &full()).unwrap();
    assert_eq!(Some(built.clone()), block_on(a.tax_forms(2026)).unwrap());
    assert_eq!(
        built.w2,
        YearSummary::build(2026, &runs).w2(),
        "the W-2 comes from the year's totals"
    );
}

#[test]
fn backup_round_trips_the_identity_fields() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    record_weeks(&a);
    let json = block_on(a.export()).unwrap().to_json();
    let b = app();
    block_on(b.import_backup(&json)).unwrap();
    assert_eq!(block_on(b.profile()).unwrap(), full());
    let p = Profile {
        employee_lives_in: true,
        usual_start: None,
        ..full()
    };
    block_on(a.save_profile(&p)).unwrap();
    let json = block_on(a.export()).unwrap().to_json();
    block_on(b.import_backup(&json)).unwrap();
    assert!(block_on(b.profile()).unwrap().employee_lives_in);
}

#[test]
fn an_old_backup_without_the_new_fields_still_imports() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    record_weeks(&a);
    let json = block_on(a.export()).unwrap().to_json();
    // Strip everything this change adds, as a backup from before it would look.
    let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let profile = v["profile"].as_object_mut().unwrap();
    for k in [
        "employer_ein",
        "employer_address",
        "employee_address",
        "employee_ssn_last4",
        "employer_state_id",
        "employee_lives_in",
    ] {
        assert!(profile.remove(k).is_some(), "backup has no {k}");
    }
    for run in v["runs"].as_array_mut().unwrap() {
        let result = run["result"].as_object_mut().unwrap();
        assert!(result.remove("flsa_overtime_premium").is_some());
    }
    let old = serde_json::to_string(&v).unwrap();

    let b = app();
    let r = block_on(b.import_backup(&old)).unwrap();
    assert_eq!(r.pay_runs, 3);
    let p = block_on(b.profile()).unwrap();
    assert_eq!(p.employer_ein, None);
    assert_eq!(p.employer_address, None);
    assert_eq!(p.employee_address, None);
    assert_eq!(p.employee_ssn_last4, None);
    assert_eq!(p.employer_state_id, None);
    assert!(!p.employee_lives_in);
    // The import recomputes, so the premium is back.
    let forms = block_on(b.tax_forms(2026)).unwrap().unwrap();
    assert_eq!(forms.w2.box12_tt_qualified_overtime, Cents(7125));
}

#[test]
fn the_backup_never_holds_more_than_the_last_four() {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    let json = block_on(a.export()).unwrap().to_json();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["profile"]["employee_ssn_last4"], "0000");
    assert_eq!(v["profile"]["employer_ein"], "00-0000000");
}

/// The fixture year of `crates/domain/tests/fixtures/w2_2026.md`: 52 Fridays from 2026-01-02,
/// 40 h but for the listed weeks (date, hours, daily overtime, sick hours).
fn fixture_weeks() -> Vec<WeekInput> {
    let special = [
        ("2026-03-06", 4500, 0, 0),
        ("2026-03-20", 3200, 0, 800),
        ("2026-04-17", 3800, 200, 0),
        ("2026-06-12", 4400, 200, 0),
        ("2026-07-31", 4800, 0, 0),
        ("2026-09-11", 4200, 300, 0),
        ("2026-10-23", 2400, 0, 1600),
    ];
    let mut d = Date::new(2026, 1, 2).unwrap();
    let mut weeks = Vec::new();
    while d.year == 2026 {
        let ds = d.to_string();
        let (h, daily, sick) = special
            .iter()
            .find(|s| s.0 == ds)
            .map(|s| (s.1, s.2, s.3))
            .unwrap_or((4000, 0, 0));
        weeks.push(WeekInput {
            pay_date: d,
            hours: Hours(h),
            daily_overtime: Hours(daily),
            sick_hours_used: Hours(sick),
            ..WeekInput::default()
        });
        for _ in 0..7 {
            d = Date::new(d.year, d.month, d.day + 1)
                .or_else(|| Date::new(d.year, d.month + 1, 1))
                .or_else(|| Date::new(d.year + 1, 1, 1))
                .unwrap();
        }
    }
    weeks
}

#[test]
fn runs_stored_before_tt_existed_still_give_the_fixture_tt() {
    // Record the fixture year, then store its runs as the app stored them before this change:
    // the result has no `flsa_overtime_premium`, and nothing recomputes them.
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    for w in fixture_weeks() {
        block_on(a.record(w, None)).unwrap();
    }
    let mut v = serde_json::to_value(block_on(a.history()).unwrap()).unwrap();
    for run in v.as_array_mut().unwrap() {
        let result = run["result"].as_object_mut().unwrap();
        assert!(result.remove("flsa_overtime_premium").is_some());
    }
    let old: Vec<nanny_domain::PayRun> = serde_json::from_value(v).unwrap();
    assert_eq!(old.len(), 52);
    assert!(
        old.iter()
            .all(|r| r.result.flsa_overtime_premium == Cents::ZERO)
    );

    let store = MemoryStore::default();
    block_on(nanny_app::PayRunStore::put_many(&store, &old)).unwrap();
    block_on(nanny_app::SettingsStore::save(&store, &full())).unwrap();
    let b = Payroll::new(
        store.clone(),
        store,
        FixedClock(Date::new(2026, 12, 19).unwrap()),
        SequentialIds::default(),
    );
    let forms = block_on(b.tax_forms(2026)).unwrap().unwrap();
    assert_eq!(forms.w2.box1_wages, Cents(6_007_800));
    assert_eq!(forms.w2.box12_tt_qualified_overtime, Cents(27_075));
}

/// A backup of `full()` with one profile value replaced.
fn backup_with(key: &str, value: serde_json::Value) -> String {
    let a = app();
    block_on(a.save_profile(&full())).unwrap();
    let mut v: serde_json::Value =
        serde_json::from_str(&block_on(a.export()).unwrap().to_json()).unwrap();
    v["profile"][key] = value;
    serde_json::to_string(&v).unwrap()
}

#[test]
fn a_backup_with_a_bad_ein_is_refused_without_repeating_it() {
    let bad = ["98", "765432"].join("-");
    let err = block_on(app().import_backup(&backup_with("employer_ein", bad.clone().into())))
        .unwrap_err()
        .to_string();
    assert!(err.contains("not an EIN"), "{err}");
    assert!(!err.contains(&bad) && !err.contains("765432"), "{err}");
}

#[test]
fn a_backup_with_an_invalid_address_is_refused() {
    let bad = serde_json::json!({
        "street": "1 Test Street", "city": "Testville", "state": "California", "zip": "90000"
    });
    let err = block_on(app().import_backup(&backup_with("employee_address", bad)))
        .unwrap_err()
        .to_string();
    assert!(err.contains("not a valid address"), "{err}");
}
