//! User-facing request shared by every front end (CLI, HTTP server).
//!
//! Front ends parse their own input format into a [`PayRequest`]; this module
//! owns validation and the hourly-to-gross conversion so the rules live once.

use serde::{Deserialize, Serialize};
use std::fmt;

use crate::{FilingStatus, PayFrequency, PayrollInput, Rates, RatesError};

/// California daily/weekly overtime is not modeled; this is a flat multiplier.
const OVERTIME_MULTIPLIER: f64 = 1.5;

/// Either `gross` or `rate` + hours. `gross` wins if both are given.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PayRequest {
    pub gross: Option<f64>,
    pub rate: Option<f64>,
    pub hours: f64,
    pub overtime_hours: f64,
    pub ytd: f64,
    pub frequency: Option<PayFrequency>,
    pub filing: Option<FilingStatus>,
    pub include_income_tax_estimates: bool,
    /// Rate overrides. A JSON object may be partial; omitted fields use the 2026 defaults.
    pub rates: Option<Rates>,
}

#[derive(Debug, PartialEq)]
pub enum RequestError {
    MissingPay,
    NotFinite(&'static str),
    Negative(&'static str),
    NonPositiveGross,
    Rates(RatesError),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPay => write!(f, "provide either gross or rate with hours"),
            Self::NotFinite(n) => write!(f, "{n} must be a finite number"),
            Self::Negative(n) => write!(f, "{n} must not be negative"),
            Self::NonPositiveGross => write!(f, "gross pay must be positive"),
            Self::Rates(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for RequestError {}

fn check(name: &'static str, v: f64) -> Result<f64, RequestError> {
    if !v.is_finite() {
        Err(RequestError::NotFinite(name))
    } else if v < 0.0 {
        Err(RequestError::Negative(name))
    } else {
        Ok(v)
    }
}

impl PayRequest {
    /// Validate and convert to the calculator's input.
    /// Defaults: bi-weekly, single, `Rates::default()` (2026 California).
    pub fn into_input(self) -> Result<PayrollInput, RequestError> {
        let ytd = check("ytd", self.ytd)?;
        let gross = match (self.gross, self.rate) {
            (Some(g), _) => check("gross", g)?,
            (None, Some(rate)) => {
                let rate = check("rate", rate)?;
                let hours = check("hours", self.hours)?;
                let ot = check("overtime_hours", self.overtime_hours)?;
                hours * rate + ot * rate * OVERTIME_MULTIPLIER
            }
            (None, None) => return Err(RequestError::MissingPay),
        };
        if gross <= 0.0 {
            return Err(RequestError::NonPositiveGross);
        }
        let rates = self.rates.unwrap_or_default();
        rates.validate().map_err(RequestError::Rates)?;
        Ok(PayrollInput {
            gross_pay: gross,
            ytd_gross_before: ytd,
            filing_status: self.filing.unwrap_or(FilingStatus::Single),
            pay_frequency: self.frequency.unwrap_or(PayFrequency::BiWeekly),
            include_income_tax_estimates: self.include_income_tax_estimates,
            rates,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hourly_with_overtime_converts_to_gross() {
        let input = PayRequest {
            rate: Some(20.0),
            hours: 40.0,
            overtime_hours: 10.0,
            ..Default::default()
        }
        .into_input()
        .unwrap();
        // 40*20 + 10*20*1.5 = 800 + 300
        assert!((input.gross_pay - 1100.0).abs() < 1e-9);
    }

    #[test]
    fn gross_overrides_hourly() {
        let input = PayRequest {
            gross: Some(500.0),
            rate: Some(99.0),
            hours: 40.0,
            ..Default::default()
        }
        .into_input()
        .unwrap();
        assert_eq!(input.gross_pay, 500.0);
    }

    #[test]
    fn rejects_bad_input() {
        let r = |p: PayRequest| p.into_input().unwrap_err();
        assert_eq!(r(PayRequest::default()), RequestError::MissingPay);
        assert_eq!(
            r(PayRequest { gross: Some(f64::NAN), ..Default::default() }),
            RequestError::NotFinite("gross")
        );
        assert_eq!(
            r(PayRequest { gross: Some(100.0), ytd: -1.0, ..Default::default() }),
            RequestError::Negative("ytd")
        );
        assert_eq!(
            r(PayRequest { gross: Some(0.0), ..Default::default() }),
            RequestError::NonPositiveGross
        );
        let bad_rates = Rates { sui_rate: 3.4, ..Rates::default() };
        assert!(matches!(
            r(PayRequest { gross: Some(100.0), rates: Some(bad_rates), ..Default::default() }),
            RequestError::Rates(_)
        ));
    }
}
