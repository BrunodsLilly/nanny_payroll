# Brief: Google Drive as the first cloud driven adapter for nanny payroll

Date: 2026-12-19. Owner: Bruno. Repo: `~/Code/nanny_payroll` (public GitHub repo `BrunodsLilly/nanny_payroll`, branch `master` at `e7a84dd`, site live at https://brunodslilly.github.io/nanny_payroll/).
Status: approved to build (owner, Dec 19). Work happens on branch `gdrive-archive`.
Read first: `docs/designs/2026-12-18-static-site.md` (the approved design this builds on), `crates/app/src/{ports,backup,service}.rs`, `crates/adapters/cli/src/file_store.rs`, `crates/adapters/web/src/{lib,views,platform}.rs`, `crates/adapters/web/Cargo.toml`, `site-src/{index.html,boot.js,sw.js}`, `e2e/site.test.mjs`, `.github/workflows/site.yml`.

## Goal

When Bruno connects his Google account, the web app writes every relevant payroll file into a folder in **his own Google Drive**, and keeps them current after each change. That gives him a durable copy that Safari cannot clear, readable copies he can open or share without the app, and the start of sharing statements with the nanny. Google Drive is the first cloud driven adapter; it enters through a port, so the core does not know Drive exists.

## What "all relevant files" means

In a Drive folder `Nanny payroll/` (created by the app):

| File | Content | Written when |
|---|---|---|
| `nanny-payroll-backup.json` | the existing backup format (`nanny_app::backup`, `format`/`version` 1): profile and every pay run | after every record, edit, delete, settings save, import |
| `<year>/Pay statements/<pay date> <run id>.html` | the printable pay statement for that run, self-contained HTML (inline CSS, no scripts) | after that run is recorded or edited, and for every run of the year when the year is recomputed |
| `<year>/Year summary <year>.html` | the year page by quarter (W-2 and EDD figures), self-contained HTML | after any change in that year |
| `<year>/Pay runs <year>.csv` | one row per run, the columns the CSV import reads, plus results | after any change in that year |

A deleted run deletes its statement file. Files are found by an app property stored on each Drive file (`appProperties`, queryable with `files.list` `q=appProperties has { key='…' and value='…' }`, see https://developers.google.com/workspace/drive/api/guides/search-files), not by name, so renames in Drive don't break it. The folder's id is kept in IndexedDB; if that folder is gone (trashed or deleted), the app finds it by its app property or creates a new one, never a second one next to a live one. A pre-existing folder of the same name that the app did not create is ignored (`drive.file` can't see it anyway).

A file whose content did not change is not uploaded again: the adapter keeps a SHA-256 of the last bytes written per key in IndexedDB and skips equal ones. So a year recompute rewrites only the statements whose figures actually moved.

## Architecture (ports and adapters; the rules of the Dec 18 design still hold)

Two layers, so the core speaks in payroll terms and Drive only stores bytes:

- **Port `Archive`** in `nanny_app` (`crates/app/src/ports.rs`), async, in domain terms: `save_backup(&Backup)`, `save_statement(&PayRun, &Profile, &Totals)`, `remove_statement(run_id)`, `save_year(&YearSummary, &[PayRun])`. The use cases in `crates/app/src/service.rs` call it after each change: record, edit, delete, settings save, import, and the year recompute. `nanny_app` gains no dependency on rendering, HTTP, Drive or the browser.
- **Port `BlobStore`** in a new crate `crates/adapters/archive-files` (package `nanny_archive_files`): `put(key, name, mime, bytes)` and `remove(key)`, `key` a stable logical id (`backup`, `statement/<run id>`, `year/<y>/summary`, `year/<y>/csv`). `FilesArchive<B: BlobStore>` implements `Archive` by rendering with `nanny_render` and writing through `B`. Later blob stores (a local folder for the CLI, S3) reuse it.
- **`crates/render`** (package `nanny_render`): `statement` and `year` and every helper they use (`slip`, `employer`, `row`, `minus`, `signed`, `hrs`, `pct`, and any others), moved out of `crates/adapters/web/src/views.rs`, plus a self-contained page wrapper with inline CSS for the files, plus the CSV writer. Depends on `nanny_domain`, `nanny_app` and `maud` only. The web adapter uses it for its own statement and year pages, so there is one copy.
- **`crates/adapters/blob-gdrive`** (package `nanny_blob_gdrive`): a `BlobStore` on Drive v3. Request building and response parsing are plain Rust behind a small async `HttpClient` trait (method, URL, headers, body bytes in; status, body bytes out), tested natively with a fake client; the wasm implementation uses `fetch` through `web-sys` and lives in the web adapter or behind a `wasm` feature of this crate. Create with `uploadType=multipart`; update with `PATCH .../upload/drive/v3/files/{id}?uploadType=multipart`. Writes go through one queue, one at a time, so two quick edits never race on a file.
- **`crates/adapters/blob-memory`** (package `nanny_blob_memory`): in-memory `BlobStore` for tests.
- **Failure rule:** the archive never blocks or breaks payroll. IndexedDB stays the store of record (`PayRunStore`, `SettingsStore` unchanged). Each key that is not yet written is kept in an IndexedDB "pending" set; it is cleared only after Drive confirms that file. On 401 the page says "Reconnect Google Drive"; after reconnecting, every pending key is written again (writes are idempotent per key). On 403/429/5xx: retry with backoff three times, then leave the key pending and show the error. The page shows "Not saved to Drive yet (n files)" while anything is pending, and a "Sync to Drive now" button that marks every key pending and writes them all.
- **Sign-in:** Google's documented OAuth 2.0 flow for client-side web apps, done by hand with a full-page redirect (https://developers.google.com/identity/protocols/oauth2/javascript-implicit-flow): redirect to `https://accounts.google.com/o/oauth2/v2/auth` with `response_type=token`, `scope=https://www.googleapis.com/auth/drive.file`, `include_granted_scopes=true`, and a random `state` kept in `sessionStorage`; on return, check `state`, read `access_token` and `expires_in` from the URL fragment, then remove the fragment with `history.replaceState` before anything else runs. No Google script (`accounts.google.com/gsi`) and no popup. `drive.file` lets the app see only files it created and is not a scope that needs Google's verification review. The token lives in memory only, never in IndexedDB, localStorage or the service-worker cache, because every `*.github.io` project site shares one origin. Reloading the page means reconnecting (one click; Google remembers the consent).
- **Client id:** compiled in with `option_env!("NANNY_GDRIVE_CLIENT_ID")` at build time; `scripts/build-site.sh` passes it through, and `.github/workflows/site.yml` sets it from a repository variable. When it is empty, the Google Drive section is not shown and the app behaves exactly as today.
- **Where it shows:** a "Google Drive" section on the settings page (Connect, status, pending count, Sync now, Disconnect), in a new `drive` module of `crates/adapters/web`.
- **Content-Security-Policy** (`site-src/index.html:6`): add `https://www.googleapis.com` to `connect-src`; every other directive stays as it is. Top-level navigation to Google is not governed by the policy. `sw.js` serves only its own cached same-origin files; add a guard (and a test) that it never touches requests to other origins.
- Out of scope: the CLI and other driving adapters, "Restore from Drive", PDF statements. The legacy crates `crates/core`, `crates/cli`, `crates/server` stay untouched.

## Done when

1. With a fake `HttpClient`, native tests of `nanny_blob_gdrive` show: first sync creates the folder and all files; an unchanged file is not uploaded again; a 401 midway leaves the unwritten keys pending and they are written after reconnect; 429 is retried then left pending; a trashed folder is replaced; an existing file is updated in place, not duplicated.
2. Native tests of `nanny_archive_files` over `nanny_blob_memory`: recording, editing and deleting a run writes exactly the right keys; an edit that moves the wage-base caps rewrites only the statements whose figures changed, plus the year summary and CSV; the rendered statement names and contents are right.
3. The use-case tests in `crates/app/tests/use_cases.rs` assert which `Archive` calls each use case makes (with a recording fake), and that a failing `Archive` never fails the use case.
4. `e2e/site.test.mjs`: the existing check that no request leaves the origin still passes with Drive off. A new test, with a client id built in, stubs `accounts.google.com` and `www.googleapis.com` with Playwright request routing (no real Google calls), allows no other outside host, and goes: connect, record a run, see the four files uploaded with the expected names and content, delete the run, see the statement removed, reload, see "Reconnect" and the pending count.
5. The statement and year pages in the app render the same HTML as before for the same run (a test compares them on a synthetic run), now from `nanny_render`.
6. The new packages are added to `members` and `default-members` in `Cargo.toml` and to the `-p` lists in `.github/workflows/site.yml`. `cargo fmt --check`, clippy with `-D warnings` and `cargo test` over those packages, the wasm build (`scripts/build-site.sh`) and the e2e tests pass locally, and the workflow file runs the same steps.
7. `docs/designs/2026-12-19-google-drive-archive.md` holds this brief with the goldfish findings; README and `docs/designs/2026-12-18-static-site.md` say Drive is optional, what leaves the device when it is on (the four file types, to Bruno's own Drive) and what does not.

## Rules that must hold

- The Dec 18 design's rules, especially: hexagonal, adapters depend inward; money in integer cents; pay runs keep their snapshot; recompute the year on every change.
- Drive is opt-in. With Drive off, the site makes no network calls after loading, exactly as now.
- **The repo is public:** no names, real pay figures, employer details, tokens or Bruno's email in code, tests, fixtures or docs. Test data is synthetic. The OAuth client id is the only Google value committed.
- No real Google calls in tests or CI. Don't create the OAuth client or touch Bruno's Google account; ask Bruno for the client id. Until it exists, the connect button is hidden when no client id is configured, and everything else still ships.
- No push and no deploy to GitHub Pages without Bruno's yes. Work on a branch `gdrive-archive`, commit locally.
- Installing anything system-wide needs Bruno's yes. Build output stays in `target/`; run `cargo clean` and delete e2e browser downloads you added before finishing (disk is tight).

## Bruno does (prerequisites, outside the code)

1. In Google Cloud Console (no billing needed): create a project, enable the Google Drive API, configure the OAuth consent screen as **External, Testing**, add himself as a test user, and create an OAuth client of type **Web application** with authorized JavaScript origins and redirect URIs `https://brunodslilly.github.io` (`/nanny_payroll/`) and `http://localhost:8000`. Give the client id to the agent.

## Decisions (confirmed by Bruno before the agent starts; the agent does not change them)

1. Drive is a **mirror**; IndexedDB stays the record. Making Drive the store of record (sync across phone and laptop) is a later change.
2. Statements are self-contained HTML, not PDF, for now. (Dec 19 note: PDFs now go to Drive too, next to the HTML: `<pay date> <run id>.pdf` per statement and `Year summary <year>.pdf`; Bruno said yes. See `docs/designs/2026-12-19-pdf-downloads.md`.)
3. Sharing the `Pay statements` folder with the nanny happens later, by hand in Drive, after she agrees. The app shares nothing.

## Known limits

- Testing-mode consent: only listed test users can connect; fine for one household.
- All `*.github.io` project sites share one browser origin; the token is memory-only for that reason.
- Access tokens last about an hour; after that the next write asks to reconnect.

## Goldfish review (3 reviewers) and resolutions

Three fresh-eyes reviewers read the draft brief on Dec 19 and raised about 25 findings. Fourteen were fixed in the brief above before it was approved; the rest are answered in it:

- The OAuth flow is named and documented (hand-rolled client-side token flow, full-page redirect, no Google script), with `state` checked and the fragment removed before anything else runs.
- The folder id is kept, and a trashed or deleted folder is replaced, never duplicated.
- Unwritten keys are kept in a pending set, so a write that fails partway is retried, per key.
- One write queue, so two quick edits never race on a file.
- Unchanged files are skipped by content hash, so a year recompute uploads only what moved.
- Rendering lives outside the app crate (`nanny_render`), so the core gains no HTML dependency and the web adapter keeps one copy.
- The CI package lists name the new packages.
- The e2e suite keeps the Drive-off "no request leaves the origin" check and adds a Drive-on test with stubbed Google hosts.
- The client id is set at build time; with none, the Drive section is hidden.

## Plan in phases

**Phase 1, local crates (stop for review when green).**
1. `nanny_render`: move `statement`, `year` and their helpers out of `views.rs`; add the
   self-contained page wrapper (inline CSS) and the CSV writer. The web adapter calls it.
   A test pins the in-app statement and year HTML, captured from `master` before the move,
   on a synthetic run.
2. Port `Archive` in `nanny_app`, with `ArchiveError`. `Payroll` gains an optional archive
   (`Payroll::new` is unchanged and archives nothing; `with_archive` adds one). Use cases call it
   after the store succeeds and ignore its errors. `Payroll::sync_archive` writes everything,
   for "Sync to Drive now". Use-case tests with a recording fake and a failing fake.
3. `nanny_blob_memory` (in-memory `BlobStore` that also logs which keys changed) and
   `nanny_archive_files` (`BlobStore` port, keys, file names, `FilesArchive`), with tests.
4. Workspace `members`/`default-members`, CI `-p` lists, `cargo fmt --check`, clippy
   `-D warnings`, `cargo test`, and a wasm clippy of the web adapter.

**Phase 2, Google Drive adapter.** `nanny_blob_gdrive`: `HttpClient` trait, sync state
(folder id, file id and SHA-256 per key, pending set), create/update/remove, folder
recovery, retry and 401 handling, one queue; native tests with a fake client.

**Phase 3, web adapter.** `fetch` client, OAuth redirect flow, token in memory, IndexedDB for
sync state, `drive` module on the settings page, client id at build time, CSP and `sw.js` guard.

**Phase 4, end to end and docs.** e2e Drive-off and Drive-on tests with stubbed Google hosts,
`scripts/build-site.sh` and the workflow, README and Dec 18 design notes, `cargo clean`.
