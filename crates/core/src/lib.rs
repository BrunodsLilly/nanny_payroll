//! Nanny payroll calculator for San Diego, CA (2026 rates).
//!
//! Computes mandatory payroll taxes for household employers (nannies).
//! - FICA (SS + Medicare) split employee/employer with wage base
//! - CA SDI (employee, uncapped)
//! - CA SUI + ETT (employer, on first $7k)
//! - FUTA (employer, effective 0.6% on first $7k)
//! - Estimated FIT and CA PIT using annualized bracket method (approximation)
//!
//! IMPORTANT: 
//! - Federal income tax withholding is OPTIONAL for household employers unless employee requests it via W-4.
//! - Use official IRS Pub 15-T and CA EDD withholding schedules (Method A/B) for exact withholding amounts.
//! - This is an estimation tool. Not tax, legal, or payroll advice. Verify rates annually. Consult a tax professional or payroll service.
//! - San Diego has no additional local income tax withholding for household employees.
//!
//! Sources (as of research Oct 2026):
//! - IRS Pub 926 (2026): SS base $184,500, FICA rates, $3k threshold, FUTA $7k @0.6% eff.
//! - EDD: SDI 1.3% uncapped 2026, new employer UI 3.4% + ETT 0.1% on $7k.
//! - Federal brackets: IRS Rev Proc via CRS report 2026.
//! - CA brackets: approximate from public summaries (use EDD 26meth*.pdf for production withholding).

use serde::{Deserialize, Serialize};
use std::fmt;

mod request;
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
}

impl fmt::Display for PayrollResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Gross pay:              ${:.2}", self.gross)?;
        writeln!(f, "\n--- Employee withholdings ---")?;
        writeln!(f, "Social Security (6.2%): ${:.2}", self.ss_withheld)?;
        writeln!(f, "Medicare (1.45%):       ${:.2}", self.medicare_withheld)?;
        if self.addl_medicare_withheld > 0.0 {
            writeln!(f, "Add'l Medicare (0.9%):  ${:.2}", self.addl_medicare_withheld)?;
        }
        writeln!(f, "CA SDI (1.3%):          ${:.2}", self.sdi_withheld)?;
        if self.estimated_fed_income_tax > 0.0 || self.estimated_ca_income_tax > 0.0 {
            writeln!(f, "Est. Fed income tax:    ${:.2}", self.estimated_fed_income_tax)?;
            writeln!(f, "Est. CA income tax:     ${:.2}", self.estimated_ca_income_tax)?;
        }
        writeln!(f, "Total withheld:         ${:.2}", self.total_employee_withholdings)?;
        writeln!(f, "Net pay:                ${:.2}", self.net_pay)?;
        writeln!(f, "\n--- Employer liabilities ---")?;
        writeln!(f, "SS (6.2% match):        ${:.2}", self.ss_employer)?;
        writeln!(f, "Medicare (1.45% match): ${:.2}", self.medicare_employer)?;
        writeln!(f, "FUTA (0.6% on first $7k): ${:.2}", self.futa)?;
        writeln!(f, "CA SUI (3.4% on first $7k): ${:.2}", self.sui)?;
        writeln!(f, "CA ETT (0.1% on first $7k): ${:.2}", self.ett)?;
        writeln!(f, "Total employer taxes:   ${:.2}", self.total_employer_taxes)?;
        writeln!(f, "\nTotal employer cost:    ${:.2}", self.total_employer_cost)
    }
}

// ================== 2026 RATES (San Diego / CA household employer) ==================

const SS_EMPLOYEE_RATE: f64 = 0.062;
const SS_EMPLOYER_RATE: f64 = 0.062;
const MEDICARE_RATE: f64 = 0.0145;
const ADDL_MEDICARE_RATE: f64 = 0.009;
const SS_WAGE_BASE: f64 = 184_500.0;

const SDI_RATE: f64 = 0.013; // CA employee, uncapped 2026

// Employer side (new employer rates)
const FUTA_EFFECTIVE_RATE: f64 = 0.006; // after state credit

const SUI_RATE: f64 = 0.034; // CA new employer
const ETT_RATE: f64 = 0.001;
const CA_WAGE_BASE: f64 = 7_000.0; // for UI/ETT/FUTA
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

/// Calculate SS portion subject to tax this period (respects wage base).
fn calc_ss_this_period(gross: f64, ytd_before: f64) -> f64 {
    let ytd_total = ytd_before + gross;
    if ytd_before >= SS_WAGE_BASE {
        0.0
    } else if ytd_total > SS_WAGE_BASE {
        (SS_WAGE_BASE - ytd_before).max(0.0)
    } else {
        gross
    }
}

/// Main calculation entry point.
pub fn calculate(input: &PayrollInput) -> PayrollResult {
    let gross = input.gross_pay.max(0.0);
    let ytd = input.ytd_gross_before.max(0.0);
    let periods = input.pay_frequency.periods_per_year();

    // === FICA - Social Security ===
    let ss_taxable = calc_ss_this_period(gross, ytd);
    let ss_withheld = ss_taxable * SS_EMPLOYEE_RATE;
    let ss_employer = ss_taxable * SS_EMPLOYER_RATE;

    // === Medicare (uncapped) + Add'l (employee only, over $200k) ===
    let medicare_withheld = gross * MEDICARE_RATE;
    let medicare_employer = gross * MEDICARE_RATE;

    // Add'l Medicare starts at $200k YTD (single threshold used; MFJ is $250k but simplified)
    let ytd_total = ytd + gross;
    let prev_ytd = ytd;
    let addl_threshold = 200_000.0;
    let addl_taxable = if prev_ytd >= addl_threshold {
        gross
    } else if ytd_total > addl_threshold {
        ytd_total - addl_threshold
    } else {
        0.0
    };
    let addl_medicare_withheld = addl_taxable * ADDL_MEDICARE_RATE;

    // === CA SDI (uncapped since 2024) ===
    let sdi_withheld = gross * SDI_RATE;

    // === Employer unemployment taxes (FUTA / SUI / ETT) on first $7k YTD ===
    let ui_taxable = if ytd >= CA_WAGE_BASE {
        0.0
    } else {
        let remaining = (CA_WAGE_BASE - ytd).max(0.0);
        gross.min(remaining)
    };
    let futa = ui_taxable * FUTA_EFFECTIVE_RATE;
    let sui = ui_taxable * SUI_RATE;
    let ett = ui_taxable * ETT_RATE;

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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_weekly_no_ytd() {
        let input = PayrollInput {
            gross_pay: 1000.0,
            ytd_gross_before: 0.0,
            filing_status: FilingStatus::Single,
            pay_frequency: PayFrequency::Weekly,
            include_income_tax_estimates: false,
        };
        let r = calculate(&input);
        assert!((r.ss_withheld - 62.0).abs() < 0.01);
        assert!((r.sdi_withheld - 13.0).abs() < 0.01);
        assert!((r.ss_employer - 62.0).abs() < 0.01);
        assert!(r.futa > 0.0); // first dollars
        assert_eq!(r.gross, 1000.0);
    }

    #[test]
    fn ss_cap_respected() {
        let input = PayrollInput {
            gross_pay: 5000.0,
            ytd_gross_before: 183_000.0,
            filing_status: FilingStatus::Single,
            pay_frequency: PayFrequency::Weekly,
            include_income_tax_estimates: false,
        };
        let r = calculate(&input);
        // only 1,500 of the 5k is under base
        assert!((r.ss_withheld - 1500.0 * 0.062).abs() < 0.01);
        assert!((r.ss_employer - 1500.0 * 0.062).abs() < 0.01);
    }
}