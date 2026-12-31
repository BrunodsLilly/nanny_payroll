//! The two cloud spaces, driven by the real use cases: the owner's whole archive and the
//! employee's own view, each sealed under its own key before it reaches the (memory) store.

use nanny_app::{Payroll, Profile};
use nanny_archive_files::{
    EncryptingBlobs, FilesArchive, NannyArchive, NannyIndex, NannyYears, SEALED, open_file,
};
use nanny_blob_memory::MemoryBlobs;
use nanny_crypto::{Key, Random};
use nanny_domain::{Cents, Date, Hours, PaySettings, WeekInput};
use nanny_render::HtmlRenderer;
use nanny_render_pdf::PdfRenderer;
use nanny_store_memory::{FixedClock, MemoryStore, SequentialIds};
use pollster::block_on;
use std::cell::Cell;
use std::rc::Rc;

/// Deterministic, shared nonces for tests.
#[derive(Clone, Default)]
struct Seq(Rc<Cell<u8>>);

impl Random for Seq {
    fn fill(&self, buf: &mut [u8]) {
        for b in buf {
            let n = self.0.get().wrapping_add(37);
            self.0.set(n);
            *b = n;
        }
    }
}

type Owner = FilesArchive<EncryptingBlobs<MemoryBlobs, Seq>, HtmlRenderer, PdfRenderer>;
type Hers = NannyArchive<EncryptingBlobs<MemoryBlobs, Seq>, PdfRenderer>;
type App = Payroll<MemoryStore, MemoryStore, FixedClock, SequentialIds, (Owner, Hers)>;

struct World {
    app: App,
    owner_store: MemoryBlobs,
    her_store: MemoryBlobs,
    owner: EncryptingBlobs<MemoryBlobs, Seq>,
    her: EncryptingBlobs<MemoryBlobs, Seq>,
}

fn key(seed: u8) -> Key {
    Key::from_bytes(&[seed; 32]).unwrap()
}

fn world() -> World {
    let store = MemoryStore::default();
    let owner_store = MemoryBlobs::default();
    let her_store = MemoryBlobs::default();
    let rng = Seq::default();
    let owner = EncryptingBlobs::new(owner_store.clone(), key(1), rng.clone());
    let her = EncryptingBlobs::new(her_store.clone(), key(2), rng);
    let app = Payroll::new(
        store.clone(),
        store,
        FixedClock(Date::new(2026, 12, 18).unwrap()),
        SequentialIds::default(),
    )
    .with_archive((
        FilesArchive::new(owner.clone(), HtmlRenderer, PdfRenderer::new()),
        NannyArchive::new(her.clone(), PdfRenderer::new()),
    ));
    block_on(app.save_profile(&Profile {
        employee_name: "Test Employee".into(),
        employer_name: "Test Household".into(),
        pay: PaySettings {
            hourly_rate: Cents(2500),
            ..PaySettings::default()
        },
        ..Profile::default()
    }))
    .unwrap();
    owner_store.take_log();
    her_store.take_log();
    World {
        app,
        owner_store,
        her_store,
        owner,
        her,
    }
}

fn week(date: &str, hours: u32, note: &str) -> WeekInput {
    WeekInput {
        pay_date: Date::parse(date).unwrap(),
        hours: Hours(hours),
        note: note.into(),
        ..WeekInput::default()
    }
}

fn ids(e: &EncryptingBlobs<MemoryBlobs, Seq>, keys: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = keys.iter().map(|k| e.id_of(k)).collect();
    v.sort();
    v
}

fn read(store: &MemoryBlobs, key: &Key, logical: &str) -> (String, Vec<u8>) {
    let id = nanny_crypto::object_id(key, logical);
    let blob = store.get(&id).unwrap_or_else(|| panic!("no {logical}"));
    let (header, body) = open_file(key, logical, &blob.bytes).unwrap();
    (header.name, body)
}

