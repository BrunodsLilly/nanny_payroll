//! The Drive store against a fake Drive. All data is synthetic.

mod support;

use nanny_app::BlobStore;
use nanny_blob_gdrive::memory::{MemoryState, NoSleep};
use nanny_blob_gdrive::{Access, GDriveStore, Method, ROOT_NAME, Status};
use pollster::block_on;
use support::{FOLDER, FakeDrive, Logged, TOKEN};

type Store = GDriveStore<FakeDrive, MemoryState, NoSleep>;

const BACKUP: (&str, &str, &str) = ("backup", "nanny-payroll-backup.json", "application/json");
const STATEMENT: (&str, &str, &str) = (
    "statement/run-0001",
    "2026/Pay statements/2026-01-09 run-0001.html",
    "text/html",
);
const SUMMARY: (&str, &str, &str) = (
    "year/2026/summary",
    "2026/Year summary 2026.html",
    "text/html",
);
const CSV: (&str, &str, &str) = ("year/2026/csv", "2026/Pay runs 2026.csv", "text/csv");
const ALL: [(&str, &str, &str); 4] = [BACKUP, STATEMENT, SUMMARY, CSV];

struct World {
    drive: FakeDrive,
    state: MemoryState,
    sleep: NoSleep,
}

impl World {
    fn new() -> Self {
        World {
            drive: FakeDrive::default(),
            state: MemoryState::default(),
            sleep: NoSleep::default(),
        }
    }

    /// A store as after a page load: saved state, token set.
    fn open(&self) -> Store {
        let s = block_on(GDriveStore::open(
            self.drive.clone(),
            self.state.clone(),
            self.sleep.clone(),
        ));
        s.set_token(Some(TOKEN.to_string()));
        s
    }
}

fn content(key: &str, version: u32) -> Vec<u8> {
    format!("synthetic {key} v{version}").into_bytes()
}

fn put(s: &Store, (key, name, mime): (&str, &str, &str), version: u32) {
    block_on(s.put(key, name, mime, &content(key, version))).unwrap();
}

fn put_all(s: &Store, version: u32) {
    for f in ALL {
        put(s, f, version);
    }
}

fn tag(key: &str) -> String {
    format!("file:{key}")
}

fn uploads(log: &[Logged]) -> Vec<String> {
    log.iter()
        .filter(|r| r.is_upload())
        .map(|r| r.tag().unwrap())
        .collect()
}

/// Every live folder and file the app made, by tag, and no tag twice.
fn assert_no_duplicates(drive: &FakeDrive) {
    let tags: std::collections::BTreeSet<String> = drive
        .files()
        .iter()
        .filter_map(|f| f.tag().map(str::to_string))
        .collect();
    for t in tags {
        assert!(
            drive.live(&t).len() <= 1,
            "duplicate live {t}: {:?}",
            drive.files()
        );
    }
}

fn synced(w: &World) -> Store {
    let s = w.open();
    put_all(&s, 1);
    block_on(s.flush());
    assert_eq!(s.status().pending, 0);
    w.drive.take_log();
    s
}

