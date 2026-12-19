# Design brief: nanny payroll as a static site (WebAssembly + IndexedDB)

Date: 2026-12-18. Status: approved to build ("Yes", owner, Dec 18).

## Goal
A household employer runs weekly payroll for one nanny in San Diego, California, from a
static page on GitHub Pages. All logic runs in the browser; pay data never leaves the device.
The same Rust core must later drive a CLI, iOS or MCP adapter without change, and a budget
app will reuse the same skeleton.

## Done when
1. A Cargo workspace with these crates, each depending only inward:
   - `domain`: money as integer cents, hours as hundredths, dates, tax tables as versioned
     data (JSON per year, embedded), the weekly pay calculation, pay runs, year and quarter
     summaries. No I/O, no clock, no async, no browser types.
   - `app`: use cases (preview, record, list, delete pay runs; settings; year summary;
     export and import backup) and the ports they need, as traits: `PayRunStore`,
     `SettingsStore` (async), `Clock`, `IdGenerator`.
   - `store-memory`: in-memory driven adapter, used by tests.
   - `store-indexeddb`: IndexedDB driven adapter (wasm only).
   - `web`: driving adapter. Compiled to wasm, renders HTML with Maud, hash routing, no server.
   - `cli`: a second driving adapter on the same core (preview a week; JSON file store).
2. Pages: settings, new pay run with live preview, history, pay statement (printable,
   California itemized statement fields), year summary by quarter (W-2 and EDD figures),
   backup (export to a JSON file, import from one).
   (Dec 19 note: PDF downloads were added later, from a format-neutral document model: each
   statement, the year summary and a year of statements as PDF, made in the browser with no
   network call. See `docs/designs/2026-12-19-pdf-downloads.md`.)
3. `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` pass; a headless-browser test
   records a pay run, reloads, and finds it still there.
4. A GitHub Actions workflow builds the wasm site and deploys it to GitHub Pages.

## Tax model (2026, weekly), ported from the owner's existing calculator
- Overtime 1.5x for hours past 9 in a day (entered as "daily overtime hours") plus hours past 40
  in the week counted without those daily overtime hours, so no hour is paid overtime twice.
  (The reference calculator counts them twice when both apply; this is a deliberate fix.)
- Employee: Social Security 6.2% (wage base $184,500), Medicare 1.45%, CA SDI 1.3% (rate editable).
- Federal income tax (optional, by employee request): Pub 15-T percentage method, single,
  2020+ W-4 with no adjustments: annualize x52, subtract $8,600, brackets 7,500 / 19,900 /
  57,900 / 113,200 at 10 / 12 / 22 / 24%, plus 209,275 / 263,725 / 648,100 at 32 / 35 / 37%
  (derived from the 2026 brackets; the reference stops at 24%).
- California income tax (optional): EDD Method B, single, N allowances: low-income exemption
  $18,896 (0 or 1 allowance) / $37,791 (2+), standard deduction $5,706 / $11,412, credit $168.30 per
  allowance, brackets 0 / 11,079 / 26,264 / 41,452 / 57,542 / 72,724 at 1.1 / 2.2 / 4.4 / 6.6 /
  8.8 / 10.23%.
- Employer: Social Security and Medicare match, FUTA 2.1% (California credit reduction) on the
  first $7,000, CA UI 3.4% (new-employer rate, editable) and ETT 0.1% on the first $7,000.
- San Diego sick leave accrues 1 hour per 30 worked.
- Federal and California withholding are separate switches (the reference had one).
- Warnings: rate below the San Diego minimum wage ($17.75 in 2026), daily overtime hours above
  total hours, a week over 60 hours.
- Every amount rounds half up to the cent once, at the same points as the reference calculator,
  so results match it to the cent. Parity is checked against the reference with synthetic inputs.

## Rules that must hold
- Hexagonal: the domain and app crates compile and test on the host with no wasm or browser
  dependencies. Adapters depend on the core, never the reverse.
- Ports are async from day one (IndexedDB is async). Time and ids come through ports.
- Money is integer cents end to end; rates are basis points in data files, not code.
- Privacy: the public repo and site contain no names, no real pay figures and no employer details.
  Everything the user types stays in their browser's IndexedDB; the site makes no network calls
  after loading. Backups are plain JSON files the user keeps. (Since 2026-12-19 one opt-in
  exception: the Google Drive copy, below.)
