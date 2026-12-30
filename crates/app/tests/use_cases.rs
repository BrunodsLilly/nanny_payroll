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
        ..Profile::default()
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
    let err = block_on(a.record(week("2028-01-07", 4000), None)).unwrap_err();
    assert_eq!(
        err,
        AppError::Domain(DomainError::NoTaxTable { year: 2028 })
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

#[test]
fn statement_has_the_run_profile_and_year_to_date() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let first = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    let second = block_on(a.record(week("2026-01-16", 3000), None)).unwrap();

    let st = block_on(a.statement(&second.id)).unwrap();
    assert_eq!(st.run, second);
    assert_eq!(st.profile, profile());
    assert_eq!(st.ytd.pay_runs, 2);
    assert_eq!(st.ytd.gross, first.result.gross + second.result.gross);
    assert_eq!(block_on(a.statement(&first.id)).unwrap().ytd.pay_runs, 1);

    assert_eq!(
        block_on(a.statement("run-9999")).unwrap_err(),
        AppError::NotFound("run-9999".into())
    );
}

#[test]
fn year_report_has_every_statement_in_pay_date_order() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    let late = block_on(a.record(week("2026-04-10", 4000), None)).unwrap();
    let early = block_on(a.record(week("2026-01-09", 3000), None)).unwrap();

    let rep = block_on(a.year_report(2026)).unwrap();
    assert_eq!(rep.year(), 2026);
    assert_eq!(rep.summary, block_on(a.year_summary(2026)).unwrap());
    let ids: Vec<&str> = rep.statements.iter().map(|s| s.run.id.as_str()).collect();
    assert_eq!(ids, [early.id.as_str(), late.id.as_str()]);
    assert_eq!(rep.statements[0].ytd.pay_runs, 1);
    assert_eq!(rep.statements[1].ytd.pay_runs, 2);
    assert_eq!(rep.statements[1].ytd.gross, rep.summary.year_total.gross);
    assert!(rep.statements.iter().all(|s| s.profile == profile()));
    assert_eq!(rep.runs(), vec![early, late]);
}

#[test]
fn year_report_of_an_empty_year() {
    let a = app();
    block_on(a.save_profile(&profile())).unwrap();
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    let rep = block_on(a.year_report(2025)).unwrap();
    assert_eq!(rep.year(), 2025);
    assert!(rep.statements.is_empty());
    assert_eq!(rep.summary.year_total.pay_runs, 0);
}

// --- Archive calls -------------------------------------------------------------------------

use nanny_app::{Archive, ArchiveError, Backup, Statement, YearReport};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Records each call as a short line; fails every call when `fail` is set.
#[derive(Clone, Default)]
struct Recording {
    calls: Rc<RefCell<Vec<String>>>,
    fail: Rc<Cell<bool>>,
}

impl Recording {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.borrow_mut())
    }

    fn done(&self, call: String) -> Result<(), ArchiveError> {
        self.calls.borrow_mut().push(call);
        if self.fail.get() {
            Err(ArchiveError("offline".into()))
        } else {
            Ok(())
        }
    }
}

impl Archive for Recording {
    async fn save_backup(&self, b: &Backup) -> Result<(), ArchiveError> {
        self.done(format!("backup {} runs", b.runs.len()))
    }

    async fn save_statement(&self, st: &Statement) -> Result<(), ArchiveError> {
        self.done(format!("statement {} ytd {}", st.run.id, st.ytd.pay_runs))
    }

    async fn remove_statement(&self, id: &str) -> Result<(), ArchiveError> {
        self.done(format!("remove {id}"))
    }

    async fn save_year(&self, report: &YearReport) -> Result<(), ArchiveError> {
        let ids: Vec<&str> = report
            .statements
            .iter()
            .map(|st| st.run.id.as_str())
            .collect();
        self.done(format!("year {} {}", report.summary.year, ids.join(",")))
    }
}

type Archived = Payroll<MemoryStore, MemoryStore, FixedClock, SequentialIds, Recording>;

fn archived() -> (Archived, Recording) {
    let rec = Recording::default();
    (app().with_archive(rec.clone()), rec)
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn settings_save_refreshes_the_whole_archive() {
    let (a, rec) = archived();
    block_on(a.save_profile(&profile())).unwrap();
    assert_eq!(rec.take(), s(&[]), "nothing to back up yet");
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    rec.take();
    block_on(a.save_profile(&profile())).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0001 ytd 1",
            "year 2026 run-0001",
            "backup 1 runs"
        ])
    );
}

