# nanny_payroll

Weekly payroll for one household employee in San Diego, California (2026 and 2027 tax tables).

**Start here:** the static web app, live at https://dq30ptjnz1o9s.cloudfront.net/ (the old GitHub Pages address now points there). It is the payroll core compiled to WebAssembly, runs entirely
in the browser, and keeps everything in the browser's IndexedDB. Nothing is sent anywhere,
unless you turn on the optional Google Drive copy or the encrypted cloud copy (see below).
Not tax, legal or payroll advice.

## Architecture (ports and adapters)

```
            driving adapters                       driven adapters
  web (wasm, Maud HTML)  cli (terminal)     store-indexeddb   store-memory   cli file store
               \           /                          \            |            /
                \         /                    ports: PayRunStore, WorkdayStore, SettingsStore,
                 app: use cases  -------------->       Clock, IdGenerator (async storage)
                       |
                 domain: cents, hours, tax tables as data, weekly pay, year summaries
```

| Crate | Path | Role |
| --- | --- | --- |
| `nanny_domain` | `crates/domain` | Pure rules. Integer cents, hours in hundredths, `tables/<year>.json` tax tables (basis points). No I/O, clock or async. |
| `nanny_app` | `crates/app` | Use cases (`Payroll`: preview, record, edit, delete, history, year summary, backup export/import, CSV import) and the ports. |
| `nanny_store_memory` | `crates/adapters/store-memory` | In-memory store, fixed clock, sequential ids (tests). |
| `nanny_store_indexeddb` | `crates/adapters/store-indexeddb` | IndexedDB store (browser). |
| `nanny_document` | `crates/document` | Format-neutral documents (pay statement, year summary, a year of statements) built from the app's read models, and the `DocumentRenderer` port. Knows no HTML or PDF. |
| `nanny_render` | `crates/render` | Documents as HTML (in the app and as self-contained files, a `DocumentRenderer`), and the CSV writer. |
| `nanny_render_pdf` | `crates/adapters/render-pdf` | Documents as PDF (a `DocumentRenderer`): `pdf-writer`, an embedded Noto Sans subset, pure Rust, deterministic. |
| `nanny_archive_files` | `crates/adapters/archive-files` | The `Archive` port as files (backup, statements and year summaries as HTML and PDF, CSV) over a `BlobStore` port. |
| `nanny_blob_memory` | `crates/adapters/blob-memory` | In-memory `BlobStore` (tests). |
| `nanny_blob_gdrive` | `crates/adapters/blob-gdrive` | `BlobStore` on Google Drive v3 (`drive.file` scope), plain Rust behind HTTP, state and timer ports. |
| `nanny_crypto` | `crates/crypto` | AES-256-GCM envelopes (`NPE1`), HMAC object ids, the recovery code. Pure Rust, a `Random` port. |
| `nanny_http` | `crates/http` | The `HttpClient` and `Sleep` ports shared by the network adapters. |
| `nanny_blob_api` | `crates/adapters/blob-api` | `BlobStore` on the encrypted API: queues sealed files and flushes them; refuses anything not sealed. |
| `nanny_api_server` | `crates/adapters/api-server` | The API as an Axum router over `ObjectStore` and `Identify` ports. Stores envelopes it cannot open. |
| `nanny_object_s3` | `crates/adapters/object-s3` | `ObjectStore` on S3. |
| `nanny_api_lambda` | `crates/adapters/api-lambda` | `bootstrap` for Lambda: router, S3, the JWT claims API Gateway verified. |
| `nanny_web` | `crates/adapters/web` | The static site: hash routes, Maud views, delegated events. |
| `nanny_cli` | `crates/adapters/cli` | `nanny` binary; its file store reads and writes the web app's backup format. |

The domain and app crates build and test on any host with no browser dependencies; only the two
browser crates target `wasm32-unknown-unknown`. Design brief and review: `docs/designs/2026-12-18-static-site.md`.

