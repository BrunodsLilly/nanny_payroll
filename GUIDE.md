# Contributor guide (read offline)

Orientation for working on `nanny_payroll` without internet. Everything here refers to code in the repo; names are given instead of line numbers so it stays valid as files change.

## 1. What the project does

Given one pay period's gross wages (plus year-to-date wages), compute:

- what is **withheld from the nanny** (employee side), and the resulting net pay
- what the **employer owes on top** (employer side), and the total cost of the period

Scope: a household employer in San Diego, CA. Tax year 2026. San Diego has no local payroll or income tax, so there is no local layer in the code. That is deliberate, not an omission.

## 2. Layout

```
Cargo.toml                   workspace root (shared version/edition/deps)
crates/core/src/lib.rs       ALL domain logic: rates, brackets, types, calculate(), tests
crates/core/src/request.rs  PayRequest: validation + hourly-to-gross, shared by every front end
crates/cli/src/main.rs      CLI only: clap args -> PayRequest -> print
crates/server/src/main.rs   axum routes: / (fetch page), /api/calc (JSON), /htmx, /htmx/calc (HTML fragment)
crates/server/src/htmx.rs   form parsing + HTML fragment rendering for htmx
crates/server/static/        index.html (fetch), htmx.html (htmx demo), vendored htmx.min.js; all embedded in the binary
README.md         user-facing usage and disclaimers
GUIDE.md          this file
```

The split is the main pattern: **`lib.rs` knows nothing about the CLI and `main.rs` knows nothing about tax rules.** Keep it that way. A new tax rule goes in `lib.rs`; a new flag goes in `main.rs`.

## 3. Data flow

```
CLI args --(run_calc)--> PayrollInput --(calculate)--> PayrollResult --(Display)--> stdout
```

1. `run_calc` in `main.rs` turns `--rate/--hours/--overtime-hours` (OT at 1.5x) or `--gross` into one gross number.
2. It builds a `PayrollInput { gross_pay, ytd_gross_before, filing_status, pay_frequency, include_income_tax_estimates }`.
3. `calculate(&PayrollInput) -> PayrollResult` is a pure function. No I/O, no globals, no state between calls.
4. `PayrollResult` implements `Display`; the CLI just prints it.

## 4. Patterns to follow

**Pure function, caller owns state.** `calculate` never remembers prior periods. The caller passes `ytd_gross_before`. To simulate a year, loop and add each `gross` to YTD yourself. Don't add hidden state inside the library.

**Rates are `const`s at the top of the rates section in `lib.rs`**, named `<THING>_RATE`, `<THING>_WAGE_BASE`, etc. Brackets are `const &[(upper_limit, rate)]` slices, last upper limit `f64::INFINITY`. Annual changes should be edits to those constants and nothing else.

**Wage-base caps use the YTD-before / YTD-after pattern.** For any capped tax: if `ytd_before >= base` the taxable amount is 0; else if `ytd_before + gross > base` it's `base - ytd_before`; else it's `gross`. See `calc_ss_this_period` and the `ui_taxable` block in `calculate`. Reuse this shape for any new capped tax.

**Employee vs employer fields are separate in `PayrollResult`.** Totals are derived at the end of `calculate`: `total_employee_withholdings`, `net_pay`, `total_employer_taxes`, `total_employer_cost`. If you add a tax, add its field, then add it to the right total and to `Display`.

**Options are explicit enums** (`FilingStatus`, `PayFrequency`) in the lib, with mirror `ValueEnum` enums plus `From` impls in `main.rs`. New variant = update both, and the `match`es in the lib will fail to compile until you handle it. That is the intended safety net.

## 5. Which numbers are exact and which are estimates

| Item | Status |
|---|---|
| Social Security 6.2% each side, $184,500 base | Exact per IRS Pub 926 (2026) |
| Medicare 1.45% each side | Exact |
| Additional Medicare 0.9% over $200k | Employee only; uses the $200k threshold for every filing status |
| CA SDI 1.3%, uncapped | Exact per EDD |
| FUTA 0.6% effective on first $7,000 | Exact only if the state gets full credit |
| CA SUI 3.4% + ETT 0.1% on first $7,000 | New-employer rate. Experienced employers have a different SUI rate |
| Federal income tax | **Rough estimate**, and optional for household employers |
| CA income tax | **Rough estimate** |

