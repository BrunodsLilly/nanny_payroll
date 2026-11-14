//! Nanny payroll calculator for San Diego, CA (2026 rates).
//!
//! Computes mandatory payroll taxes for household employers (nannies).
//! - FICA (SS + Medicare) split employee/employer with wage base
//! - CA SDI (employee, uncapped)
//! - CA SUI + ETT (employer, on first $7k)
//! - FUTA (employer, on first $7k; California 2026 effective 2.1% after the 1.5% credit reduction)
//! - Estimated FIT and CA PIT using annualized bracket method (approximation)
//!
//! Payroll tax rates and wage bases are data (`Rates`, in `rates.rs`), defaulting to 2026
//! California and overridable per call, so a new year or an EDD-assigned SUI rate needs no code change.
//!
//! IMPORTANT:
//! - Federal income tax withholding is OPTIONAL for household employers unless employee requests it via W-4.
//! - Use official IRS Pub 15-T and CA EDD withholding schedules (Method A/B) for exact withholding amounts.
//! - This is an estimation tool. Not tax, legal, or payroll advice. Verify rates annually. Consult a tax professional or payroll service.
//! - San Diego has no additional local income tax withholding for household employees.
//!
//! Sources: see `rates.rs` field docs; federal brackets from IRS Rev Proc via CRS report 2026;
//! CA brackets approximate from public summaries (use EDD 26methb.pdf for production withholding).

use serde::{Deserialize, Serialize};
use std::fmt;

mod rates;
mod request;
pub use rates::{Rates, RatesError, dollars, pct};
pub use request::{PayRequest, RequestError};

/// Filing status for bracket calculations (affects std ded + bracket widths).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilingStatus {
    Single,
    MarriedFilingJointly,
    // HeadOfHousehold omitted for v1 simplicity; treat as Single or extend.
}

/// Pay frequency determines annualization factor for estimates and reporting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PayFrequency {
    Weekly,      // 52
    BiWeekly,    // 26
    SemiMonthly, // 24
    Monthly,     // 12
}

impl PayFrequency {
    pub fn periods_per_year(&self) -> u32 {
        match self {
            PayFrequency::Weekly => 52,
            PayFrequency::BiWeekly => 26,
            PayFrequency::SemiMonthly => 24,
            PayFrequency::Monthly => 12,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            PayFrequency::Weekly => "weekly",
            PayFrequency::BiWeekly => "bi-weekly",
            PayFrequency::SemiMonthly => "semi-monthly",
            PayFrequency::Monthly => "monthly",
        }
    }
}

/// Input for a single pay period calculation.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PayrollInput {
    /// Gross wages for this pay period (regular + OT at applicable rates).
    pub gross_pay: f64,
    /// Year-to-date gross wages BEFORE this period (for caps and progressive).
    pub ytd_gross_before: f64,
    pub filing_status: FilingStatus,
    pub pay_frequency: PayFrequency,
    /// If true, estimate and include income tax withholdings in the breakdown.
    /// (Default false because FIT is optional for household employers.)
    pub include_income_tax_estimates: bool,
    /// Payroll tax rates and wage bases; `Rates::default()` is 2026 California.
    pub rates: Rates,
}

/// Detailed breakdown of one pay period.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PayrollResult {
    pub gross: f64,

    // Employee withholdings (deducted from check)
    pub ss_withheld: f64,
    pub medicare_withheld: f64,
    pub addl_medicare_withheld: f64,
    pub sdi_withheld: f64,
    pub estimated_fed_income_tax: f64,
    pub estimated_ca_income_tax: f64,

    pub total_employee_withholdings: f64,
    pub net_pay: f64,

    // Employer liabilities (added cost)
    pub ss_employer: f64,
    pub medicare_employer: f64,
    pub futa: f64,
    pub sui: f64,
    pub ett: f64,

    pub total_employer_taxes: f64,
    pub total_employer_cost: f64, // gross + employer taxes

    /// Rates this result was computed with.
    pub rates: Rates,
}

