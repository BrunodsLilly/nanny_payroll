//! `FilesArchive` driven by the real use cases, over the in-memory blob store.

use nanny_app::{BlobError, BlobStore, Payroll, Profile, csv};
use nanny_archive_files::FilesArchive;
use nanny_blob_memory::{MemoryBlobs, Write};
use nanny_document::{DocumentRenderer, Rendered};
use nanny_domain::{Cents, Date, Hours, PaySettings, WeekInput};
use nanny_render::HtmlRenderer;
use nanny_render_pdf::PdfRenderer;
use nanny_store_memory::{FixedClock, MemoryStore, SequentialIds};
use pollster::block_on;
use std::cell::Cell;
use std::rc::Rc;

type App = Payroll<
    MemoryStore,
    MemoryStore,
    FixedClock,
    SequentialIds,
    FilesArchive<MemoryBlobs, HtmlRenderer, PdfRenderer>,
>;

fn app() -> (App, MemoryBlobs) {
    let store = MemoryStore::default();
    let blobs = MemoryBlobs::default();
    let a = Payroll::new(
        store.clone(),
        store,
        FixedClock(Date::new(2026, 12, 18).unwrap()),
        SequentialIds::default(),
    )
    .with_archive(FilesArchive::new(
        blobs.clone(),
        HtmlRenderer,
        PdfRenderer::new(),
    ));
    block_on(a.save_profile(&Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: PaySettings {
            hourly_rate: Cents(2500),
            ..PaySettings::default()
        },
        ..Profile::default()
    }))
    .unwrap();
    blobs.take_log();
    (a, blobs)
}