#[test]
fn first_sync_creates_the_folders_and_all_four_files() {
    let w = World::new();
    let s = w.open();
    put_all(&s, 1);
    assert!(w.drive.take_log().is_empty(), "put does no network I/O");
    assert_eq!(s.status().pending, 4);
    assert_eq!(
        w.state.saved().unwrap().pending.len(),
        4,
        "pending set saved"
    );

    block_on(s.flush());

    let root = w.drive.one("root");
    assert_eq!(root.name, ROOT_NAME);
    assert_eq!(root.mime, FOLDER);
    assert!(root.parents.is_empty());
    let year = w.drive.one("folder:2026");
    assert_eq!((year.name.as_str(), year.mime.as_str()), ("2026", FOLDER));
    assert_eq!(year.parents, vec![root.id.clone()]);
    let statements = w.drive.one("folder:2026/Pay statements");
    assert_eq!(statements.name, "Pay statements");
    assert_eq!(statements.parents, vec![year.id.clone()]);

    let expect = [
        (BACKUP, "nanny-payroll-backup.json", &root.id),
        (STATEMENT, "2026-01-09 run-0001.html", &statements.id),
        (SUMMARY, "Year summary 2026.html", &year.id),
        (CSV, "Pay runs 2026.csv", &year.id),
    ];
    for ((key, _, mime), name, parent) in expect {
        let f = w.drive.one(&tag(key));
        assert_eq!(f.name, name);
        assert_eq!(f.mime, mime);
        assert_eq!(&f.parents, &vec![parent.clone()]);
        assert_eq!(f.content, content(key, 1));
        assert_eq!(f.app.len(), 1);
    }
    assert_eq!(w.drive.files().len(), 7);
    assert_eq!(
        s.status(),
        Status {
            connected: true,
            needs_reconnect: false,
            pending: 0,
            last_error: None
        }
    );
    let saved = w.state.saved().unwrap();
    assert_eq!(saved.root, Some(root.id));
    assert_eq!(saved.folders.len(), 2);
    assert_eq!(saved.files.len(), 4);
    assert!(saved.pending.is_empty());
    let json = serde_json::to_string(&saved).unwrap();
    assert!(!json.contains(TOKEN) && !json.contains("synthetic"));
}

#[test]
fn an_unchanged_file_is_not_uploaded_again() {
    let w = World::new();
    let s = synced(&w);

    put_all(&s, 1);
    assert_eq!(s.status().pending, 0);
    block_on(s.flush());
    assert!(w.drive.take_log().is_empty(), "nothing changed, no request");

    put(&s, STATEMENT, 1);
    put(&s, BACKUP, 2);
    put(&s, SUMMARY, 1);
    block_on(s.flush());
    let log = w.drive.take_log();
    assert_eq!(uploads(&log), vec![tag("backup")]);
    assert!(
        log.iter()
            .all(|r| r.tag().is_none_or(|t| t == tag("backup"))),
        "no request about other files: {log:?}"
    );
    assert_eq!(w.drive.one(&tag("backup")).content, content("backup", 2));
}

#[test]
fn a_401_midway_keeps_the_rest_pending_until_reconnect() {
    let w = World::new();
    let s = w.open();
    put_all(&s, 1);
    w.drive.fail(1, 401, |r| {
        r.is_upload() && r.tag().as_deref() == Some("file:year/2026/summary")
    });

    block_on(s.flush());
    let st = s.status();
    assert!(st.needs_reconnect);
    assert_eq!(st.pending, 2);
    assert!(st.last_error.is_some());
    let pending = w.state.saved().unwrap().pending;
    assert_eq!(
        pending.into_iter().collect::<Vec<_>>(),
        vec!["year/2026/csv".to_string(), "year/2026/summary".to_string()]
    );
    assert_eq!(w.drive.live(&tag("backup")).len(), 1);
    assert_eq!(w.drive.live(&tag("statement/run-0001")).len(), 1);
    w.drive.take_log();

    block_on(s.flush());
    assert!(w.drive.take_log().is_empty(), "no writes until reconnect");

    s.set_token(Some(TOKEN.to_string()));
    assert!(!s.status().needs_reconnect);
    block_on(s.flush());
    assert_eq!(
        uploads(&w.drive.take_log()),
        vec![tag("year/2026/summary"), tag("year/2026/csv")]
    );
    assert_eq!(s.status().pending, 0);
    assert_eq!(w.drive.files().len(), 7);
    assert_no_duplicates(&w.drive);
}

