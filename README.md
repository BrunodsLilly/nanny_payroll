# nanny_payroll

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
cargo run -p nanny_payroll_cli -- calc --rate 27 --hours 40 --frequency weekly --rates-file rates.json
cargo run -p nanny_payroll_cli -- calc --rate 27 --hours 40 --frequency weekly --sui-rate 0.027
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