#[test]
fn record_edit_and_delete_archive_the_year() {
    let (a, rec) = archived();
    block_on(a.save_profile(&profile())).unwrap();
    rec.take();

    // Record: every statement of the year in pay-date order, the year, then the backup.
    block_on(a.record(week("2026-01-16", 4000), None)).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0001 ytd 1",
            "year 2026 run-0001",
            "backup 1 runs"
        ])
    );
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0002 ytd 1",
            "statement run-0001 ytd 2",
            "year 2026 run-0002,run-0001",
            "backup 2 runs"
        ])
    );

    // Edit within the year.
    block_on(a.record(week("2026-01-16", 3000), Some("run-0001".into()))).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0002 ytd 1",
            "statement run-0001 ytd 2",
            "year 2026 run-0002,run-0001",
            "backup 2 runs"
        ])
    );

    // Delete: the statement goes, the rest of its year is written again.
    block_on(a.delete("run-0002")).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "remove run-0002",
            "statement run-0001 ytd 1",
            "year 2026 run-0001",
            "backup 1 runs"
        ])
    );
}

#[test]
fn imports_archive_everything_and_drop_stale_statements() {
    let (a, rec) = archived();
    block_on(a.save_profile(&profile())).unwrap();
    block_on(a.record(week("2026-02-06", 4000), None)).unwrap();
    rec.take();

    block_on(a.import_csv("pay_date,hours\n2026-01-09,40\n")).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0002 ytd 1",
            "statement run-0001 ytd 2",
            "year 2026 run-0002,run-0001",
            "backup 2 runs"
        ])
    );

    // A backup holding only one other run replaces both: their statements are removed.
    let other = {
        let (b, _) = archived();
        block_on(b.save_profile(&profile())).unwrap();
        block_on(b.import_csv("pay_date,hours\n2026-03-06,40\n")).unwrap();
        block_on(b.sync_archive()).unwrap();
        // Ids restart in the other app; rename so the stale check is meaningful.
        block_on(b.export())
            .unwrap()
            .to_json()
            .replace("run-0001", "run-0099")
    };
    block_on(a.import_backup(&other)).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "remove run-0001",
            "remove run-0002",
            "statement run-0099 ytd 1",
            "year 2026 run-0099",
            "backup 1 runs"
        ])
    );
}

#[test]
fn sync_archive_writes_every_year() {
    let (a, rec) = archived();
    block_on(a.save_profile(&profile())).unwrap();
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    rec.take();
    block_on(a.sync_archive()).unwrap();
    assert_eq!(
        rec.take(),
        s(&[
            "statement run-0001 ytd 1",
            "year 2026 run-0001",
            "backup 1 runs"
        ])
    );
}

#[test]
fn an_app_with_no_pay_weeks_leaves_the_archived_backup_alone() {
    let (a, rec) = archived();
    block_on(a.sync_archive()).unwrap();
    block_on(a.save_profile(&profile())).unwrap();
    assert_eq!(rec.take(), s(&[]), "an empty browser must not replace it");
    // Deleting the last week is the owner's own doing, so that is written.
    let r = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    rec.take();
    block_on(a.delete(&r.id)).unwrap();
    assert!(rec.take().contains(&"backup 0 runs".to_string()));
}

#[test]
fn a_failing_archive_never_fails_payroll() {
    let (a, rec) = archived();
    rec.fail.set(true);
    block_on(a.save_profile(&profile())).unwrap();
    let r = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    block_on(a.record(week("2026-01-09", 3000), Some(r.id.clone()))).unwrap();
    block_on(a.import_csv("pay_date,hours\n2026-01-16,40\n")).unwrap();
    let json = block_on(a.export()).unwrap().to_json();
    block_on(a.import_backup(&json)).unwrap();
    block_on(a.delete(&r.id)).unwrap();
    block_on(a.sync_archive()).unwrap();
    assert_eq!(block_on(a.history()).unwrap().len(), 1);
    // It was still asked every time.
    assert!(!rec.take().is_empty());
}