#[test]
fn a_429_is_retried_three_times_then_left_pending_and_the_next_key_is_written() {
    let w = World::new();
    let s = synced(&w);
    put(&s, STATEMENT, 2);
    put(&s, SUMMARY, 2);
    w.drive.fail(4, 429, |r| {
        r.is_upload() && r.tag().as_deref() == Some("file:statement/run-0001")
    });

    block_on(s.flush());
    let log = w.drive.take_log();
    let statement: Vec<u16> = log
        .iter()
        .filter(|r| r.tag().as_deref() == Some("file:statement/run-0001"))
        .map(|r| r.status)
        .collect();
    assert_eq!(statement, vec![429, 429, 429, 429]);
    assert_eq!(w.sleep.take_delays(), vec![1_000, 2_000, 4_000]);
    let st = s.status();
    assert_eq!(st.pending, 1);
    assert!(!st.needs_reconnect);
    let err = st.last_error.unwrap();
    assert!(
        err.contains("statement/run-0001") && err.contains("429"),
        "{err}"
    );
    assert_eq!(
        w.drive.one(&tag("year/2026/summary")).content,
        content("year/2026/summary", 2)
    );

    // The next flush writes it.
    block_on(s.flush());
    assert_eq!(
        s.status(),
        Status {
            connected: true,
            ..Status::default()
        }
    );
    assert_eq!(
        w.drive.one(&tag("statement/run-0001")).content,
        content("statement/run-0001", 2)
    );
}

#[test]
fn rate_limit_403_5xx_and_network_errors_are_retried_other_4xx_are_not() {
    let w = World::new();
    let s = synced(&w);
    put(&s, BACKUP, 2);
    w.drive.fail(1, 403, |r| r.is_upload());
    w.drive.fail(1, 503, |r| r.is_upload());
    w.drive.fail(1, 0, |r| r.is_upload());
    block_on(s.flush());
    assert_eq!(w.sleep.take_delays(), vec![1_000, 2_000, 4_000]);
    assert_eq!(s.status().pending, 0);
    w.drive.take_log();

    put(&s, BACKUP, 3);
    w.drive.fail(1, 400, |r| r.is_upload());
    block_on(s.flush());
    assert!(w.sleep.take_delays().is_empty());
    assert_eq!(w.drive.take_log().len(), 2, "folder check, one PATCH");
    assert_eq!(s.status().pending, 1);
    assert!(s.status().last_error.unwrap().contains("400"));
}

#[test]
fn a_trashed_root_folder_is_replaced() {
    let w = World::new();
    let s = synced(&w);
    let old_root = w.drive.one("root");
    w.drive.trash(&old_root.id);

    put(&s, BACKUP, 2);
    block_on(s.flush());
    let new_root = w.drive.one("root");
    assert_ne!(new_root.id, old_root.id);
    assert_eq!(
        w.drive.one(&tag("backup")).parents,
        vec![new_root.id.clone()]
    );
    // Everything that lived in the old folder must be written again: the app re-renders it.
    assert_eq!(
        s.pending_without_content(),
        vec![
            "statement/run-0001".to_string(),
            "year/2026/csv".to_string(),
            "year/2026/summary".to_string()
        ]
    );
    put_all(&s, 1);
    block_on(s.flush());
    assert_eq!(s.status().pending, 0);
    let year = w.drive.one("folder:2026");
    assert_eq!(year.parents, vec![new_root.id]);
    assert_eq!(w.drive.one(&tag("year/2026/csv")).parents, vec![year.id]);
    assert_no_duplicates(&w.drive);
}

#[test]
fn a_root_folder_deleted_for_good_is_replaced() {
    let w = World::new();
    let s = synced(&w);
    w.drive.delete_forever(&w.drive.one("root").id);
    assert!(w.drive.files().is_empty());

    put_all(&s, 2);
    block_on(s.flush());
    assert_eq!(s.status().pending, 0);
    assert_eq!(w.drive.files().len(), 7);
    assert_no_duplicates(&w.drive);
}

#[test]
fn a_lost_sync_state_finds_the_live_root_and_files_instead_of_duplicating() {
    let w = World::new();
    let first = synced(&w);
    let ids: Vec<String> = ALL
        .iter()
        .map(|(k, _, _)| w.drive.one(&tag(k)).id)
        .collect();
    drop(first);

    let fresh = World {
        drive: w.drive.clone(),
        state: MemoryState::default(),
        sleep: NoSleep::default(),
    };
    let s = fresh.open();
    put_all(&s, 1);
    block_on(s.flush());
    let log = w.drive.take_log();
    assert!(
        log.iter().all(|r| r.method != Method::Post),
        "nothing created: {:?}",
        log.iter().map(Logged::short).collect::<Vec<_>>()
    );
    assert_eq!(log.iter().filter(|r| r.method == Method::Patch).count(), 4);
    assert_eq!(w.drive.files().len(), 7);
    let saved = fresh.state.saved().unwrap();
    for ((k, _, _), id) in ALL.iter().zip(ids) {
        assert_eq!(saved.files[*k].id, id);
    }
    assert_eq!(saved.root, Some(w.drive.one("root").id));
}