Income tax is behind `include_income_tax_estimates` (default off) because a household employer only withholds federal income tax if the employee asks via Form W-4.

## 6. Known gaps (good tasks to work on)

These are real issues in the current code, found while writing this guide. Roughly in priority order.

1. **Income tax estimate is annualized wrong.** `estimate_period_income_tax` computes `(ytd_before + period_gross) * periods`. It should annualize this period's pay (`period_gross * periods`), not YTD plus pay. The result is inflated as the year progresses. It also has an arbitrary `period_gross * 0.35` cap. Fix this first; add a test with a known answer.
2. **CA brackets are not 2026.** `CA_BRACKETS_SINGLE` / `CA_BRACKETS_MFJ` use figures from a source labeled 2023, and `CA_STD_DED_*` are approximations. Federal brackets and standard deductions are 2026 and sourced from the CRS report (IRS Rev. Proc. 2025-32). Replace the CA numbers from the EDD 2026 Method B tables (`26methb.pdf`) when online.
3. **Thresholds are not enforced.** Social Security and Medicare apply only once a nanny has $3,000+ in cash wages in the year; FUTA applies only with $1,000+ in some quarter. The code always withholds FICA and charges FUTA. Needs a design decision: refund/adjust retroactively, or flag it in the output.
4. **FUTA and CA UI share one `CA_WAGE_BASE` constant.** Both are $7,000 today but are separate legal limits. Split them.
5. **Overtime is a flat 1.5x on `--overtime-hours`.** California's daily overtime rules for domestic workers are not modeled.
6. **No Head of Household** status. Only Single and MFJ.
7. **Additional Medicare threshold** is $200k for withholding regardless of status. That is correct for withholding purposes, so this one is probably fine; verify before changing it.
8. **Floating point (`f64`) for money.** Fine for estimates, wrong for anything that needs to reconcile to the cent. Options: integer cents, or `rust_decimal`. The latter needs a crate download, so do it when you have a connection.
9. **No rounding policy.** Values are rounded only at display time, so printed lines may not sum exactly.
10. **Test coverage is thin.** Only two tests exist (`basic_weekly_no_ytd`, `ss_cap_respected`). Missing: the UI/FUTA cap crossing mid-period, Additional Medicare crossing $200k, zero or negative gross, each pay frequency, and both filing statuses.

## 7. Working offline

- `cargo build`, `cargo test`, `cargo run -p nanny_payroll_cli -- ...` all work offline. All dependencies (clap, axum, tokio, serde) are already cached. Server: `cargo run -p nanny_payroll_server`, then open http://127.0.0.1:3000 (override with `PORT`).
- `cargo doc --open` works offline and renders the `///` comments.
- Useful loop:

```bash
cargo test                       # fast, run after every change
cargo run -p nanny_payroll_cli -- calc --rate 30 --hours 40 --frequency weekly
cargo run -p nanny_payroll_cli -- calc --gross 3000 --ytd 182000      # exercises the SS cap
cargo run -p nanny_payroll_cli -- calc --gross 1200 --include-income-tax-estimates
cargo clippy                     # if installed
```

- The official sources can't be checked offline. Facts that are not in the repo are in the README's Sources section. When you change a rate, add a comment with where it came from and the date.

## 8. Adding a test

Tests live in `#[cfg(test)] mod tests` at the bottom of `lib.rs`. Pattern: build a `PayrollInput`, call `calculate`, compare floats with a tolerance (`(a - b).abs() < 0.01`). Work out the expected number by hand first, not by running the code and pasting its output. A test that copies the output proves nothing.

Example for the Additional Medicare crossing:

```rust
#[test]
fn addl_medicare_only_on_excess_over_200k() {
    let r = calculate(&PayrollInput {
        gross_pay: 5_000.0,
        ytd_gross_before: 198_000.0,
        filing_status: FilingStatus::Single,
        pay_frequency: PayFrequency::Weekly,
        include_income_tax_estimates: false,
    });
    // Only $3,000 is over $200k: 3000 * 0.009 = 27.00
    assert!((r.addl_medicare_withheld - 27.0).abs() < 0.01);
}
```

## 9. Disclaimer to keep in mind

This is an estimation tool, not payroll or tax advice. Real withholding comes from IRS Pub 15-T and the California EDD schedules. Any change that makes a number look more authoritative than it is (for example, labeling an estimate "exact") should be rejected in review.