impl fmt::Display for PayrollResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = &self.rates;
        let line = |f: &mut fmt::Formatter<'_>, label: String, v: f64| {
            writeln!(f, "{:<34}${:.2}", format!("{label}:"), v)
        };
        line(f, "Gross pay".into(), self.gross)?;
        writeln!(f, "\n--- Employee withholdings ---")?;
        line(f, format!("Social Security ({})", pct(r.ss_rate)), self.ss_withheld)?;
        line(f, format!("Medicare ({})", pct(r.medicare_rate)), self.medicare_withheld)?;
        if self.addl_medicare_withheld > 0.0 {
            line(f, format!("Add'l Medicare ({})", pct(r.addl_medicare_rate)), self.addl_medicare_withheld)?;
        }
        line(f, format!("CA SDI ({})", pct(r.sdi_rate)), self.sdi_withheld)?;
        if self.estimated_fed_income_tax > 0.0 || self.estimated_ca_income_tax > 0.0 {
            line(f, "Est. Fed income tax".into(), self.estimated_fed_income_tax)?;
            line(f, "Est. CA income tax".into(), self.estimated_ca_income_tax)?;
        }
        line(f, "Total withheld".into(), self.total_employee_withholdings)?;
        line(f, "Net pay".into(), self.net_pay)?;
        writeln!(f, "\n--- Employer liabilities ---")?;
        line(f, format!("SS ({} match)", pct(r.ss_rate)), self.ss_employer)?;
        line(f, format!("Medicare ({} match)", pct(r.medicare_rate)), self.medicare_employer)?;
        line(
            f,
            format!("FUTA ({} on first {})", pct(r.futa_effective_rate()), dollars(r.futa_wage_base)),
            self.futa,
        )?;
        line(f, format!("CA SUI ({} on first {})", pct(r.sui_rate), dollars(r.ca_ui_wage_base)), self.sui)?;
        line(f, format!("CA ETT ({} on first {})", pct(r.ett_rate), dollars(r.ca_ui_wage_base)), self.ett)?;
        line(f, "Total employer taxes".into(), self.total_employer_taxes)?;
        writeln!(f)?;
        line(f, "Total employer cost".into(), self.total_employer_cost)
    }
}

// ================== INCOME TAX ESTIMATE CONSTANTS ==================
// Payroll tax rates and wage bases live in `rates.rs` (configurable).

// Federal 2026 std deduction (approx for annualized estimate)
const FED_STD_DED_SINGLE: f64 = 16_100.0;
const FED_STD_DED_MFJ: f64 = 32_200.0;

// CA std deduction (approx, recent years ~5.3k/10.7k; indexed)
const CA_STD_DED_SINGLE: f64 = 5_500.0;
const CA_STD_DED_MFJ: f64 = 11_000.0;

// ================== BRACKETS ==================

/// (upper_limit, rate)  last upper is f64::INFINITY
type Bracket = (f64, f64);

const FED_BRACKETS_SINGLE: &[Bracket] = &[
    (12_400.0, 0.10),
    (50_400.0, 0.12),
    (105_700.0, 0.22),
    (201_775.0, 0.24),
    (256_225.0, 0.32),
    (640_600.0, 0.35),
    (f64::INFINITY, 0.37),
];

const FED_BRACKETS_MFJ: &[Bracket] = &[
    (24_800.0, 0.10),
    (100_800.0, 0.12),
    (211_400.0, 0.22),
    (403_550.0, 0.24),
    (512_450.0, 0.32),
    (768_700.0, 0.35),
    (f64::INFINITY, 0.37),
];

// Approximate CA 2026 brackets (single). Source: public summaries; verify with EDD 26methb.pdf
// These are annual taxable income brackets.
const CA_BRACKETS_SINGLE: &[Bracket] = &[
    (10_412.0, 0.01),
    (24_684.0, 0.02),
    (38_959.0, 0.04),
    (54_081.0, 0.06),
    (68_350.0, 0.08),
    (349_137.0, 0.093),
    (418_961.0, 0.103),
    (698_271.0, 0.113),
    (f64::INFINITY, 0.123),
];