#[test]
fn an_existing_file_is_updated_in_place_renamed_and_moved() {
    let w = World::new();
    let s = synced(&w);
    let before = w.drive.one(&tag("statement/run-0001"));
    let old_folder = w.drive.one("folder:2026/Pay statements");

    // The pay date was edited into the next year: new name, new folder, same key.
    let moved = (
        "statement/run-0001",
        "2027/Pay statements/2027-01-08 run-0001.html",
        "text/html",
    );
    put(&s, moved, 2);
    block_on(s.flush());

    let log = w.drive.take_log();
    let patch = log
        .iter()
        .find(|r| r.method == Method::Patch)
        .expect("a PATCH");
    assert_eq!(patch.path, format!("/upload/drive/v3/files/{}", before.id));
    let new_folder = w.drive.one("folder:2027/Pay statements");
    assert_eq!(patch.query["addParents"], new_folder.id);
    assert_eq!(patch.query["removeParents"], old_folder.id);
    assert_eq!(uploads(&log), vec![tag("statement/run-0001")]);

    let after = w.drive.one(&tag("statement/run-0001"));
    assert_eq!(after.id, before.id);
    assert_eq!(after.name, "2027-01-08 run-0001.html");
    assert_eq!(after.parents, vec![new_folder.id]);
    assert_eq!(after.content, content("statement/run-0001", 2));
    assert_eq!(w.drive.files().len(), 9, "two new folders, no new file");
    assert_no_duplicates(&w.drive);
}

#[test]
fn a_file_gone_from_drive_is_searched_for_then_created_again() {
    let w = World::new();
    let s = synced(&w);
    let old = w.drive.one(&tag("backup"));
    w.drive.delete_forever(&old.id);

    put(&s, BACKUP, 2);
    block_on(s.flush());
    let shorts: Vec<String> = w.drive.take_log().iter().map(Logged::short).collect();
    assert_eq!(shorts.len(), 4, "{shorts:?}");
    assert!(shorts[1].starts_with("PATCH") && shorts[3].starts_with("POST"));
    assert_ne!(w.drive.one(&tag("backup")).id, old.id);
}

#[test]
fn remove_deletes_the_file_and_an_unknown_key_is_fine() {
    let w = World::new();
    let s = synced(&w);
    let f = w.drive.one(&tag("statement/run-0001"));

    block_on(s.remove("statement/run-0001")).unwrap();
    assert_eq!(s.status().pending, 1);
    assert!(w.drive.take_log().is_empty());
    block_on(s.flush());
    let log = w.drive.take_log();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].method, Method::Delete);
    assert!(w.drive.get(&f.id).is_none());
    assert_eq!(s.status().pending, 0);
    assert!(!s.state().files.contains_key("statement/run-0001"));

    block_on(s.remove("statement/never-written")).unwrap();
    block_on(s.flush());
    let log = w.drive.take_log();
    assert_eq!(log.len(), 1, "one search, nothing to delete");
    assert_eq!(log[0].method, Method::Get);
    assert_eq!(
        s.status(),
        Status {
            connected: true,
            ..Status::default()
        }
    );

    // Already deleted in Drive (404) counts as done.
    let csv = w.drive.one(&tag("year/2026/csv"));
    w.drive.delete_forever(&csv.id);
    block_on(s.remove("year/2026/csv")).unwrap();
    block_on(s.flush());
    assert_eq!(w.drive.take_log()[0].status, 404);
    assert_eq!(s.status().pending, 0);
}

#[test]
fn two_puts_before_a_flush_upload_only_the_latest_once() {
    let w = World::new();
    let s = synced(&w);
    put(&s, STATEMENT, 2);
    put(&s, STATEMENT, 3);
    block_on(s.flush());
    let log = w.drive.take_log();
    let ups: Vec<&Logged> = log.iter().filter(|r| r.is_upload()).collect();
    assert_eq!(ups.len(), 1);
    assert_eq!(
        ups[0].media.as_deref(),
        Some(content("statement/run-0001", 3).as_slice())
    );
}