## Web app

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/build-site.sh                 # writes site/
python3 -m http.server -d site 8000     # http://localhost:8000
```

With Nix, `nix develop` gives a shell with all of these tools at the pinned versions, so skip the first two commands.

Pages: Pay (live preview, then save; an optional bonus is taxed with the week's pay and has its own line on
the slip), Times (arrivals and departures), History, a printable California pay statement per week
(with paid sick leave accrued, used and available, and a "Download PDF" button), Year (quarters,
EDD and IRS totals, W-2 boxes), Downloads (PDFs and CSV per year), Settings, Backup (download a
JSON backup, restore one, import past weeks from CSV).

Data safety: browsers can clear site data (Safari after 7 days unused unless the site is added to
the home screen). Download a backup after each payday. The page asks the browser for persistent
storage, works offline after the first visit, and its Content-Security-Policy blocks any request
to another site except `https://www.googleapis.com`, which only the optional Google Drive copy
uses, and only after you connect it. All `*.github.io` project sites of one account share a browser
origin, so the deployed site lives on its own address instead: S3 behind CloudFront, uploaded from
`master` by `.github/workflows/site.yml` (set up in `infra/README.md`). Until that is set up the
workflow deploys to GitHub Pages; afterwards the Pages address shows a notice that the site moved.

## Arrival and departure times

The Pay and Times pages open with a card for today: "Arrived now", then "Left now", each one tap.
The Times page lists the days by week, with lateness measured from the "Usual start time" in
Settings and a summary of the last 4 weeks. Any day can be corrected, added by hand or deleted.
Each day keeps the start time agreed when it was recorded, so changing the setting never
rewrites past days. A second tap never moves a recorded time.

On the Pay page, the recorded times of the pay period are added up (minutes first, then rounded
up to a hundredth of an hour) and "Use these hours" copies them into the form, with the hours
past 9 in a day. Days missing a time are named and left out. Nothing is filled in by itself.

Times live in the browser where they were tapped and travel in the backup. To move them between
two devices, use "Send or save the times (CSV)" on one and "Choose times file" on the other;
the file adds missing days and
fills in missing times, and times already there stay. A browser with times but no pay weeks never replaces an archived backup.
They are not on pay statements, the employee's page or the shared Drive folder. A backup made
before this feature leaves the times alone when restored.

## PDF downloads

Real PDF files, made in the browser by the same WebAssembly module, with no server and no network
call (downloads are blob URLs made in the page; the Content-Security-Policy and the service worker
are unchanged):

- the statement page's "Download PDF": `Pay statement <pay date> <run id>.pdf`;
- the Downloads page, for each year with pay weeks: "Year summary (PDF)" (`Year summary <year>.pdf`),
  "All pay statements (PDF, one file)" (`Pay statements <year>.pdf`, one statement per page) and
  "Pay runs (CSV)" (`Pay runs <year>.csv`).

Every format renders from one format-neutral document (`nanny_document`), so a PDF shows the same
figures and wording as the page. The PDF renderer (`nanny_render_pdf`) writes US Letter pages with
an embedded subset of Noto Sans (SIL Open Font License 1.1; source, coverage and the subsetting
command in `crates/adapters/render-pdf/fonts/README.md`). Text can be searched and copied (each
font has a ToUnicode map); a character outside the font prints as `?`. Output is deterministic:
the PDF's metadata is its title ("Pay statement 2026-01-09", "2026 summary", "Pay statements
2026"), never a name, with no author, dates or random id. It adds about 250 KB to the site's
WebAssembly. Design and spike results: `docs/designs/2026-12-19-pdf-downloads.md`.

## Tax forms

Not tax advice; check against the official instructions. For each year with pay weeks, the
Downloads page offers "W-2 for the employee (PDF)" (`W-2 <year> employee copies.pdf`: Copies B, C
and 2, a substitute form following IRS Publication 1141, plus a page of instructions and, when no
federal income tax was withheld, the EIC notice) and "W-2 and W-3 entry sheet (PDF)" (`W-2 W-3 entry
sheet <year>.pdf`: every box as you type it into SSA Business Services Online, W-3 kind of payer
"Hshld. emp."). The app files nothing: you file Copy A online yourself.

Settings holds what the forms need: the employer's EIN, both addresses, the EDD employer account
number (box 15) and only the last 4 digits of the employee's SSN (copies show `XXX-XX-` and those
4; the full number is typed into SSA's site and never stored). These travel in the backup file.
Anything unset is listed under "Missing for tax forms" and prints as "(not set)".