- Pay runs store a snapshot of their inputs and results, so a later table change never rewrites history.
- A pay date in a year with no tax table is refused with a clear message, not computed with old rates.
- Not tax advice; the page says so.

## Known limits and open questions
- Safari may clear IndexedDB for sites unused for 7 days unless installed to the home screen;
  the site asks for persistent storage and nudges to export a backup.
- Single filer only for federal; additional Medicare and supplemental wages are out of scope.
- Pay runs belong to the year and quarter of their pay date. Wage-base caps ($7,000 FUTA/UI/ETT,
  SS base) use earlier runs in the same year by pay date. Any record, edit or delete recomputes
  every run of that year in pay-date order, so corrections never leave stale totals.
- 2027 tables are not in yet; they are a data file to add before the first 2027 payday.
- Repo visibility: GitHub Pages on a private repo needs a paid plan, so the owner decides
  whether to make the repo public.

## Existing code
The repo's earlier crates (`crates/core`, `crates/cli`, `crates/server`) use floating-point
money and a rough annualized income-tax estimate. They stay untouched in this change and are
marked legacy; porting or removing them is a later decision.

## Goldfish review (3 reviewers) and resolutions
- Fixed: recompute the year on every change (was: stale caps after a correction); edit a run.
- Fixed: CSV import of past pay weeks (pay date, hours, daily overtime hours, sick hours used,
  amount sent), so the 2026 history can be loaded on the device for year-end figures.
- Fixed: overtime double count (above); higher federal brackets; separate switches; warnings.
- Fixed: Content-Security-Policy in the page (`connect-src 'self'`, no third-party anything).
- Fixed: versioned backup format (`format`, `version`); import replaces everything after a
  confirm and the page offers an export first. IndexedDB schema version 1.
- Fixed: pay statement shows sick leave accrued, used and balance for the year (carryover later).
- Open: all *.github.io project sites share one browser origin, so another of the owner's pages
  could read this data. The database is namespaced; a custom subdomain would isolate it.
- Open: the CA $168.30 allowance credit and FUTA 2.1% come from the owner's calculator and are
  not re-verified here. 2027 tables are needed before the first 2027 payday.
- Open: household rules not modelled: the $3,000 FICA threshold and $1,000-a-quarter FUTA test,
  classification (personal attendant vs. 8/40 overtime), DE 3BHW and Schedule H forms themselves.

## Layout and tooling
crates/domain, crates/app, crates/adapters/{store-memory,store-indexeddb,web,cli}; packages
`nanny_domain`, `nanny_app`, `nanny_store_memory`, `nanny_store_indexeddb`, `nanny_web`,
`nanny_cli` (binary `nanny`). Tables: crates/domain/tables/<year>.json. Build: cargo +
wasm-bindgen-cli (`scripts/build-site.sh` writes `site/`). Browser test: Playwright with
headless Chromium (`e2e/`). Parity: `scripts/parity/` runs the reference formula in Node on
synthetic inputs and compares with the Rust results.

## Later change: optional Google Drive copy (2026-12-19)
Brief and review: `docs/designs/2026-12-19-google-drive-archive.md`. Drive is optional and off
unless a client id is built in (`NANNY_GDRIVE_CLIENT_ID`) and the owner connects on the Settings
page; without a client id the site is exactly as above. When it is on, four kinds of file go to
the folder "Nanny payroll" in the owner's own Google Drive, with the `drive.file` scope (the app
sees only what it created): the backup JSON, each pay statement (HTML), each year summary (HTML)
and each year's CSV of pay runs. Nothing else leaves the device, and no other host is called:
the Content-Security-Policy's `connect-src` adds only `https://www.googleapis.com`; sign-in is a
full-page redirect to Google with no Google script. The access token lives in memory only (never
in IndexedDB, web storage or the service-worker cache, which caches by URL without the fragment
so the token in the sign-in answer is never stored). IndexedDB stays the store of record. Google
Cloud setup steps are in the README.
