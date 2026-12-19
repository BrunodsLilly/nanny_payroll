# Brief: PDF downloads for nanny payroll, through a document model and a renderer port

Date: 2026-12-19. Owner: Bruno. Repo: `~/Code/nanny_payroll` (public GitHub repo `BrunodsLilly/nanny_payroll`), branch `pdf-downloads` cut from `master` at `de38fe2` (the Google Drive archive, live at https://brunodslilly.github.io/nanny_payroll/).
Status: approved to build (owner, Dec 19: "Yes. Yes", to the brief and to PDFs in Drive). Revised after a goldfish review (findings at the end).

Read first: `docs/designs/2026-12-18-static-site.md` and `docs/designs/2026-12-19-google-drive-archive.md` (the rules this builds on); `crates/domain/src/{summary,run,pay,money}.rs`; `crates/app/src/{service,ports}.rs`; `crates/app/tests/use_cases.rs`; `crates/render/src/{lib,html,csv}.rs` (today's statement and year markup); `crates/adapters/archive-files/src/lib.rs` and `tests/files_archive.rs` (`FilesArchive`, file layout); `crates/adapters/web/src/{lib,views,platform}.rs` (`platform::download(filename, text: &str, mime)` takes text only); `crates/adapters/web/tests/golden/{statement,year}.html`; `site-src/index.html` (the nav); `e2e/site.test.mjs`, `e2e/drive.test.mjs`, `e2e/package.json`; `.github/workflows/site.yml`; `scripts/build-site.sh`.

## Goal

The owner can download real PDF files from the app, on phone or laptop, with no server and no network call: each week's pay statement, the year summary, and a whole year's statements in one file. PDF is one more output format, not a new feature of the domain: the domain stays rich and knows nothing about HTML or PDF, and every format renders from one shared, format-neutral document, so a PDF can never show different figures or wording than the page.

Today the app has no PDF: the statement page's "Print or save as PDF" button (`crates/adapters/web/src/views.rs`) opens the browser's print dialog.

## Design (ports and adapters; every rule of the Dec 18 and Dec 19 designs still holds)

Layers, inside out:

1. **Domain (`nanny_domain`), unchanged.** Pay runs, results, totals and W-2 figures stay plain domain types. `Cents`, `Hours` and `Date` keep their `Display`, which stays the only formatter of money, hours and dates (`$1,234.56`, `-$5.00`, `32.5`, `2026-01-09`). `statement_ytd(runs, run)` stays here.
2. **Use cases and read models (`nanny_app`).**
   - New read models in `crates/app/src/report.rs`: `Statement { run: PayRun, profile: Profile, ytd: Totals }` and `YearReport { summary: YearSummary, statements: Vec<Statement> }` (statements in pay-date order, each with its own year-to-date from `statement_ytd`).
   - New async use cases on the existing `Payroll<R, S, C, G, A>`: `statement(&self, id) -> Result<Statement>` (missing id is `AppError::NotFound`, as `get` does) and `year_report(&self, year) -> Result<YearReport>` (a year with no runs gives empty statements).
   - **The `Archive` port changes** to take these read models: `save_statement(&Statement)` and `save_year(&YearReport)` (`save_backup` and `remove_statement` unchanged). `Payroll`'s private `archive_years` builds them. `FilesArchive` never calls `Payroll`.
3. **Document model, new crate `crates/document` (package `nanny_document`).** Format-neutral, rich enough that the HTML renderer can reproduce today's markup:
   - `Document { title: String, kind: Kind (Statement | Year | Statements), blocks: Vec<Block> }`. `title` never contains a person's name (it is "Pay statement 2026-01-09", "2026 summary", "Pay statements 2026").
   - Text is a list of runs: `Text(Vec<Run>)`, `Run { text, bold: bool }` (for "N hours available").
   - Blocks: `Heading { level: 2 | 3, text }`; `Facts(Vec<(label, Text)>)` (today's `dl.meta`); `Lines { rows }` (today's `table.slip`: label, optional small note, amount, row kind normal or total); `Grid { columns, rows, emphasize_last_column, scroll }` (today's `table.list` with header, an empty first header cell allowed, the "Year" column bold on normal rows and not on total rows); `Paragraph { text, styles: set of Muted | Small | Warning }`; `PageBreak`; `Slot(Name)` for driver-specific parts the document does not own (the statement's buttons, the year page's links to other years). Cells are `Cell { text, align: Left | Right }`; money cells are right-aligned.
   - Builders: `statement(&Statement) -> Document`, `year(&YearReport) -> Document`, `statements(&YearReport) -> Document` (one document, `PageBreak` between statements). All wording moves here, and with it the helpers `minus` (U+2212), `signed`, `hrs` and `pct` from `crates/render/src/html.rs`. Depends on `nanny_domain` and `nanny_app` only.
   - A `test_support` module behind a `test-support` feature builds synthetic years (for example 52 weeks with overtime, sick hours, notes and amounts sent), used by the tests of the renderers.
4. **Port `DocumentRenderer`** in `nanny_document`: `fn render(&self, doc: &Document) -> Rendered`, with `Rendered { bytes: Vec<u8>, mime: &'static str, extension: &'static str }`. Synchronous and pure (no I/O, no clock, no randomness): within one build the same document always gives the same bytes, so the Drive archive's content hash keeps skipping unchanged files.
5. **Adapters of that port:**
   - **HTML, `nanny_render`.** Exposes `html(&Document, slots) -> maud::Html` for in-page use (the web adapter fills the slots with its buttons and year links) and implements `DocumentRenderer` for archive files (self-contained page, no slots, as `statement_file`/`year_file` do today). The old `statement`, `year`, `slip`, `employer`, `row` functions go; `views.rs` keeps only what is page-only (the preview still uses the pay slip and employer tables, which also become `Lines` blocks built in `nanny_document`). `nanny_render::csv` stays.
   - **PDF, new crate `crates/adapters/render-pdf` (package `nanny_render_pdf`).** US Letter portrait; one embedded open-licensed font family (regular and bold); headings, facts, right-aligned money columns, total rows with a rule, small notes under labels, wrapped paragraphs, page breaks with the title repeated; slots render nothing. Every font is written with a ToUnicode map, so text can be extracted and searched. Metadata: title as above, no author, no creation date, no random id. A character the font lacks renders as a visible `?` and a test proves it. Pure Rust, no threads, no system fonts, no C code; compiles for `wasm32-unknown-unknown`.
   - **Font:** Noto Sans Regular and Bold (SIL OFL 1.1, https://github.com/notofonts/latin-greek-cyrillic), subset once to Basic Latin, Latin-1, Latin Extended-A and the symbols the app prints (`−` U+2212, `—`, `–`, `×`, `÷`, `•`, `…`, curly quotes, `$`), committed as `crates/adapters/render-pdf/fonts/NotoSans-{Regular,Bold}.subset.ttf` with `OFL.txt` and a `fonts/README.md` holding the exact subsetting command (fonttools `pyftsubset` run from a throwaway virtualenv under `target/`; nothing installed system-wide). If the spike shows another OFL family is smaller with the same coverage, it may be used; the README records which.
6. **Driving adapter (`nanny_web`).**
   - A "Downloads" page (`#/downloads`), linked in the nav in `site-src/index.html` (`mark_nav` in `lib.rs` already matches `#/<first part>`). For each year with runs: "Year summary (PDF)", "All pay statements (PDF, one file)", and "Pay runs (CSV)" (new: the year's runs through `nanny_render::csv::pay_runs`).
   - The statement page gets a "Download PDF" button next to "Print or save as PDF". This changes `golden/statement.html` by exactly that button; the diff is shown to Bruno with the work.
   - `platform::download_bytes(filename, bytes: &[u8], mime)`, built with a `js_sys::Uint8Array`; the text `download` stays.
   - File names: `Pay statement <pay date> <run id>.pdf`, `Year summary <year>.pdf`, `Pay statements <year>.pdf`, `Pay runs <year>.csv`, made by the web adapter from the read models (same pattern as `nanny_archive_files::layout`).
   - `sw.js` and the CSP do not change (downloads are blob URLs made in the page; the PDF code is inside the existing wasm).
7. **Drive archive: PDFs too (Bruno said yes).** `FilesArchive` takes a second renderer (`FilesArchive<B, H: DocumentRenderer, P: DocumentRenderer>`, never depending on the PDF crate directly) and also writes `<year>/Pay statements/<pay date> <run id>.pdf` (key `statement-pdf/<run id>`) and `<year>/Year summary <year>.pdf` (key `year/<y>/summary-pdf`), removing the statement PDF with its run.

## Order of work

1. **Pin today's HTML.** Before touching `crates/render`, capture extra goldens from `de38fe2` with synthetic data for the cases the two goldens miss: amount sent that differs from net, a note, empty names ("(set in Settings)"), withholding off, 1 and 2 allowances, and the preview tables. Same method as the existing goldens (a test in `crates/adapters/web/src/views.rs`).
2. **Read models and the `Archive` port change** (`nanny_app`, `nanny_archive_files`, web wiring), with use-case tests.
3. **`nanny_document` and the HTML renderer.** All goldens pass byte for byte (except the later "Download PDF" button).
4. **PDF spike, then `nanny_render_pdf`.** Try krilla first (high level, built on `pdf-writer`, used by Typst, `#![forbid(unsafe_code)]`; default features `raster-images` and `simple-text`, to be turned off except what text needs: https://github.com/LaurenzV/krilla, https://docs.rs/crate/krilla/latest). Fall back to `pdf-writer` (low level, Typst project: https://docs.rs/pdf-writer) if krilla fails a criterion; `printpdf` (https://docs.rs/crate/printpdf/latest) only if both fail. Criteria: builds and runs on `wasm32-unknown-unknown`; byte-identical output for the same input within one build; every character in the font list renders and extracts; `site/pkg/nanny_web_bg.wasm` grows by at most 600,000 bytes raw over the baseline of 981,519 bytes; MIT/Apache code and OFL font. Record the numbers under "Spike results" in this file. If no candidate passes, stop and report to the lead before building further.
5. **Web:** Downloads page, button, bytes download.
6. **Tests, CI, docs** (below).

## Spike results (Dec 19)

Measured on `site/pkg/nanny_web_bg.wasm` (raw bytes, `./scripts/build-site.sh`, release profile `opt-level = "s"`, LTO, no `wasm-opt`). Baseline after steps 1 to 3: 1,010,377 bytes. Budget: at most 981,519 + 600,000 = 1,581,519 bytes.

| | krilla | pdf-writer (chosen) | printpdf |
|---|---|---|---|
| Version | 0.8.2 | 0.16.0, with skrifa 0.44.0 (character map, advance widths, metrics) and miniz_oxide 0.9.1 (deflate, fixed level 6) | not tried |
| Features | `default-features = false` (no `raster-images`, no `simple-text`/rustybuzz); glyphs mapped by the renderer through skrifa 0.42 | defaults; skrifa `std` only; miniz_oxide `with-alloc` only | |
| Native build and tests | yes; the 8 renderer tests passed (text extracted through krilla's ToUnicode maps) | yes; the same 8 tests pass | |
| `wasm32-unknown-unknown` | builds | builds; `cargo check -p nanny_render_pdf --target wasm32-unknown-unknown` passes | |
| Deterministic | yes (its file id is a hash of the content) | yes: byte-identical across renders and across renderer instances; no file id, no dates | |
| Every listed character renders and extracts; missing glyph is `?` | yes | yes | |
| `nanny_web_bg.wasm` | 3,394,242 bytes: +2,383,865 over the baseline, **over budget by 1,812,723** | **1,263,077 bytes: +252,700 over the baseline, +281,558 over 981,519; 318,442 under the budget** | |
| Licences | MIT or Apache-2.0 | pdf-writer and skrifa MIT or Apache-2.0; miniz_oxide MIT, Zlib or Apache-2.0; font OFL 1.1 | |

Why krilla failed: twiggy shows its reachable code, not data, is the weight: skrifa's outline, TrueType hinting, autohinting and CFF paths, `subsetter` with `write-fonts` (variable-font instancing), and krilla's own serializer and tagging. They hang off krilla's general font handling (Type 3, colour glyphs, variable fonts), so LTO cannot drop them even though this app only draws plain TrueType text.

How pdf-writer works here: each font is a Type 0 font (Identity-H) over the committed TrueType subset as `FontFile2`, with CIDs equal to glyph ids, a `W` array for all 340 glyphs and a ToUnicode CMap from the font's character map (the lowest character when several share a glyph). The whole 21 KB subset is embedded, deflated, in each file; no subsetting at run time. Content streams are deflated at level 6. The 1,263,077 bytes include the fonts (42,728 bytes raw), the Downloads page and the web wiring; `site-drive` is 1,263,126 bytes. Sample sizes with synthetic data: one statement 36,059 bytes, the year summary 36,974 bytes, 52 statements in one file 112,011 bytes.

Font: Noto Sans v2.015 (release `NotoSans-v2.015` of notofonts/latin-greek-cyrillic, https://github.com/notofonts/latin-greek-cyrillic/releases/download/NotoSans-v2.015/NotoSans-v2.015.zip), unhinted TTF, subset with fonttools 4.61.1 `pyftsubset` (command, coverage and hashes in `crates/adapters/render-pdf/fonts/README.md`): 21,392 bytes regular, 21,336 bold, 340 glyphs each.

## Done when

1. `nanny_app` has `Statement`, `YearReport`, `statement(id)` and `year_report(year)`, and the `Archive` port takes them; `crates/app/tests/use_cases.rs` covers both use cases (including `NotFound` and an empty year) and still asserts the archive calls each use case makes.
2. `nanny_document` unit tests check each builder's structure and figures against the domain on synthetic runs (overtime, sick hours, sent differs, note, empty names, withholding off).
3. The HTML renderer renders from documents; the old goldens and the new ones from step 1 pass byte for byte; the only golden change is the "Download PDF" button in `statement.html`.
4. `nanny_render_pdf` native tests: output starts with `%PDF-`; two renders of the same document are identical; text extracted with `lopdf` (dev-dependency; any MIT/Apache extractor is fine if `lopdf` cannot read the ToUnicode maps, but the test must fail loudly, never pass on empty text) contains the pay date, gross, each deduction, net, the year-to-date lines and the sick-leave line; a 52-week synthetic year renders one PDF with 52 statements (page count checked); the year summary has the four quarters and every W-2 box; a missing glyph shows as `?`.
5. `cargo check -p nanny_render_pdf --target wasm32-unknown-unknown` passes; the size of `site/pkg/nanny_web_bg.wasm` before and after is recorded here and stays within the spike's budget.
6. Web and e2e: `e2e/site.test.mjs` (in the workflow's `SITE=site-off` run and the default run) downloads the statement PDF, the year summary PDF, the year-of-statements PDF and the year CSV with Playwright's download event; checks each PDF starts with `%PDF-` and, with `pdfjs-dist` added to `e2e/package.json` as a dev dependency, that its text holds the pay date and net pay; checks the CSV holds the run. Still no request leaves the origin, no console errors, no CSP violations. `e2e/drive.test.mjs` still passes.
7. `nanny_archive_files` tests show the PDF keys written and removed with their run, and `e2e/drive.test.mjs` sees them uploaded.
8. CI and docs: `nanny_document` and `nanny_render_pdf` in `members`, `default-members` and `[workspace.dependencies]`; both added to the fmt list and the host clippy list in `.github/workflows/site.yml`, and `nanny_render_pdf` and `nanny_document` to the wasm clippy line. `cargo fmt --check`, both clippy lines with `-D warnings`, `cargo test`, `cargo test -p nanny_web --lib`, the three site builds the workflow makes (`site`, `site-off`, `site-drive`) and both e2e files pass locally. README gets a short "PDF downloads" section; the Dec 18 design notes PDF downloads; the Dec 19 Drive design's "Statements are self-contained HTML, not PDF, for now" gets a dated note pointing here.

## Rules that must hold

- Hexagonal: domain and app know no format; `nanny_document` knows no HTML or PDF; renderers depend inward; `FilesArchive` depends on the renderer port, not on a renderer crate; the web adapter only wires and downloads.
- Money is integer cents until the document model turns it into text, and only through `Cents::Display` and the helpers that move into `nanny_document`.
- No network calls for PDFs; the CSP and `sw.js` are unchanged.
- The repo is public: synthetic test data only; no real names, figures or employer details in code, tests, fixtures, goldens, PDFs saved by tests, screenshots or docs. The real backup in `~/Documents/Nanny payroll/` is never read by tests or copied into the repo.
- Renderers are deterministic within a build (no timestamps, no random ids, no names in metadata).
- Installing anything system-wide needs Bruno's yes; `npm install` in `e2e/` and a throwaway virtualenv under `target/` are fine. Build output stays in `target/`; when finished, `cargo clean`, and remove any Playwright browser binaries or `node_modules` added for the work.
- Work on branch `pdf-downloads`. Coding agents do not commit: the lead (Bruno's chief-of-staff session) reviews each agent's diff, re-runs the checks and commits locally. No push, merge or deploy without Bruno's yes.

## Decisions (owner, Dec 19)

1. Drive keeps PDFs next to the HTML: one PDF per statement plus the year summary PDF.

## Out of scope

Signing, password-protecting or emailing PDFs; W-2 or DE 9 forms; a server; the CLI adapter (it can use the same renderer later).

## Goldfish review (3 reviewers) and resolutions

About 40 findings across comprehension, critic and ready-check reviewers; all but one fixed above, one left to the owner.
- Fixed: the document model could not reproduce today's HTML (inline bold, heading levels, combined paragraph styles, two table kinds, emphasized column, driver slots) and now can; extra goldens are captured first because the two goldens miss several branches; the "Download PDF" button would break the statement golden, so that one diff is expected and shown; `FilesArchive` cannot call `Payroll`, so the `Archive` port takes the read models; `YearReport` carries each statement's year-to-date; money formatting has one home (`Cents::Display` plus the moved helpers); the font is named, subset and licensed, with a missing-glyph rule; the size budget is a raw byte count against a stated baseline; ToUnicode maps so text extraction works, and the test fails loudly on empty text; e2e PDF text read with `pdfjs-dist`; bytes download via `Uint8Array`; the nav file named; the CSV download is new, not reused; order of work and the spike's fail path stated; krilla's description corrected; CI package lists and site builds spelled out; who the lead is and that agents don't commit; the Drive design's "not PDF for now" gets a note.
- Owner: PDFs also go to Drive (yes, Dec 19).