const CA_BRACKETS_MFJ: &[Bracket] = &[
    (20_824.0, 0.01),
    (49_368.0, 0.02),
    (77_918.0, 0.04),
    (108_162.0, 0.06),
    (136_700.0, 0.08),
    (698_274.0, 0.093),
    (837_922.0, 0.103),
    (1_396_542.0, 0.113),
    (f64::INFINITY, 0.123),
];

fn std_ded_fed(status: FilingStatus) -> f64 {
    match status {
        FilingStatus::Single => FED_STD_DED_SINGLE,
        FilingStatus::MarriedFilingJointly => FED_STD_DED_MFJ,
    }
}

fn std_ded_ca(status: FilingStatus) -> f64 {
    match status {
        FilingStatus::Single => CA_STD_DED_SINGLE,
        FilingStatus::MarriedFilingJointly => CA_STD_DED_MFJ,
    }
}

fn fed_brackets(status: FilingStatus) -> &'static [Bracket] {
    match status {
        FilingStatus::Single => FED_BRACKETS_SINGLE,
        FilingStatus::MarriedFilingJointly => FED_BRACKETS_MFJ,
    }
}

fn ca_brackets(status: FilingStatus) -> &'static [Bracket] {
    match status {
        FilingStatus::Single => CA_BRACKETS_SINGLE,
        FilingStatus::MarriedFilingJointly => CA_BRACKETS_MFJ,
    }
}

/// Compute progressive tax on taxable income using brackets.
fn compute_progressive_tax(taxable: f64, brackets: &[Bracket]) -> f64 {
    if taxable <= 0.0 {
        return 0.0;
    }
    let mut tax = 0.0;
    let mut prev = 0.0;
    for &(upper, rate) in brackets {
        let segment = if taxable > upper { upper } else { taxable };
        if segment > prev {
            tax += (segment - prev) * rate;
            prev = upper;
        }
        if taxable <= upper {
            break;
        }
    }
    tax
}

/// Annualized estimate of income tax withholding for the period.
/// This is a SIMPLIFICATION. Real withholding uses IRS/EDD tables, W-4 details, etc.
fn estimate_period_income_tax(
    period_gross: f64,
    ytd_before: f64,
    periods: u32,
    std_ded: f64,
    brackets: &[Bracket],
) -> f64 {
    // Very rough annualized method
    let annualized = (ytd_before + period_gross) * periods as f64;
    let annualized_taxable = (annualized - std_ded).max(0.0);
    let annual_tax = compute_progressive_tax(annualized_taxable, brackets);
    // Simple: divide evenly (real is more front-loaded / table driven)
    let per_period = annual_tax / periods as f64;

    // Scale to this period's contribution (better than pure even split for high earners)
    // But for simplicity, return the per-period share.
    // Cap to not over-withhold silly amounts on small periods.
    per_period.min(period_gross * 0.35) // safety
}

/// Portion of this period's gross that falls under an annual wage base.
fn taxable_under_base(gross: f64, ytd_before: f64, base: f64) -> f64 {
    (base - ytd_before).clamp(0.0, gross)
}

