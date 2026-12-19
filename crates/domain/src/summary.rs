//! Quarter and year totals: what goes to the IRS (Schedule H, W-2) and the EDD.

use crate::money::{Cents, Hours};
use crate::run::PayRun;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    pub pay_runs: u32,
    pub hours: Hours,
    pub gross: Cents,
    pub social_security_wages: Cents,
    pub social_security: Cents,
    pub medicare: Cents,
    pub sdi: Cents,
    pub federal_income_tax: Cents,
    pub california_income_tax: Cents,
    pub withheld: Cents,
    pub net: Cents,
    /// Sum of amounts sent, over runs where it was recorded.
    pub sent: Cents,
    /// Sent minus net, over runs where the amount sent was recorded.
    pub sent_minus_net: Cents,
    pub employer_social_security: Cents,
    pub employer_medicare: Cents,
    pub futa_wages: Cents,
    pub futa: Cents,
    pub ca_ui_wages: Cents,
    pub ca_ui: Cents,
    pub ca_ett: Cents,
    pub sick_hours_accrued: Hours,
    pub sick_hours_used: Hours,
    /// W-2 box 12 code TT, from each run's inputs ([`PayRun::flsa_overtime_premium`]).
    #[serde(default)]
    pub flsa_overtime_premium: Cents,
}

impl Totals {
    fn add(&mut self, r: &PayRun) {
        let x = &r.result;
        self.pay_runs += 1;
        self.hours += r.input.hours;
        self.gross += x.gross;
        self.social_security_wages += x.social_security_wages;
        self.social_security += x.social_security;
        self.medicare += x.medicare;
        self.sdi += x.sdi;
        self.federal_income_tax += x.federal_income_tax;
        self.california_income_tax += x.california_income_tax;
        self.withheld += x.withheld;
        self.net += x.net;
        if let Some(s) = r.input.amount_sent {
            self.sent += s;
            self.sent_minus_net += s - x.net;
        }
        self.employer_social_security += x.employer_social_security;
        self.employer_medicare += x.employer_medicare;
        self.futa_wages += x.futa_wages;
        self.futa += x.futa;
        self.ca_ui_wages += x.ca_ui_wages;
        self.ca_ui += x.ca_ui;
        self.ca_ett += x.ca_ett;
        self.sick_hours_accrued += x.sick_hours_accrued;
        self.sick_hours_used += x.sick_hours;
        self.flsa_overtime_premium += r.flsa_overtime_premium();
    }

    /// Owed to the EDD: UI, ETT, SDI and CA income tax withheld.
    pub fn edd_total(&self) -> Cents {
        self.ca_ui + self.ca_ett + self.sdi + self.california_income_tax
    }

    /// Owed to the IRS: both halves of FICA, federal income tax withheld, FUTA.
    pub fn irs_total(&self) -> Cents {
        self.social_security
            + self.employer_social_security
            + self.medicare
            + self.employer_medicare
            + self.federal_income_tax
            + self.futa
    }

    pub fn sick_balance(&self) -> i64 {
        self.sick_hours_accrued.0 as i64 - self.sick_hours_used.0 as i64
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearSummary {
    pub year: i32,
    pub quarters: [Totals; 4],
    pub year_total: Totals,
}

/// W-2 boxes, from a year's totals (2026 form; see `tests/fixtures/w2_2026.md`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct W2 {
    pub box1_wages: Cents,
    pub box2_federal_income_tax: Cents,
    pub box3_social_security_wages: Cents,
    pub box4_social_security_tax: Cents,
    pub box5_medicare_wages: Cents,
    pub box6_medicare_tax: Cents,
    /// Box 12, code TT: qualified overtime compensation (the FLSA premium).
    pub box12_tt_qualified_overtime: Cents,
    /// Box 14a "Other", labeled CASDI.
    pub box14_ca_sdi: Cents,
    pub box16_state_wages: Cents,
    pub box17_state_income_tax: Cents,
}

impl W2 {
    /// For a live-in domestic worker, exempt from FLSA overtime (29 USC 213(b)(21)): no TT.
    pub fn live_in(self) -> W2 {
        W2 {
            box12_tt_qualified_overtime: Cents::ZERO,
            ..self
        }
    }
}

/// W-3 box b, kind of payer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KindOfPayer {
    Household,
}

impl KindOfPayer {
    pub fn label(&self) -> &'static str {
        match self {
            KindOfPayer::Household => "Hshld. emp.",
        }
    }
}

/// W-3 box b, kind of employer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KindOfEmployer {
    NoneApply,
}

impl KindOfEmployer {
    pub fn label(&self) -> &'static str {
        match self {
            KindOfEmployer::NoneApply => "None apply",
        }
    }
}