#[test]
fn without_a_token_nothing_is_sent_and_keys_stay_pending() {
    let w = World::new();
    let s = block_on(GDriveStore::open(
        w.drive.clone(),
        w.state.clone(),
        w.sleep.clone(),
    ));
    put_all(&s, 1);
    block_on(s.flush());
    assert!(w.drive.take_log().is_empty());
    assert_eq!(
        s.status(),
        Status {
            connected: false,
            needs_reconnect: false,
            pending: 4,
            last_error: None
        }
    );
}

#[test]
fn after_a_reload_pending_puts_need_content_and_pending_removals_carry_on() {
    let w = World::new();
    let s = synced(&w);
    s.set_token(None);
    put(&s, BACKUP, 2);
    block_on(s.remove("statement/run-0001")).unwrap();
    drop(s);

    let s = w.open();
    assert_eq!(s.status().pending, 2);
    assert_eq!(s.pending_without_content(), vec!["backup".to_string()]);
    block_on(s.flush());
    assert_eq!(w.drive.take_log()[0].method, Method::Delete);
    assert!(w.drive.live(&tag("statement/run-0001")).is_empty());
    assert_eq!(s.status().pending, 1);

    put(&s, BACKUP, 2);
    block_on(s.flush());
    assert_eq!(s.status().pending, 0);
    assert_eq!(w.drive.one(&tag("backup")).content, content("backup", 2));
}

#[test]
fn force_all_rewrites_every_known_key_in_place() {
    let w = World::new();
    let s = synced(&w);
    block_on(s.force_all());
    assert_eq!(s.status().pending, 4);
    assert_eq!(s.pending_without_content().len(), 4);

    put_all(&s, 1);
    block_on(s.flush());
    let log = w.drive.take_log();
    assert_eq!(log.iter().filter(|r| r.method == Method::Patch).count(), 4);
    assert!(log.iter().all(|r| r.method != Method::Post));
    assert_eq!(s.status().pending, 0);

    // A key the app no longer produces can be dropped from the pending set.
    block_on(s.force_all());
    for f in [BACKUP, STATEMENT, SUMMARY] {
        put(&s, f, 1);
    }
    assert_eq!(
        s.pending_without_content(),
        vec!["year/2026/csv".to_string()]
    );
    block_on(s.forget_pending_without_content());
    block_on(s.flush());
    assert_eq!(s.status().pending, 0);
    assert!(w.state.saved().unwrap().pending.is_empty());
}

#[test]
fn a_trashed_file_is_brought_back_when_written() {
    let w = World::new();
    let s = synced(&w);
    let f = w.drive.one(&tag("backup"));
    w.drive.trash(&f.id);
    put(&s, BACKUP, 2);
    block_on(s.flush());
    let back = w.drive.one(&tag("backup"));
    assert_eq!(back.id, f.id);
    assert!(!back.trashed);
}

#[test]
fn a_flush_while_one_is_running_returns_and_the_running_one_writes_the_new_change() {
    use std::future::Future;
    use std::task::{Context, Waker};

    let w = World::new();
    let s = synced(&w);
    w.drive.set_yielding(true);
    put(&s, STATEMENT, 2);

    let mut cx = Context::from_waker(Waker::noop());
    let mut first = std::pin::pin!(s.flush());
    // Suspended inside its first request.
    assert!(first.as_mut().poll(&mut cx).is_pending());

    // Two quick edits meanwhile: a second flush does nothing by itself.
    put(&s, STATEMENT, 3);
    put(&s, SUMMARY, 2);
    let mut second = std::pin::pin!(s.flush());
    assert!(second.as_mut().poll(&mut cx).is_ready());

    while first.as_mut().poll(&mut cx).is_pending() {}
    let log = w.drive.take_log();
    let statement: Vec<Vec<u8>> = log
        .iter()
        .filter(|r| r.is_upload() && r.tag().as_deref() == Some("file:statement/run-0001"))
        .map(|r| r.media.clone().unwrap())
        .collect();
    assert_eq!(
        statement,
        vec![
            content("statement/run-0001", 2),
            content("statement/run-0001", 3)
        ],
        "one write at a time, latest last"
    );
    assert_eq!(uploads(&log).len(), 3);
    assert_eq!(s.status().pending, 0);
    assert_eq!(
        w.drive.one(&tag("statement/run-0001")).content,
        content("statement/run-0001", 3)
    );
    assert_eq!(
        w.drive.one(&tag("year/2026/summary")).content,
        content("year/2026/summary", 2)
    );
}