/// Main calculation entry point.
pub fn calculate(input: &PayrollInput) -> PayrollResult {
    let r = &input.rates;
    let gross = input.gross_pay.max(0.0);
    let ytd = input.ytd_gross_before.max(0.0);
    let periods = input.pay_frequency.periods_per_year();

    // === FICA - Social Security ===
    let ss_taxable = taxable_under_base(gross, ytd, r.ss_wage_base);
    let ss_withheld = ss_taxable * r.ss_rate;
    let ss_employer = ss_taxable * r.ss_rate;

    // === Medicare (uncapped) + Add'l (employee only, over threshold) ===
    let medicare_withheld = gross * r.medicare_rate;
    let medicare_employer = gross * r.medicare_rate;
    let addl_taxable = gross - taxable_under_base(gross, ytd, r.addl_medicare_threshold);
    let addl_medicare_withheld = addl_taxable * r.addl_medicare_rate;

    // === CA SDI (uncapped since 2024) ===
    let sdi_withheld = gross * r.sdi_rate;

    // === Employer unemployment taxes; FUTA and CA UI have separate bases ===
    let futa = taxable_under_base(gross, ytd, r.futa_wage_base) * r.futa_effective_rate();
    let ui_taxable = taxable_under_base(gross, ytd, r.ca_ui_wage_base);
    let sui = ui_taxable * r.sui_rate;
    let ett = ui_taxable * r.ett_rate;

    // === Income tax estimates (optional) ===
    let (est_fed, est_ca) = if input.include_income_tax_estimates {
        let fed_ded = std_ded_fed(input.filing_status);
        let ca_ded = std_ded_ca(input.filing_status);
        let fed = estimate_period_income_tax(
            gross,
            ytd,
            periods,
            fed_ded,
            fed_brackets(input.filing_status),
        );
        let ca = estimate_period_income_tax(
            gross,
            ytd,
            periods,
            ca_ded,
            ca_brackets(input.filing_status),
        );
        (fed, ca)
    } else {
        (0.0, 0.0)
    };

    let total_employee = ss_withheld
        + medicare_withheld
        + addl_medicare_withheld
        + sdi_withheld
        + est_fed
        + est_ca;

    let net = gross - total_employee;

    let total_employer_taxes = ss_employer + medicare_employer + futa + sui + ett;
    let total_cost = gross + total_employer_taxes;

    PayrollResult {
        gross,
        ss_withheld,
        medicare_withheld,
        addl_medicare_withheld,
        sdi_withheld,
        estimated_fed_income_tax: est_fed,
        estimated_ca_income_tax: est_ca,
        total_employee_withholdings: total_employee,
        net_pay: net,
        ss_employer,
        medicare_employer,
        futa,
        sui,
        ett,
        total_employer_taxes,
        total_employer_cost: total_cost,
        rates: r.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(gross: f64, ytd: f64) -> PayrollInput {
        PayrollInput {
            gross_pay: gross,
            ytd_gross_before: ytd,
            filing_status: FilingStatus::Single,
            pay_frequency: PayFrequency::Weekly,
            include_income_tax_estimates: false,
            rates: Rates::default(),
        }
    }

    #[test]
    fn basic_weekly_no_ytd() {
        let r = calculate(&input(1000.0, 0.0));
        assert!((r.ss_withheld - 62.0).abs() < 0.01);
        assert!((r.sdi_withheld - 13.0).abs() < 0.01);
        assert!((r.ss_employer - 62.0).abs() < 0.01);
        assert_eq!(r.gross, 1000.0);
    }

    #[test]
    fn ss_cap_respected() {
        let r = calculate(&input(5000.0, 183_000.0));
        // only 1,500 of the 5k is under base
        assert!((r.ss_withheld - 1500.0 * 0.062).abs() < 0.01);
        assert!((r.ss_employer - 1500.0 * 0.062).abs() < 0.01);
    }

    /// California 2026: FUTA 2.1% (1.5% credit reduction) on the first $7,000 = $147/year,
    /// split correctly when a paycheck crosses the base.
    #[test]
    fn futa_and_ca_ui_cross_their_bases() {
        let r = calculate(&input(1080.0, 6_480.0)); // $520 left under both bases
        assert!((r.futa - 520.0 * 0.021).abs() < 1e-9);
        assert!((r.sui - 520.0 * 0.034).abs() < 1e-9);
        assert!((r.ett - 520.0 * 0.001).abs() < 1e-9);
        let after = calculate(&input(1080.0, 7_560.0));
        assert_eq!((after.futa, after.sui, after.ett), (0.0, 0.0, 0.0));
    }

    /// FUTA and CA UI bases are independent: raising one must not move the other.
    #[test]
    fn overridden_rates_are_used() {
        let mut i = input(1000.0, 7_000.0);
        i.rates = Rates {
            futa_credit_reduction: 0.0,
            sui_rate: 0.027,
            ca_ui_wage_base: 8_000.0,
            ..Rates::default()
        };
        let r = calculate(&i);
        assert_eq!(r.futa, 0.0); // FUTA base still $7,000
        assert!((r.sui - 1000.0 * 0.027).abs() < 1e-9);
        assert_eq!(r.rates.sui_rate, 0.027);
    }
}