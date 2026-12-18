use nanny_app::{AppError, Payroll, Profile};
use nanny_domain::{Cents, Date, DomainError, Hours, PaySettings, WeekInput};
use nanny_store_memory::{FixedClock, MemoryStore, SequentialIds};
use pollster::block_on;

fn app() -> Payroll<MemoryStore, MemoryStore, FixedClock, SequentialIds> {
    let store = MemoryStore::default();
    Payroll::new(
        store.clone(),
        store,
        FixedClock(Date::new(2026, 12, 18).unwrap()),
        SequentialIds::default(),
    )
}

fn profile() -> Profile {
    Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: PaySettings {
            hourly_rate: Cents(2500),
            ..PaySettings::default()
        },
    }
}

fn week(date: &str, hours: u32) -> WeekInput {
    WeekInput {
        pay_date: Date::parse(date).unwrap(),
        hours: Hours(hours),
        ..WeekInput::default()
    }
}

#[test]
fn record_needs_a_rate_then_works() {
    let a = app();
    let err = block_on(a.record(week("2026-01-09", 4000), None)).unwrap_err();
    assert_eq!(err, AppError::Domain(DomainError::NoHourlyRate));
    block_on(a.save_profile(&profile())).unwrap();
    let run = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    assert_eq!(run.result.gross, Cents(100_000));
    assert_eq!(block_on(a.history()).unwrap().len(), 1);
}

#[test]
fn refuses_years_without_tables() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let err = block_on(a.record(week("2027-01-08", 4000), None)).unwrap_err();
    assert_eq!(
        err,
        AppError::Domain(DomainError::NoTaxTable { year: 2027 })
    );
}

#[test]
fn edits_and_deletes_recompute_caps() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let mut ids = Vec::new();
    for d in 1..=8 {
        ids.push(
            block_on(a.record(week(&format!("2026-03-{:02}", d), 4000), None))
                .unwrap()
                .id,
        );
    }
    assert_eq!(block_on(a.get(&ids[7])).unwrap().result.futa, Cents::ZERO);
    // Halve the first week: the 8th week is now partly under the $7,000 FUTA base.
    block_on(a.record(week("2026-03-01", 2000), Some(ids[0].clone()))).unwrap();
    assert_eq!(
        block_on(a.get(&ids[7])).unwrap().result.futa_wages,
        Cents(50_000)
    );
    block_on(a.delete(&ids[1])).unwrap();
    assert_eq!(
        block_on(a.get(&ids[7])).unwrap().result.futa_wages,
        Cents(100_000)
    );
    let s = block_on(a.year_summary(2026)).unwrap();
    // 500 + 6 x 1,000 = $6,500 in all, under the base.
    assert_eq!(s.year_total.futa_wages, Cents(650_000));
    assert_eq!(s.year_total.pay_runs, 7);
}

#[test]
fn preview_matches_record() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let w = week("2026-05-01", 3750);
    let p = block_on(a.preview(&w, None)).unwrap();
    let r = block_on(a.record(w, None)).unwrap();
    assert_eq!(p, r.result);
    let p2 = block_on(a.preview(&r.input, Some(&r.id))).unwrap();
    assert_eq!(p2, r.result);
}

#[test]
fn backup_round_trip_and_csv_import() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let report = block_on(a.import_csv(
        "pay_date,hours,amount_sent\n2026-01-09,40,900\n2026-01-16,32,\n2025-12-26,40,\n",
    ))
    .unwrap_err();
    assert!(report.to_string().contains("2025"), "{report}");
    let report =
        block_on(a.import_csv("pay_date,hours,amount_sent\n2026-01-09,40,900\n2026-01-16,32,\n"))
            .unwrap();
    assert_eq!(report.pay_runs, 2);
    let json = block_on(a.export()).unwrap().to_json();

    let b = app();
    let r = block_on(b.import_backup(&json)).unwrap();
    assert_eq!(r.pay_runs, 2);
    assert_eq!(block_on(b.profile()).unwrap(), profile());
    assert_eq!(
        block_on(b.history()).unwrap(),
        block_on(a.history()).unwrap()
    );
    assert!(block_on(b.import_backup("{\"format\":\"other\"}")).is_err());
    assert!(
        block_on(b.import_backup("{\"format\":\"nanny-payroll-backup\",\"version\":9}"))
            .unwrap_err()
            .to_string()
            .contains("newer")
    );
}
