//! Payroll tax rates and wage bases, kept as data so they can be overridden
//! without a code change (new year, EDD-assigned SUI rate, FUTA credit reduction).
//!
//! `Rates::default()` is the 2026 San Diego / California household-employer set.
//! Overrides are partial: any field missing from a JSON rates file keeps its 2026 default.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rates {
    /// Social Security, each side. IRS Pub 926 (2026).
    pub ss_rate: f64,
    /// Social Security wage base. $184,500 for 2026.
    pub ss_wage_base: f64,
    /// Medicare, each side, uncapped.
    pub medicare_rate: f64,
    /// Additional Medicare, employee only, on wages over the threshold.
    pub addl_medicare_rate: f64,
    /// Withholding threshold for Additional Medicare ($200k regardless of filing status).
    pub addl_medicare_threshold: f64,
    /// CA SDI, employee, uncapped since 2024. EDD DE 202 (2026).
    pub sdi_rate: f64,
    /// Gross FUTA rate before the state credit.
    pub futa_rate: f64,
    /// Maximum FUTA credit for paying state UI.
    pub futa_max_credit: f64,
    /// FUTA credit reduction for states with unpaid federal UI loans.
    /// California 2026: 1.5% (DOL final list, Nov 10, 2026). Set to 0 for a state with full credit.
    pub futa_credit_reduction: f64,
    /// FUTA wage base.
    pub futa_wage_base: f64,
    /// CA unemployment insurance. 3.4% is the new-employer rate; the EDD assigns
    /// your actual rate each year on the DE 2088 notice.
    pub sui_rate: f64,
    /// CA Employment Training Tax.
    pub ett_rate: f64,
    /// CA UI/ETT wage base.
    pub ca_ui_wage_base: f64,
}

impl Default for Rates {
    fn default() -> Self {
        Rates {
            ss_rate: 0.062,
            ss_wage_base: 184_500.0,
            medicare_rate: 0.0145,
            addl_medicare_rate: 0.009,
            addl_medicare_threshold: 200_000.0,
            sdi_rate: 0.013,
            futa_rate: 0.06,
            futa_max_credit: 0.054,
            futa_credit_reduction: 0.015,
            futa_wage_base: 7_000.0,
            sui_rate: 0.034,
            ett_rate: 0.001,
            ca_ui_wage_base: 7_000.0,
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct RatesError(pub String);

impl fmt::Display for RatesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RatesError {}

impl Rates {
    /// FUTA rate actually owed: gross rate minus (max credit - credit reduction).
    pub fn futa_effective_rate(&self) -> f64 {
        self.futa_rate - (self.futa_max_credit - self.futa_credit_reduction)
    }

    /// Rates must be fractions in [0, 1] (0.062, not 6.2); bases finite and non-negative.
    pub fn validate(&self) -> Result<(), RatesError> {
        let rates = [
            ("ss_rate", self.ss_rate),
            ("medicare_rate", self.medicare_rate),
            ("addl_medicare_rate", self.addl_medicare_rate),
            ("sdi_rate", self.sdi_rate),
            ("futa_rate", self.futa_rate),
            ("futa_max_credit", self.futa_max_credit),
            ("futa_credit_reduction", self.futa_credit_reduction),
            ("sui_rate", self.sui_rate),
            ("ett_rate", self.ett_rate),
        ];
        for (name, v) in rates {
            if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                return Err(RatesError(format!(
                    "{name} must be a fraction between 0 and 1 (e.g. 0.062 for 6.2%), got {v}"
                )));
            }
        }
        let bases = [
            ("ss_wage_base", self.ss_wage_base),
            ("addl_medicare_threshold", self.addl_medicare_threshold),
            ("futa_wage_base", self.futa_wage_base),
            ("ca_ui_wage_base", self.ca_ui_wage_base),
        ];
        for (name, v) in bases {
            if !v.is_finite() || v < 0.0 {
                return Err(RatesError(format!("{name} must be a non-negative number, got {v}")));
            }
        }
        if self.futa_max_credit > self.futa_rate {
            return Err(RatesError("futa_max_credit cannot exceed futa_rate".into()));
        }
        if self.futa_credit_reduction > self.futa_max_credit {
            return Err(RatesError(
                "futa_credit_reduction cannot exceed futa_max_credit".into(),
            ));
        }
        Ok(())
    }
}

/// Format a fraction as a percent label: 0.062 -> "6.2%", 0.021 -> "2.1%".
pub fn pct(rate: f64) -> String {
    format!("{}%", (rate * 100.0 * 10_000.0).round() / 10_000.0)
}

/// Format a dollar base without cents: 7000.0 -> "$7,000".
pub fn dollars(amount: f64) -> String {
    let n = amount.round() as u64;
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + 1);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn california_2026_futa_is_2_1_percent() {
        let r = Rates::default();
        assert!((r.futa_effective_rate() - 0.021).abs() < 1e-12);
        assert!((r.futa_effective_rate() * r.futa_wage_base - 147.0).abs() < 1e-9);
    }

    #[test]
    fn full_credit_state_is_0_6_percent() {
        let r = Rates { futa_credit_reduction: 0.0, ..Rates::default() };
        assert!((r.futa_effective_rate() - 0.006).abs() < 1e-12);
    }

    #[test]
    fn partial_json_keeps_other_defaults() {
        let r: Rates = serde_json::from_str(r#"{"sui_rate":0.027}"#).unwrap();
        assert_eq!(r.sui_rate, 0.027);
        assert_eq!(r.futa_credit_reduction, Rates::default().futa_credit_reduction);
    }

    #[test]
    fn unknown_field_is_rejected() {
        assert!(serde_json::from_str::<Rates>(r#"{"sui":0.027}"#).is_err());
    }

    #[test]
    fn rejects_percent_written_as_whole_number() {
        let r = Rates { sui_rate: 3.4, ..Rates::default() };
        assert!(r.validate().unwrap_err().0.contains("sui_rate"));
        let r = Rates { futa_credit_reduction: 0.06, ..Rates::default() };
        assert!(r.validate().is_err());
    }

    #[test]
    fn labels() {
        assert_eq!(pct(0.062), "6.2%");
        assert_eq!(pct(0.0145), "1.45%");
        assert_eq!(pct(Rates::default().futa_effective_rate()), "2.1%");
        assert_eq!(dollars(7_000.0), "$7,000");
        assert_eq!(dollars(184_500.0), "$184,500");
    }
}