- Box 12 code TT (qualified overtime): half the hourly rate for each hour worked past 40 in a pay
  week. Each pay week is treated as one FLSA workweek. California daily overtime alone adds
  nothing; a live-in employee (a Settings checkbox) gets no TT (FLSA exemption, 29 USC 213(b)(21)).
- Box 14a: California SDI withheld, labeled `CASDI`. Boxes 15 to 17: CA, the EDD account number,
  state wages and California income tax.

Expected values and sources: `crates/domain/tests/fixtures/w2_2026.md`; design:
`docs/designs/2026-12-19-tax-forms.md`.

## Google Drive copy (optional)

Off unless two things are true: the site was built with a Google OAuth client id
(`NANNY_GDRIVE_CLIENT_ID`), and the owner presses "Connect Google Drive" on the Settings page.
Without a client id the Settings page has no Drive section and the site makes no network calls
after loading. IndexedDB stays the store of record; Drive is a mirror.

When it is on, these files, and nothing else, go to a folder "Nanny payroll" in the owner's own
Google Drive, and are kept current after each change. A browser with no pay weeks writes no backup,
so connecting from a new one never replaces the backup with an empty one; connect from the browser
that has the payroll (a new browser that has recorded even one week does replace it):

- `nanny-payroll-backup.json`: the backup file (the same format as Backup > Download);
- `<year>/Pay statements/<pay date> <run id>.html` and `.pdf`: each pay statement, as
  self-contained HTML and as PDF;
- `<year>/Year summary <year>.html` and `.pdf`: the year by quarter (W-2 and EDD figures);
- `<year>/Pay runs <year>.csv`: one row per week.

A second folder, "Pay statements and tax forms", sits beside that one and holds only the
employee's copies:

- `<year>/Pay statement <pay date>.pdf`: her copy, without the owner's note or what was recorded
  as sent;
- `<year>/W-2 <year>.pdf`: her copies B, C and 2, written once the year is over and Settings has
  every field the form needs.

The page never shares anything. To give the folder to her, the owner opens it from Settings and
shares it in Google Drive with the address of her Google account, as a viewer. Never share "Nanny
payroll": it holds the notes and the backup. After each save the page asks Drive who can open the
two folders and says so in Settings, with a warning for a link, a group, a second person, or a
shared "Nanny payroll". Deleting her folder in Drive ends the sharing: the page makes a new one,
which has to be shared again. Google can read these files; the encrypted cloud copy below is the
one nobody else can. A W-2 given only electronically needs her consent first (IRS Publication
15-A); otherwise print it for her.

What does not leave the device: anything else. The page talks only to `www.googleapis.com` (the
Drive API) and, for sign-in, sends the browser to Google's sign-in page. The scope is `drive.file`,
so the app sees only the files it created (and who they are shared with). Sign-in is Google's OAuth flow for client-side web apps
with a full-page redirect (no Google script, no popup); the access token is kept in memory only,
never in IndexedDB, localStorage, sessionStorage or the offline cache, and it is taken out of the
address bar at once. Reloading the page, or about an hour passing, means pressing "Reconnect
Google Drive"; changes made meanwhile are listed as "Not saved to Drive yet" and written after
reconnecting. Disconnect forgets the sign-in and the sync state; the files stay in Drive.

Setting it up (once, in Google Cloud Console, no billing needed):

1. Create a project and enable the Google Drive API.
2. Configure the OAuth consent screen as External, in Testing, and add the Google account that
   will connect as a test user.
3. Create an OAuth client of type Web application. Authorized JavaScript origins: the site's
   origin (for GitHub Pages, `https://<user>.github.io`) and `http://localhost:8000`. Authorized
   redirect URIs: the page's address with its path and trailing slash (for example
   `https://<user>.github.io/nanny_payroll/`) and `http://localhost:8000/`.
4. Put the client id (it is public, not a secret) in the repository variable
   `NANNY_GDRIVE_CLIENT_ID` (Settings > Secrets and variables > Actions > Variables); the
   workflow builds it in. Locally: `NANNY_GDRIVE_CLIENT_ID=<id> ./scripts/build-site.sh`.