const HERS: (&str, &str, &str) = (
    "shared/run-0001",
    "/For her/2026/Pay statement 2026-01-09.pdf",
    "application/pdf",
);

#[test]
fn a_name_starting_with_a_slash_goes_beside_the_root_folder() {
    let w = World::new();
    let s = synced(&w);
    put(&s, HERS, 1);
    block_on(s.flush());
    let hers = w.drive.one("folder:/For her");
    assert_eq!(hers.name, "For her");
    assert!(hers.parents.is_empty(), "not inside the owner's folder");
    let year = w.drive.one("folder:/For her/2026");
    assert_eq!(
        (year.name.as_str(), &year.parents),
        ("2026", &vec![hers.id])
    );
    assert_ne!(year.id, w.drive.one("folder:2026").id);
    let file = w.drive.one(&tag(HERS.0));
    assert_eq!(
        (file.name.as_str(), &file.parents),
        ("Pay statement 2026-01-09.pdf", &vec![year.id])
    );
    assert_no_duplicates(&w.drive);
}

#[test]
fn losing_one_top_folder_leaves_the_other_alone() {
    let w = World::new();
    let s = w.open();
    put_all(&s, 1);
    put(&s, HERS, 1);
    block_on(s.flush());
    let her_folder = w.drive.one("folder:/For her").id;

    w.drive.delete_forever(&w.drive.one("root").id);
    put(&s, BACKUP, 2);
    block_on(s.flush());
    assert_eq!(w.drive.one("folder:/For her").id, her_folder);
    let state = s.state();
    assert!(state.files.contains_key(HERS.0) && !state.pending.contains(HERS.0));
    assert!(
        state.pending.contains(STATEMENT.0),
        "the owner's are written again"
    );

    let root = w.drive.one("root").id;
    w.drive.delete_forever(&her_folder);
    put(&s, HERS, 2);
    block_on(s.flush());
    assert_eq!(w.drive.one("root").id, root);
    assert_ne!(w.drive.one("folder:/For her").id, her_folder);
    assert_no_duplicates(&w.drive);
}

#[test]
fn access_tells_who_else_can_open_a_folder() {
    let w = World::new();
    let s = w.open();
    assert_eq!(block_on(s.access("/For her")), None, "no folder yet");
    put(&s, BACKUP, 1);
    put(&s, HERS, 1);
    block_on(s.flush());
    let id = w.drive.one("folder:/For her").id;
    let ask = || block_on(s.access("/For her"));
    let folder = id.clone();
    assert_eq!(
        ask(),
        Some(Access {
            folder: folder.clone(),
            ..Access::default()
        })
    );

    w.drive.share(
        &id,
        serde_json::json!({ "type": "user", "role": "reader", "emailAddress": "her@example.com" }),
    );
    let people = vec!["her@example.com".to_string()];
    assert_eq!(
        ask(),
        Some(Access {
            folder: folder.clone(),
            people: people.clone(),
            open_to_others: false
        })
    );
    assert_eq!(block_on(s.access("")).unwrap().people, Vec::<String>::new());

    w.drive.share(
        &id,
        serde_json::json!({ "type": "anyone", "role": "reader" }),
    );
    assert_eq!(
        ask(),
        Some(Access {
            folder,
            people,
            open_to_others: true
        })
    );

    w.drive.trash(&id);
    assert_eq!(ask(), None);
    s.set_token(None);
    assert_eq!(
        block_on(s.access("")),
        None,
        "signed out: unknown, not \"nobody\""
    );
}