fn week(date: &str, hours: u32) -> WeekInput {
    WeekInput {
        pay_date: Date::parse(date).unwrap(),
        hours: Hours(hours),
        ..WeekInput::default()
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn recording_a_run_writes_the_six_files() {
    let (a, blobs) = app();
    let run = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    assert_eq!(
        blobs.take_changes(),
        (
            s(&[
                "backup",
                "statement-pdf/run-0001",
                "statement/run-0001",
                "year/2026/csv",
                "year/2026/summary",
                "year/2026/summary-pdf"
            ]),
            vec![]
        )
    );

    let st = blobs.get("statement/run-0001").unwrap();
    assert_eq!(st.name, "2026/Pay statements/2026-01-09 run-0001.html");
    assert_eq!(st.mime, "text/html");
    let html = st.text();
    assert!(html.starts_with("<!DOCTYPE html>"));
    assert!(html.contains("<title>Pay statement 2026-01-09</title>"));
    assert!(html.contains("Test Employee") && html.contains("Test Household"));
    assert!(html.contains(&run.result.net.to_string()));
    assert!(html.contains("<style>"));
    // Self-contained: no scripts, no buttons, nothing fetched from elsewhere.
    for bad in ["<script", "<button", "<link", "src=", "href=", "http"] {
        assert!(!html.contains(bad), "statement contains {bad}");
    }

    let pdf = blobs.get("statement-pdf/run-0001").unwrap();
    assert_eq!(
        (pdf.name.as_str(), pdf.mime.as_str()),
        (
            "2026/Pay statements/2026-01-09 run-0001.pdf",
            "application/pdf"
        )
    );
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    assert_eq!(
        pdf.bytes,
        PdfRenderer::new()
            .render(&nanny_document::statement(
                &block_on(a.statement(&run.id)).unwrap()
            ))
            .bytes,
        "the statement PDF is the PDF renderer's"
    );

    let year_pdf = blobs.get("year/2026/summary-pdf").unwrap();
    assert_eq!(
        (year_pdf.name.as_str(), year_pdf.mime.as_str()),
        ("2026/Year summary 2026.pdf", "application/pdf")
    );
    assert_eq!(
        year_pdf.bytes,
        PdfRenderer::new()
            .render(&nanny_document::year(
                &block_on(a.year_report(2026)).unwrap()
            ))
            .bytes,
        "the year summary PDF is the PDF renderer's"
    );

    let year = blobs.get("year/2026/summary").unwrap();
    assert_eq!(year.name, "2026/Year summary 2026.html");
    assert!(year.text().contains("2026 summary") && year.text().contains("W-2 figures"));
    assert!(!year.text().contains("href="));

    let csv_blob = blobs.get("year/2026/csv").unwrap();
    assert_eq!(
        (csv_blob.name.as_str(), csv_blob.mime.as_str()),
        ("2026/Pay runs 2026.csv", "text/csv")
    );
    let rows = csv::parse(csv_blob.text()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].input, run.input);
    assert_eq!(rows[0].hourly_rate, Some(Cents(2500)));
    assert!(
        csv_blob.text().contains(",1000.00,"),
        "gross as a plain decimal"
    );

    let backup = blobs.get("backup").unwrap();
    assert_eq!(
        (backup.name.as_str(), backup.mime.as_str()),
        ("nanny-payroll-backup.json", "application/json")
    );
    let b = nanny_app::Backup::from_json(backup.text()).unwrap();
    assert_eq!(b.runs, vec![run]);
}

#[test]
fn an_edit_rewrites_only_the_statements_that_moved() {
    let (a, blobs) = app();
    let mut ids = Vec::new();
    for d in 1..=8 {
        let date = format!("2026-03-{:02}", d);
        ids.push(block_on(a.record(week(&date, 4000), None)).unwrap().id);
    }
    // Week 8 is past the $7,000 FUTA and UI wage base.
    assert_eq!(block_on(a.get(&ids[7])).unwrap().result.futa, Cents::ZERO);
    blobs.take_log();

    // Halve week 5. Weeks 1 to 4 are untouched; 5 changes; 6 and 7 have new year-to-date
    // figures; 8 moves back under the wage base.
    block_on(a.record(week("2026-03-05", 2000), Some(ids[4].clone()))).unwrap();
    assert!(block_on(a.get(&ids[7])).unwrap().result.futa > Cents::ZERO);
    let log = blobs.take_log();
    let written: Vec<&str> = log
        .iter()
        .filter_map(|w| match w {
            Write::Put { key, .. } => Some(key.as_str()),
            Write::Remove { .. } => None,
        })
        .collect();
    assert_eq!(
        written.len(),
        8 * 2 + 4,
        "every statement offered (HTML and PDF), then year (HTML and PDF), csv, backup"
    );
    let changed: Vec<String> = log
        .into_iter()
        .filter_map(|w| match w {
            Write::Put { key, changed: true } => Some(key),
            _ => None,
        })
        .collect();
    assert_eq!(
        changed,
        s(&[
            "statement/run-0005",
            "statement-pdf/run-0005",
            "statement/run-0006",
            "statement-pdf/run-0006",
            "statement/run-0007",
            "statement-pdf/run-0007",
            "statement/run-0008",
            "statement-pdf/run-0008",
            "year/2026/summary",
            "year/2026/summary-pdf",
            "year/2026/csv",
            "backup"
        ])
    );
}

#[test]
fn deleting_a_run_removes_its_statement_and_its_pdf() {
    let (a, blobs) = app();
    for d in ["2026-01-09", "2026-01-16", "2026-01-23"] {
        block_on(a.record(week(d, 4000), None)).unwrap();
    }
    blobs.take_log();
    block_on(a.delete("run-0002")).unwrap();
    assert_eq!(
        blobs.take_changes(),
        (
            s(&[
                "backup",
                "statement-pdf/run-0003",
                "statement/run-0003",
                "year/2026/csv",
                "year/2026/summary",
                "year/2026/summary-pdf"
            ]),
            s(&["statement-pdf/run-0002", "statement/run-0002"])
        )
    );
    assert!(blobs.get("statement/run-0002").is_none());
    assert!(blobs.get("statement-pdf/run-0002").is_none());
    assert_eq!(
        blobs.keys(),
        s(&[
            "backup",
            "statement-pdf/run-0001",
            "statement-pdf/run-0003",
            "statement/run-0001",
            "statement/run-0003",
            "year/2026/csv",
            "year/2026/summary",
            "year/2026/summary-pdf"
        ])
    );
}

#[test]
fn a_new_pay_date_keeps_the_key_and_renames_the_file() {
    let (a, blobs) = app();
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    block_on(a.record(week("2026-01-10", 4000), Some("run-0001".into()))).unwrap();
    assert_eq!(
        blobs.get("statement/run-0001").unwrap().name,
        "2026/Pay statements/2026-01-10 run-0001.html"
    );
    assert_eq!(
        blobs.get("statement-pdf/run-0001").unwrap().name,
        "2026/Pay statements/2026-01-10 run-0001.pdf"
    );
    assert_eq!(blobs.keys().len(), 6);
}

#[test]
fn a_failing_blob_store_never_fails_payroll() {
    let (a, blobs) = app();
    blobs.set_failing(true);
    let run = block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    block_on(a.delete(&run.id)).unwrap();
    // Nothing: setting up, before the store started failing, had no pay weeks to back up.
    assert_eq!(blobs.keys(), s(&[]));
    blobs.set_failing(false);
    block_on(a.record(week("2026-01-16", 4000), None)).unwrap();
    assert_eq!(blobs.keys().len(), 6);
}

/// The self-contained statement and year files are byte for byte what `de38fe2` wrote, so the
/// move to the document model changes no file in anyone's Drive. Synthetic data only.
#[test]
fn statement_and_year_files_unchanged() {
    let (a, blobs) = app();
    block_on(a.record(week("2026-01-09", 4000), None)).unwrap();
    let mut w = week("2026-04-17", 4650);
    w.daily_overtime = Hours(150);
    w.sick_hours_used = Hours(400);
    w.amount_sent = Some(Cents(98_000));
    w.note = "Synthetic week & <test>".into();
    block_on(a.record(w, None)).unwrap();
    for (key, golden) in [
        (
            "statement/run-0001",
            include_str!("golden/statement_file.html"),
        ),
        (
            "statement/run-0002",
            include_str!("golden/statement_file_ytd.html"),
        ),
        ("year/2026/summary", include_str!("golden/year_file.html")),
    ] {
        let blob = blobs.get(key).unwrap();
        let got = blob.text();
        if let Ok(dir) = std::env::var("NANNY_BLESS_DIR") {
            let name = match key {
                "statement/run-0001" => "statement_file.html",
                "statement/run-0002" => "statement_file_ytd.html",
                _ => "year_file.html",
            };
            std::fs::write(format!("{dir}/{name}"), got).unwrap();
            continue;
        }
        assert_eq!(got, golden, "{key}");
    }
}

/// A blob store that can be switched off, like Drive before the owner connects.
#[derive(Clone, Default)]
struct Switch {
    blobs: MemoryBlobs,
    on: Rc<Cell<bool>>,
}

impl BlobStore for Switch {
    async fn put(&self, key: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), BlobError> {
        self.blobs.put(key, name, mime, bytes).await
    }
    async fn remove(&self, key: &str) -> Result<(), BlobError> {
        self.blobs.remove(key).await
    }
    fn is_active(&self) -> bool {
        self.on.get()
    }
}

/// Counts its renders.
#[derive(Clone, Default)]
struct Counting(Rc<Cell<usize>>);

impl DocumentRenderer for Counting {
    fn render(&self, _: &nanny_document::Document) -> Rendered {
        self.0.set(self.0.get() + 1);
        Rendered {
            bytes: b"x".to_vec(),
            mime: "text/plain",
            extension: "txt",
        }
    }
}

#[test]
fn an_inactive_store_renders_nothing_and_a_sync_after_writes_it_all() {
    let (store, renders) = (Switch::default(), Counting::default());
    let a = Payroll::new(
        MemoryStore::default(),
        MemoryStore::default(),
        FixedClock(Date::new(2026, 12, 18).unwrap()),
        SequentialIds::default(),
    )
    .with_archive(FilesArchive::new(
        store.clone(),
        renders.clone(),
        renders.clone(),
    ));
    block_on(a.save_profile(&Profile {
        pay: PaySettings {
            hourly_rate: Cents(2500),
            ..PaySettings::default()
        },
        ..Profile::default()
    }))
    .unwrap();
    for d in ["2026-01-09", "2026-01-16", "2026-01-23"] {
        block_on(a.record(week(d, 4000), None)).unwrap();
    }
    block_on(a.delete("run-0002")).unwrap();
    let json = block_on(a.export()).unwrap().to_json();
    block_on(a.import_backup(&json)).unwrap();
    assert_eq!(renders.0.get(), 0, "renders while inactive");
    assert!(store.blobs.take_log().is_empty(), "writes while inactive");

    // Turning it on, then syncing (what connecting Drive does), writes the whole archive.
    store.on.set(true);
    block_on(a.sync_archive()).unwrap();
    assert_eq!(
        renders.0.get(),
        2 * 2 + 2,
        "two statements and the year, twice each"
    );
    assert_eq!(
        store.blobs.keys(),
        s(&[
            "backup",
            "statement-pdf/run-0001",
            "statement-pdf/run-0003",
            "statement/run-0001",
            "statement/run-0003",
            "year/2026/csv",
            "year/2026/summary",
            "year/2026/summary-pdf"
        ])
    );
}