Design and review: `docs/designs/2026-12-19-google-drive-archive.md`.

## Encrypted cloud copy (optional, your own AWS)

Off unless the site was built with `NANNY_API_URL`, `NANNY_COGNITO_DOMAIN` and
`NANNY_COGNITO_CLIENT_ID` (the outputs of `infra/`), and the owner signs in on the Settings page.
It does two things: keeps an encrypted copy of the whole payroll (to restore in a new browser),
and lets the employee read and download her own pay statements on her phone.

- Every file is sealed in the browser (AES-256-GCM) and stored under an HMAC id, so AWS holds no
  names, dates or amounts, and no key. Two spaces: `owner` (everything, including the backup) and
  `nanny` (her copy of each statement, without the owner's note, plus a small index).
- Two keys, both random: the owner's (also printed as a recovery code, 14 groups of 4) and hers.
  Her key reaches her phone once, in the fragment of a link the owner shows as a QR code; the page
  takes it out of the address bar at once. "Replace her key" deletes her space and writes it again
  under a new key.
- Her page (`#/mine`) is what her phone opens to: the latest pay, sick time, each deduction, the
  year, and a W-2 for each finished year once Settings has every field it needs. A phone that holds
  her key and no payroll shows no employer pages. She gets in with a printed card (a QR code with
  her key) and her own sign-in; either alone opens nothing. If the phone clears the site's storage
  (Safari does after 7 days of use without a visit), scanning the card again brings it back.
- Sign-in is Cognito managed login (admin-created users), authorization code with PKCE: a password
  and an authenticator app, or an emailed code and then Face ID for her once `senderEmail` is set
  (`infra/README.md`). The access token stays in memory; the owner's refresh token in this tab's
  sessionStorage, hers in localStorage, so her phone stays signed in for up to 30 days. The API (API Gateway JWT authorizer, then a Rust Lambda) lets group `writer`
  read and write both spaces and group `reader` read `nanny` only.
- Every `*.github.io` project site of one account shares one browser origin, so another Pages site
  of the same account could read the keys in IndexedDB. That is why the site is served from its own
  CloudFront address, and the Pages copy is built without the cloud copy once it has moved.

Deploying it: `infra/README.md`. Design and review: `docs/designs/2026-12-20-aws-encrypted-sync.md`.

## Tax model

Weekly. Overtime 1.5x for hours past 9 in a day and past 40 in the week (hours counted once).
Employee: Social Security 6.2% to the wage base, Medicare 1.45%, CA SDI 1.3%; optional federal
(Pub 15-T percentage method, single, standard W-4) and California (EDD Method B) income tax.
Employer: FICA match, FUTA 2.1%, CA UI (your rate) and ETT 0.1%, on the first $7,000. San Diego
sick leave accrues 1 hour per 30 worked. Every record, edit or delete recomputes the whole year
in pay-date order so wage-base caps stay right. A pay date in a year without a table is refused.
Each January add `crates/domain/tables/<year>.json` and list it in `table.rs`; then set the new CA SDI rate in Settings (a week warns while it differs). The 2027 FUTA rate assumes California's credit reduction grows to 1.8%; update it when the DOL announces it in November 2027.

`node scripts/parity/check.mjs` checks the Rust results against the earlier JavaScript
calculator's formula on 50,000 random weeks (to the cent).

## Checks

```bash
# the exact package lists are in .github/workflows/site.yml
cargo fmt --check -p nanny_domain -p nanny_app ... -p nanny_api_lambda
cargo clippy -p nanny_domain ... -p nanny_api_lambda --all-targets --all-features -- -D warnings
cargo clippy -p nanny_web ... --target wasm32-unknown-unknown -- -D warnings
cargo test
cargo test -p nanny_object_s3 -p nanny_api_lambda
cargo test -p nanny_web --lib
(cd infra && npm ci && npm test)   # Pulumi program under mocks, no AWS
node scripts/parity/check.mjs
./scripts/build-site.sh
OUT=site-off NANNY_GDRIVE_CLIENT_ID= ./scripts/build-site.sh
OUT=site-drive NANNY_GDRIVE_CLIENT_ID=test-client-id.apps.googleusercontent.com ./scripts/build-site.sh
cd e2e && npm install && npx playwright install chromium   # Node 22.13 or later (pdfjs-dist)
SITE=site-off node site.test.mjs   # Drive off: downloads (PDF text read back), no request leaves the site
node site.test.mjs
node drive.test.mjs     # Drive on, against stubbed Google hosts (no real Google calls)
node cloud.test.mjs     # cloud copy, against a stubbed API and Cognito (needs the site-cloud build in the workflow)
```

## CLI on the same core

```bash
cargo run -p nanny_cli -- preview --rate 25 --hours 40 --date 2026-06-05
cargo run -p nanny_cli -- record --data payroll.json --hours 40 --sent 807.89
cargo run -p nanny_cli -- year --data payroll.json --year 2026
```

---

# Legacy crates (v1)

The crates below came first. They use floating-point money and a rough income tax estimate and
are kept until they are ported to the new core or removed.

Rust CLI + library for calculating nanny (household employee) payroll including withholdings and taxes for San Diego, California, using 2026 rates.

## Features

- Exact calculation of:
  - FICA (Social Security + Medicare) employee + employer shares with 2026 wage base
  - CA SDI (1.3% employee, uncapped)
  - Employer FUTA (2.1% effective in CA for 2026), CA SUI (3.4% new), ETT (0.1%) on first $7,000; all configurable
- Optional rough estimate of federal + CA state income tax withholding (annualized bracket method)
- Supports hourly + overtime (1.5x) or direct gross
- YTD tracking for wage-base caps
- Multiple pay frequencies for annualization
- Single / Married Filing Jointly filing status for brackets

**San Diego specific**: No additional city/local income tax withholding for household payroll.

## Important Disclaimers

- **This is an estimation and educational tool only.** Not tax, legal, accounting, or payroll advice.
- Federal income tax withholding is **optional** for household employers (you must do it only if the employee requests it on Form W-4 and you agree). See IRS Pub 926.
- Actual withholding amounts must be calculated using the official IRS Publication 15-T tables/methods and California EDD withholding schedules (Method A or B PDFs for 2026).
- Nanny OT rules in CA are complex (daily overtime after 8 hrs, etc.). This tool uses a simple 1.5x on reported OT hours.
- Rate defaults are for 2026 and will change. Always verify with official sources; override with a rates file.
- Household employers have specific filing: Schedule H (Form 1040), state EDD registration, quarterly/annual reports.
- Consult a CPA, payroll service (e.g. GTM, Poppins, etc.), or tax professional for your situation.

## 2026 Rates (defaults; overridable)

These are the defaults in `crates/core/src/rates.rs`. Override any of them with a rates file (see below); you don't need to edit code.

**Federal**
- Social Security wage base: $184,500
- SS: 6.2% employee + 6.2% employer
- Medicare: 1.45% each side (no cap)
- Additional Medicare Tax: 0.9% employee only (wages > $200k single)
- FUTA: 6.0% − (5.4% credit − **1.5% California credit reduction**) = **2.1%** on first $7,000 ($147/year). California lost part of the credit for 2026 because it hasn't repaid federal UI loans (DOL final list, Nov 10, 2026). A state with full credit is 0.6%: set `futa_credit_reduction` to 0.
- FICA filing threshold: $3,000 cash wages in the year (not enforced by the calculator)

**California**
- SDI: 1.3% employee (uncapped)
- UI (SUI): 3.4% (new employers) on first $7,000. The EDD assigns your actual rate yearly; set `sui_rate`.
- ETT: 0.1% on first $7,000

**Local (San Diego)**: None for income/payroll tax withholding.

## Installation / Usage

```bash
cd nanny_payroll
cargo build --release
./target/release/nanny_payroll --help
```

### Calculate a pay period

Hourly example (40 hrs @ $30, weekly, first pay of year, with income tax estimates):

```bash
cargo run -p nanny_payroll_cli -- calc \
  --rate 30 \
  --hours 40 \
  --ytd 0 \
  --frequency weekly \
  --include-income-tax-estimates
```

Direct gross + YTD (to test caps):

```bash
cargo run -p nanny_payroll_cli -- calc --gross 2500 --ytd 180000 --frequency biweekly --filing mfj
```

Overtime:

```bash
cargo run -p nanny_payroll_cli -- calc --rate 25 --hours 35 --overtime-hours 8 --frequency weekly
```

### Show or override rates

```bash
cargo run -p nanny_payroll_cli -- rates                 # human-readable
cargo run -p nanny_payroll_cli -- rates --json > rates.json   # template to edit
cargo run -p nanny_payroll_cli -- calc --rate 26 --hours 40 --frequency weekly --rates-file rates.json
cargo run -p nanny_payroll_cli -- calc --rate 26 --hours 40 --frequency weekly --sui-rate 0.027
```

The rates file is JSON with fractions (`0.034`, not `3.4`). It can be partial; missing fields keep the 2026 defaults, and unknown field names are rejected. Order of precedence: built-in defaults, then the file, then `--sui-rate` / `--futa-credit-reduction`.

### As a library

Add to your `Cargo.toml` and use `nanny_payroll::calculate`.

See `crates/core/src/lib.rs` for `PayrollInput`, `PayrollResult`, enums, etc. Front ends should go through `PayRequest` (`crates/core/src/request.rs`) so validation lives in one place.

### Web app

```bash
cargo run -p nanny_payroll_server   # http://127.0.0.1:3000, PORT=... to change
```

`POST /api/calc` takes the same fields as the CLI as JSON (`gross`, `rate`, `hours`, `overtime_hours`, `ytd`, `frequency`: `weekly|bi_weekly|semi_monthly|monthly`, `filing`: `single|married_filing_jointly`, `include_income_tax_estimates`, optional `rates`). The response includes the `rates` it used. `GET /api/rates` returns the server's rates. Binds to loopback only; there is no auth.

Server rates come from `NANNY_PAYROLL_RATES=/path/rates.json` (same format as the CLI's `--rates-file`); the server refuses to start if the file is invalid. A `rates` object in a request replaces the server's rates for that request, and any field it omits uses the 2026 default, not the server's file.

**htmx demo:** open http://127.0.0.1:3000/htmx. The form posts to `POST /htmx/calc` (form-encoded) and the server returns an HTML fragment that htmx swaps into the page; results update as you type. htmx 2.0.4 is vendored in `crates/server/static/htmx.min.js` (0BSD), so it works offline. Validation errors come back as a 200 with an error fragment, because htmx does not swap 4xx responses by default.

## Example Output

`cargo run -p nanny_payroll_cli -- calc --rate 30 --hours 40 --frequency weekly`:

```
=== Nanny Payroll Calculation (San Diego, CA - 2026) ===
Period gross: $1200.00
...

--- Employee withholdings ---
Social Security (6.2%):           $74.40
Medicare (1.45%):                 $17.40
CA SDI (1.3%):                    $15.60
Total withheld:                   $107.40
Net pay:                          $1092.60

--- Employer liabilities ---
SS (6.2% match):                  $74.40
Medicare (1.45% match):           $17.40
FUTA (2.1% on first $7,000):      $25.20
CA SUI (3.4% on first $7,000):    $40.80
CA ETT (0.1% on first $7,000):    $1.20
Total employer taxes:             $159.00

Total employer cost:              $1359.00
```

## Development

- `cargo test`
- `cargo run -p nanny_payroll_cli -- ...`
- Edit default payroll rates in `crates/core/src/rates.rs` (each field cites its source); income tax brackets in `crates/core/src/lib.rs`
- The income tax estimate is intentionally simple. For production payroll use real tables or a service.

## Future / TODO (not implemented)

- Full percentage method + exact withholding tables
- Multiple periods / year simulation
- W-4 style inputs (dependents, extra withholding, etc.)
- Export to CSV / paystub text
- Live-in nanny rules, meals/lodging valuation

## Sources

- IRS Publication 926 (2026) Household Employer's Tax Guide
- EDD DE 8829 Household Employer's Guide 2026
- EDD rates & withholding schedules
- IRS Rev. Proc. / CRS federal brackets 2026
- DOL final 2026 FUTA credit reductions (California 1.5%), https://oui.doleta.gov/unemploy/futa_credit.asp; EDD DE 202 (2026) lists FUTA at 2.1%

Pull requests welcome for accuracy improvements (with citations).