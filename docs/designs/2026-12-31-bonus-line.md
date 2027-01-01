# Brief: nanny_payroll, a bonus line on a pay week

Date: 2026-12-31. Repo: BrunodsLilly/nanny_payroll (from `origin/master` = 53caea5). Size: substantial (domain, app, document, render, archive-files and web change; the CLI only has to compile), though each edit is small.

## Goal
The owner can add a bonus to a pay week. It is taxed as wages with that week's pay, shows on its own line on every pay slip, and flows into year totals and the W-2. It never counts as hours or overtime.

## Tax rule (one method, no choice in the UI)
Add the bonus to the week's gross, then calculate every tax on the total as one weekly paycheck. That is what `calculate` in `crates/domain/src/pay.rs` already does with `gross`, so no new tax code is needed.
- Federal: IRS Pub 15 section 7, method 1b, bonus paid with regular wages: https://www.irs.gov/publications/p15
- California: total of both, as a single payment for the period, when paid together (EDD DE 231PS, page 1): https://edd.ca.gov/siteassets/files/pdf_pub_ctr/de231ps.pdf
- A bonus with no regular pay that week needs a different calculation (add to the last regular paycheck, or flat rates). Out of scope: such a week is refused.
- Overtime: a discretionary bonus or gift for good service, not measured by hours, stays out of the regular rate (https://www.dir.ca.gov/dlse/faq_overtime.htm). Only that kind is supported; the form says so.

## Plan
1. Domain, `pay.rs`: `WeekInput.bonus: Cents` (the struct is already `#[serde(default)]`; add it to `Default`). `PayResult.bonus_pay: Cents` with `#[serde(default)]`. `gross = regular + overtime + sick + bonus`. Nothing else in `calculate` changes.
2. Domain, `run.rs` `validate`: keep the `NothingToPay` rule as it is (a bonus alone is refused); add `DomainError::NegativeBonus` for a bonus below zero, message "The bonus can't be less than zero." `NothingToPay` is checked first and its message becomes "Enter the hours worked or sick hours used. A bonus is paid with a week's pay." only when a bonus was entered; otherwise it is unchanged. Backup restore does not call `validate` today and stays that way.
3. Pay form, `crates/adapters/web/src/views.rs` `run_form` and `forms.rs` `week`: optional field `bonus`, label "Bonus before taxes (optional)", placed after "Paid sick hours used", with short help: "A thank-you gift, not promised for hours worked. Taxed with this week's pay. If you send it separately, enter the total of both as the amount you sent." Empty means zero, and zero shows as empty. Editing a week shows its bonus.
4. Slips: a "Bonus" line after sick pay, only when above zero, in `crates/document/src/build.rs` `slip` (feeds HTML, PDF and the preview). No detail text on the line.
5. The nanny's page: `NannyDetail.bonus_pay` with `#[serde(default)]` in `crates/adapters/archive-files/src/nanny.rs`, and a "Bonus" row in `crates/adapters/web/src/cloud/view.rs` `mine_statement`.
6. CSV: optional `bonus` column in import (`crates/app/src/csv.rs`) and export (`crates/render/src/csv.rs`). Put it right after `sick_hours_used` in both `INPUT_COLUMNS` and `cells`: an existing test needs `note` directly before `gross`. No separate result column. Update the column list in the import help text in `views.rs` and in the header comment of `app/src/csv.rs`.
7. CLI: set `bonus` to zero where it builds a `WeekInput`; no new option.
8. One sentence in the README's description of the pay form.

`Totals`, `W2` and `W3` need no change: they sum `gross` and the tax fields.

## Done when (each is a test unless marked)
1. 2027 table, $25.00 an hour, 40 hours, $1,000.00 bonus, pay date 2027-01-08, SDI set to 1.4% (the settings default is 1.3%), 1 allowance, both income taxes on, no earlier wages: gross 2,000.00; Social Security 124.00; Medicare 29.00; SDI 28.00; federal 264.80; California 111.75; net 1,442.45.
2. In that week overtime hours, sick hours accrued and `flsa_overtime_premium` equal those of the same week with no bonus.
3. With bonus zero, every result equals today's: existing tests and golden files pass unedited (only CSV column-count checks, 25 to 26, and struct literals may change), and the 50,000-case parity script passes.
4. The $7,000 FUTA and UI bases count the bonus.
5. A bonus with no hours and no sick hours is refused; a negative bonus is refused, in the form and in CSV import.
6. A run saved before this change (JSON with no `bonus` or `bonus_pay`) loads with zero for both. So does a nanny index with no `bonus_pay` in its detail.
7. Backup export then import keeps the bonus. CSV export then import keeps it; a CSV with no `bonus` column still imports.
8. The bonus line appears on the web statement, the PDF and the nanny's page when above zero, and nowhere when zero.
9. The year's W-2 boxes 1, 3, 5 and 16 include the bonus; box 12 TT does not change.
10. Browser test (`e2e/site.test.mjs`): enter a bonus, see it in the preview and saved statement, edit the week, and it is still there. The file is one long flow with fixed totals, so use a fresh browser context or add this after the existing checks.
11. All checks in `.github/workflows/site.yml` pass, up to but not including deploy: run locally what can be, and the PR's CI run is green.

## Rules that must hold
- Domain-driven design with ports and adapters in the Cargo workspace; the pay rule lives in `nanny_domain`, and web and CLI only drive it.
- Smallest change: no new crate, port or dependency, no refactors, legacy crates (`crates/core`, `crates/cli`, `crates/server`) untouched. Integer cents only.
- Made-up names and amounts only, in code, tests, commits and the PR. Never open the owner's real backup.
- Backup format stays version 1.
- First commit is the acceptance tests (plus only the fields, the error variant and its message needed to compile). It is expected to fail. After that, expected values and what is checked change only with the owner's yes; fixing a broken selector or typo is fine if the PR says so.
- Work in a new worktree on branch `bonus-line`, open a PR to master, and stop. The owner merges; a merge deploys the live site.

## Before and after the merge (owner)
- Before saving any 2027 week: set CA SDI to 1.4% in Settings and check the UI rate. The app only warns.
- Never enter a bonus as extra hours.
- After the deploy: download a backup first. Then, on every device, close the app's other tabs and reload until the Bonus field shows on the pay form. The first reload can still show the old version (`site-src/sw.js` answers from its cache first). Do not save, delete, restore or sync in an old copy: it recomputes the whole year and would erase a bonus.

## Out of scope
Flat-rate withholding, bonus-only paychecks, a CLI option, protection against an old copy of the app (backup version stays 1; raising it would guard restores only), bonuses tied to hours or attendance, "gross up to a chosen take-home", and a separate bonus total on the year page.
