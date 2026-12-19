//! The year-end tax forms read model: a household employer's W-2 and W-3 for one year, with the
//! identity fields the forms need and which of them are not set yet.

use crate::profile::Profile;
use nanny_domain::{PayRun, W2, W3, YearSummary};

/// An identity field the tax forms need that is not set in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingField {
    EmployerName,
    EmployerEin,
    EmployerAddress,
    EmployerStateId,
    EmployeeName,
    EmployeeAddress,
    EmployeeSsnLast4,
}

impl MissingField {
    pub fn label(&self) -> &'static str {
        match self {
            MissingField::EmployerName => "Employer name",
            MissingField::EmployerEin => "Employer EIN",
            MissingField::EmployerAddress => "Employer address",
            MissingField::EmployerStateId => "EDD employer account number",
            MissingField::EmployeeName => "Employee name",
            MissingField::EmployeeAddress => "Employee address",
            MissingField::EmployeeSsnLast4 => "Employee SSN last 4",
        }
    }

    /// The fields `profile` leaves unset, in form order.
    pub fn of(p: &Profile) -> Vec<MissingField> {
        use MissingField::*;
        let blank = |s: &str| s.trim().is_empty();
        [
            (EmployerName, blank(&p.employer_name)),
            (EmployerEin, p.employer_ein.is_none()),
            (EmployerAddress, p.employer_address.is_none()),
            (EmployerStateId, p.employer_state_id.is_none()),
            (EmployeeName, blank(&p.employee_name)),
            (EmployeeAddress, p.employee_address.is_none()),
            (EmployeeSsnLast4, p.employee_ssn_last4.is_none()),
        ]
        .into_iter()
        .filter_map(|(f, missing)| missing.then_some(f))
        .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaxForms {
    pub year: i32,
    pub profile: Profile,
    pub w2: W2,
    pub w3: W3,
    pub missing: Vec<MissingField>,
}

impl TaxForms {
    /// The year's forms, or `None` for a year with no pay runs.
    pub fn build(year: i32, runs: &[PayRun], profile: &Profile) -> Option<TaxForms> {
        let summary = YearSummary::build(year, runs);
        if summary.year_total.pay_runs == 0 {
            return None;
        }
        let mut w2 = summary.w2();
        if profile.employee_lives_in {
            w2 = w2.live_in();
        }
        Some(TaxForms {
            year,
            profile: profile.clone(),
            w3: W3::household(std::slice::from_ref(&w2)),
            w2,
            missing: MissingField::of(profile),
        })
    }
}