#[test]
fn each_space_holds_only_sealed_files_under_opaque_ids() {
    let w = world();
    let run = block_on(w.app.record(week("2026-01-09", 4000, "private note"), None)).unwrap();

    let owner_keys = [
        "backup",
        "statement/run-0001",
        "statement-pdf/run-0001",
        "year/2026/summary",
        "year/2026/summary-pdf",
        "year/2026/csv",
    ];
    assert_eq!(w.owner_store.take_changes().0, ids(&w.owner, &owner_keys));
    let her_keys = ["years", "index/2026", "mine/run-0001"];
    assert_eq!(w.her_store.take_changes().0, ids(&w.her, &her_keys));

    for store in [&w.owner_store, &w.her_store] {
        for id in store.keys() {
            assert_eq!(id.len(), 32);
            assert!(
                id.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
            let blob = store.get(&id).unwrap();
            assert_eq!(blob.name, id, "the store never sees a real name");
            assert_eq!(blob.mime, SEALED);
            assert!(blob.bytes.starts_with(b"NPE1"));
            let window = |needle: &[u8]| blob.bytes.windows(needle.len()).any(|x| x == needle);
            for plain in [
                &b"Test Employee"[..],
                b"Test Household",
                b"2026-01-09",
                b"run-0001",
            ] {
                assert!(!window(plain), "plaintext leaked into {id}");
            }
        }
    }

    // The owner's backup opens under the owner key and restores the run.
    let (name, backup) = read(&w.owner_store, &key(1), "backup");
    assert_eq!(name, "nanny-payroll-backup.json");
    assert!(String::from_utf8(backup).unwrap().contains("private note"));

    // Her files open under her key only.
    let id = w.her.id_of("index/2026");
    let sealed = w.her_store.get(&id).unwrap().bytes;
    assert!(open_file(&key(1), "index/2026", &sealed).is_err());
    let (_, years) = read(&w.her_store, &key(2), "years");
    assert_eq!(
        serde_json::from_slice::<NannyYears>(&years).unwrap().years,
        vec![2026]
    );
    let (name, index) = read(&w.her_store, &key(2), "index/2026");
    assert_eq!(name, "2026/index.json");
    let index: NannyIndex = serde_json::from_slice(&index).unwrap();
    assert_eq!(index.statements.len(), 1);
    let e = &index.statements[0];
    assert_eq!(e.file, "mine/run-0001");
    assert_eq!(e.net, run.result.net);
    assert_eq!(e.hours, Hours(4000));
    assert_eq!(e.period_start, Date::parse("2026-01-03").unwrap());
    assert_eq!(index.net, run.result.net);
    assert!(index.sick_balance > 0);
    let text = serde_json::to_string(&index).unwrap();
    assert!(!text.contains("private note"));

    let (name, pdf) = read(&w.her_store, &key(2), "mine/run-0001");
    assert_eq!(name, "2026/Pay statement 2026-01-09.pdf");
    assert!(pdf.starts_with(b"%PDF"));
}

/// docs/designs/2026-12-31-bonus-line.md, "Done when" 6 and 8: the index carries the bonus, and
/// one written before it existed reads as none.
#[test]
fn the_index_carries_the_bonus_and_an_older_one_has_none() {
    let w = world();
    let mut input = week("2026-01-09", 4000, "");
    input.bonus = Cents(50_000);
    block_on(w.app.record(input, None)).unwrap();
    let (_, index) = read(&w.her_store, &key(2), "index/2026");
    let mut json: serde_json::Value = serde_json::from_slice(&index).unwrap();
    let bonus = |json: &serde_json::Value| {
        let index: NannyIndex = serde_json::from_value(json.clone()).unwrap();
        let e = &index.statements[0];
        assert_eq!(e.hours, Hours(4000), "a bonus is not hours");
        e.detail.as_ref().unwrap().bonus_pay
    };
    assert_eq!(bonus(&json), Cents(50_000));
    let detail = json["statements"][0]["detail"].as_object_mut().unwrap();
    assert!(detail.remove("bonus_pay").is_some());
    assert_eq!(bonus(&json), Cents::ZERO);
}

#[test]
fn unchanged_files_are_not_sealed_again() {
    let w = world();
    block_on(w.app.record(week("2026-01-09", 4000, ""), None)).unwrap();
    w.owner_store.take_log();
    w.her_store.take_log();

    // A later week changes the year files and adds a statement; the first statement (its YTD
    // stops at its own date) and the list of years stay as they were.
    block_on(w.app.record(week("2026-01-16", 2000, ""), None)).unwrap();
    assert_eq!(
        w.her_store.take_changes().0,
        ids(&w.her, &["index/2026", "mine/run-0002"])
    );
    let owner = w.owner_store.take_changes().0;
    assert!(owner.contains(&w.owner.id_of("statement-pdf/run-0002")));
    assert!(!owner.contains(&w.owner.id_of("statement-pdf/run-0001")));

    // After forgetting, the next sync writes everything again.
    w.her.forget();
    block_on(w.app.sync_archive()).unwrap();
    assert_eq!(
        w.her_store.take_changes().0,
        ids(
            &w.her,
            &["years", "index/2026", "mine/run-0001", "mine/run-0002"]
        )
    );
}

#[test]
fn deleting_a_run_removes_her_copy() {
    let w = world();
    let run = block_on(w.app.record(week("2026-01-09", 4000, ""), None)).unwrap();
    w.her_store.take_log();
    block_on(w.app.delete(&run.id)).unwrap();
    let (_, removed) = w.her_store.take_changes();
    assert_eq!(removed, ids(&w.her, &["mine/run-0001"]));
    let (_, index) = read(&w.her_store, &key(2), "index/2026");
    let index: NannyIndex = serde_json::from_slice(&index).unwrap();
    assert!(index.statements.is_empty());
}

#[test]
fn a_failing_space_fails_neither_payroll_nor_the_other_space() {
    let w = world();
    let before = (w.her_store.keys(), w.her.written_count());
    w.her_store.set_failing(true);
    block_on(w.app.record(week("2026-01-09", 4000, ""), None)).unwrap();
    assert_eq!(w.owner_store.keys().len(), 6);
    // Nothing new reached her space or was remembered as written, so the next sync retries it.
    assert_eq!((w.her_store.keys(), w.her.written_count()), before);
    w.her_store.set_failing(false);
    block_on(w.app.sync_archive()).unwrap();
    assert_eq!(w.her_store.keys().len(), 3);
}
