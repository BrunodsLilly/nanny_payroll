# nanny_payroll

Rust CLI + library for calculating nanny (household employee) payroll including withholdings and taxes for San Diego, California, using 2026 rates.

## Features

- Exact calculation of:
  - FICA (Social Security + Medicare) employee + employer shares with 2026 wage base
  - CA SDI (1.3% employee, uncapped)
  - Employer FUTA (0.6% effective), CA SUI (3.4% new), ETT (0.1%) on first $7,000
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
- Rates and brackets are hardcoded for 2026 and will change. Always verify with official sources.
- Household employers have specific filing: Schedule H (Form 1040), state EDD registration, quarterly/annual reports.
- Consult a CPA, payroll service (e.g. GTM, Poppins, etc.), or tax professional for your situation.

## 2026 Rates (hardcoded)

**Federal**
- Social Security wage base: $184,500
- SS: 6.2% employee + 6.2% employer
- Medicare: 1.45% each side (no cap)
- Additional Medicare Tax: 0.9% employee only (wages > $200k single)
- FUTA: 0.6% effective on first $7,000
- FICA filing threshold: $3,000 cash wages in the year

**California**
- SDI: 1.3% employee (uncapped)
- UI (SUI): 3.4% (new employers) on first $7,000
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

### Show rates

```bash
cargo run -p nanny_payroll_cli -- rates
```

### As a library

Add to your `Cargo.toml` and use `nanny_payroll::calculate`.

See `crates/core/src/lib.rs` for `PayrollInput`, `PayrollResult`, enums, etc. Front ends should go through `PayRequest` (`crates/core/src/request.rs`) so validation lives in one place.

### Web app

```bash
cargo run -p nanny_payroll_server   # http://127.0.0.1:3000, PORT=... to change
```

`POST /api/calc` takes the same fields as the CLI as JSON (`gross`, `rate`, `hours`, `overtime_hours`, `ytd`, `frequency`: `weekly|bi_weekly|semi_monthly|monthly`, `filing`: `single|married_filing_jointly`, `include_income_tax_estimates`). Binds to loopback only; there is no auth.

**htmx demo:** open http://127.0.0.1:3000/htmx. The form posts to `POST /htmx/calc` (form-encoded) and the server returns an HTML fragment that htmx swaps into the page; results update as you type. htmx 2.0.4 is vendored in `crates/server/static/htmx.min.js` (0BSD), so it works offline. Validation errors come back as a 200 with an error fragment, because htmx does not swap 4xx responses by default.

## Example Output

```
=== Nanny Payroll Calculation (San Diego, CA - 2026) ===
Period gross: $1200.00
...

Gross pay:              $1200.00

--- Employee withholdings ---
Social Security (6.2%): $74.40
...
Net pay:                $950.27

--- Employer liabilities ---
...
Total employer cost:    $1341.00
```

## Development

- `cargo test`
- `cargo run -p nanny_payroll_cli -- ...`
- Edit rates/brackets in `crates/core/src/lib.rs` (clearly documented with sources)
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

Pull requests welcome for accuracy improvements (with citations).