/// The W-3 a household employer sends with its W-2s: their totals. Code TT and box 14a are
/// not carried to the W-3.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct W3 {
    pub kind_of_payer: KindOfPayer,
    pub kind_of_employer: KindOfEmployer,
    /// Box c: the number of W-2s.
    pub forms: u32,
    pub box1_wages: Cents,
    pub box2_federal_income_tax: Cents,
    pub box3_social_security_wages: Cents,
    pub box4_social_security_tax: Cents,
    pub box5_medicare_wages: Cents,
    pub box6_medicare_tax: Cents,
    pub box16_state_wages: Cents,
    pub box17_state_income_tax: Cents,
}

impl W3 {
    pub fn household(w2s: &[W2]) -> W3 {
        let sum = |f: fn(&W2) -> Cents| w2s.iter().map(f).sum();
        W3 {
            kind_of_payer: KindOfPayer::Household,
            kind_of_employer: KindOfEmployer::NoneApply,
            forms: w2s.len() as u32,
            box1_wages: sum(|w| w.box1_wages),
            box2_federal_income_tax: sum(|w| w.box2_federal_income_tax),
            box3_social_security_wages: sum(|w| w.box3_social_security_wages),
            box4_social_security_tax: sum(|w| w.box4_social_security_tax),
            box5_medicare_wages: sum(|w| w.box5_medicare_wages),
            box6_medicare_tax: sum(|w| w.box6_medicare_tax),
            box16_state_wages: sum(|w| w.box16_state_wages),
            box17_state_income_tax: sum(|w| w.box17_state_income_tax),
        }
    }
}

impl YearSummary {
    pub fn build(year: i32, runs: &[PayRun]) -> YearSummary {
        let mut quarters: [Totals; 4] = Default::default();
        let mut year_total = Totals::default();
        for r in runs.iter().filter(|r| r.input.pay_date.year == year) {
            quarters[(r.input.pay_date.quarter() - 1) as usize].add(r);
            year_total.add(r);
        }
        YearSummary {
            year,
            quarters,
            year_total,
        }
    }

    pub fn w2(&self) -> W2 {
        let t = &self.year_total;
        W2 {
            box1_wages: t.gross,
            box2_federal_income_tax: t.federal_income_tax,
            box3_social_security_wages: t.social_security_wages,
            box4_social_security_tax: t.social_security,
            box5_medicare_wages: t.gross,
            box6_medicare_tax: t.medicare,
            box12_tt_qualified_overtime: t.flsa_overtime_premium,
            box14_ca_sdi: t.sdi,
            box16_state_wages: t.gross,
            box17_state_income_tax: t.california_income_tax,
        }
    }
}

/// Year-to-date totals for a pay statement: every run in `run`'s year up to and including it
/// (by pay date, then id).
pub fn statement_ytd(runs: &[PayRun], run: &PayRun) -> Totals {
    let key = (run.input.pay_date, run.id.as_str());
    let upto: Vec<PayRun> = runs
        .iter()
        .filter(|r| r.input.pay_date.year == run.input.pay_date.year)
        .filter(|r| (r.input.pay_date, r.id.as_str()) <= key)
        .cloned()
        .collect();
    YearSummary::build(run.input.pay_date.year, &upto).year_total
}

/// Years that have pay runs, newest first.
pub fn years_with_runs(runs: &[PayRun]) -> Vec<i32> {
    let mut y: Vec<i32> = runs.iter().map(|r| r.input.pay_date.year).collect();
    y.sort_unstable_by(|a, b| b.cmp(a));
    y.dedup();
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::date::Date;
    use crate::pay::{PayResult, PaySettings, WeekInput};
    use crate::run::recompute_year;

    #[test]
    fn totals_by_quarter() {
        let mk = |id: &str, d: &str, sent: Option<i64>| PayRun {
            id: id.into(),
            input: WeekInput {
                pay_date: Date::parse(d).unwrap(),
                hours: Hours(4000),
                amount_sent: sent.map(Cents),
                ..WeekInput::default()
            },
            settings: PaySettings {
                hourly_rate: Cents(2500),
                ..PaySettings::default()
            },
            result: PayResult::default(),
        };
        let mut runs = vec![
            mk("a", "2026-01-09", None),
            mk("b", "2026-04-10", Some(80_000)),
        ];
        recompute_year(&mut runs, 2026).unwrap();
        let s = YearSummary::build(2026, &runs);
        assert_eq!(s.quarters[0].pay_runs, 1);
        assert_eq!(s.quarters[1].pay_runs, 1);
        assert_eq!(s.year_total.gross, Cents(200_000));
        assert_eq!(s.year_total.sent, Cents(80_000));
        assert_eq!(
            s.year_total.sent_minus_net,
            Cents(80_000) - runs[1].result.net
        );
        assert_eq!(s.w2().box1_wages, Cents(200_000));
        assert_eq!(
            s.year_total.irs_total(),
            Cents(2 * (6200 + 1450) * 2 + 2 * 7808 + 2 * 2100)
        );
        assert_eq!(years_with_runs(&runs), vec![2026]);
    }
}
