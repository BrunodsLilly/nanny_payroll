//! `SharedArchive` beside the owner's archive, driven by the real use cases: the folder the owner
//! shares holds only the employee's copies. All data is synthetic.

use nanny_app::{Clock, Payroll, Profile};
use nanny_archive_files::{FilesArchive, SHARED_FOLDER, SharedArchive};
use nanny_blob_memory::MemoryBlobs;
use nanny_document::{Document, DocumentRenderer, Rendered};
use nanny_domain::{
    Address, Cents, Date, EddAccount, Ein, Hours, PaySettings, SsnLast4, WeekInput,
};
use nanny_render::HtmlRenderer;
use nanny_store_memory::{MemoryStore, SequentialIds};
use pollster::block_on;
use std::cell::Cell;
use std::rc::Rc;

/// The document itself as the file's bytes, so a test can read every word that would print.
struct AsText;

impl DocumentRenderer for AsText {
    fn render(&self, doc: &Document) -> Rendered {
        Rendered {
            bytes: format!("{doc:?}").into_bytes(),
            mime: "application/pdf",
            extension: "pdf",
        }
    }
}

#[derive(Clone)]
struct Today(Rc<Cell<Date>>);

impl Clock for Today {
    fn today(&self) -> Date {
        self.0.get()
    }
}

type App = Payroll<
    MemoryStore,
    MemoryStore,
    Today,
    SequentialIds,
    (
        FilesArchive<MemoryBlobs, HtmlRenderer, AsText>,
        SharedArchive<MemoryBlobs, AsText, Today>,
    ),
>;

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

fn complete() -> Profile {
    Profile {
        employer_ein: Ein::parse("00-0000000"),
        employer_address: address(),
        employee_address: address(),
        employee_ssn_last4: SsnLast4::parse("0000"),
        employer_state_id: EddAccount::parse("00000000"),
        ..profile()
    }
}

fn address() -> Option<Address> {
    Address::new("1 Test Street", "Testville", "CA", "90000")
}

fn date(s: &str) -> Date {
    Date::parse(s).unwrap()
}

fn world() -> (App, MemoryBlobs, Today) {
    let store = MemoryStore::default();
    let blobs = MemoryBlobs::default();
    let today = Today(Rc::new(Cell::new(date("2026-12-18"))));
    let app = Payroll::new(
        store.clone(),
        store,
        today.clone(),
        SequentialIds::default(),
    )
    .with_archive((
        FilesArchive::new(blobs.clone(), HtmlRenderer, AsText),
        SharedArchive::new(blobs.clone(), AsText, today.clone()),
    ));
    block_on(app.save_profile(&profile())).unwrap();
    (app, blobs, today)
}

fn record(app: &App, day: &str) -> String {
    let week = WeekInput {
        pay_date: date(day),
        hours: Hours(4000),
        note: "private note".into(),
        amount_sent: Some(Cents(12345)),
        ..WeekInput::default()
    };
    block_on(app.record(week, None)).unwrap().id
}

fn all(blobs: &MemoryBlobs) -> Vec<(String, String)> {
    let files = blobs.keys().into_iter().filter_map(|k| blobs.get(&k));
    files.map(|b| (b.name.clone(), b.text().into())).collect()
}

/// Names and contents in the folder to share.
fn hers(blobs: &MemoryBlobs) -> Vec<(String, String)> {
    let mut v: Vec<_> = all(blobs)
        .into_iter()
        .filter(|(name, _)| name.starts_with(SHARED_FOLDER))
        .collect();
    v.sort();
    v
}

fn names(blobs: &MemoryBlobs) -> Vec<String> {
    hers(blobs).into_iter().map(|(n, _)| n).collect()
}

#[test]
fn her_folder_holds_only_her_copies() {
    let (app, blobs, _) = world();
    let id = record(&app, "2026-06-05");
    let files = hers(&blobs);
    assert_eq!(
        names(&blobs),
        ["/Pay statements and tax forms/2026/Pay statement 2026-06-05.pdf"]
    );
    assert!(files[0].1.contains("Test Employee"));
    assert!(!files[0].1.contains("private note"), "no owner's note");
    assert!(
        !files[0].1.contains("Recorded as sent"),
        "nor what was sent"
    );
    // The owner's own copy has it, and stays outside the shared folder.
    assert!(all(&blobs).iter().any(|(name, text)| {
        !name.starts_with('/') && text.contains("private note") && text.contains("Recorded as sent")
    }));
    block_on(app.delete(&id)).unwrap();
    assert!(names(&blobs).is_empty(), "a deleted week leaves her folder");
}

#[test]
fn her_w2_comes_when_the_year_is_over_and_the_form_is_complete() {
    let (app, blobs, today) = world();
    let id = record(&app, "2026-06-05");
    let w2 = "/Pay statements and tax forms/2026/W-2 2026.pdf".to_string();

    block_on(app.save_profile(&complete())).unwrap();
    assert!(!names(&blobs).contains(&w2), "not before the year is over");

    today.0.set(date("2027-01-02"));
    block_on(app.save_profile(&profile())).unwrap();
    assert!(!names(&blobs).contains(&w2), "not with fields missing");

    block_on(app.save_profile(&complete())).unwrap();
    assert!(names(&blobs).contains(&w2));

    block_on(app.delete(&id)).unwrap();
    assert!(names(&blobs).is_empty(), "no pay, no W-2");
}
