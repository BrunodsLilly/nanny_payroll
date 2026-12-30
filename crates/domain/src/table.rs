//! Tax tables are data, one JSON file per year in `tables/`, embedded at build time.
//! Amounts are cents; rates are basis points (1% = 100 bp). Add a year by adding a file
//! and a line to `BUNDLED`.

use crate::money::Cents;
use serde::{Deserialize, Serialize};

const BUNDLED: &[&str] = &[
    include_str!("../tables/2026.json"),
    include_str!("../tables/2027.json"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bracket {
    /// Annual taxable amount (cents) above which `bp` applies.
    pub over: i64,
    pub bp: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Federal {
    /// Subtracted from annualized wages before the brackets (Pub 15-T, line 1g style).
    pub annual_adjustment: i64,
    pub brackets: Vec<Bracket>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct California {
    /// Index 0: zero or one allowance. Index 1: two or more.
    pub low_income_exemption: [i64; 2],
    pub standard_deduction: [i64; 2],
    /// Annual credit per allowance, cents.
    pub allowance_credit: i64,
    pub brackets: Vec<Bracket>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaxTable {
    pub year: i32,
    pub sources: Vec<String>,
    pub social_security_bp: u32,
    pub social_security_wage_base: i64,
    pub medicare_bp: u32,
    pub sdi_bp: u32,
    pub federal: Federal,
    pub california: California,
    pub futa_bp: u32,
    pub futa_wage_base: i64,
    pub ca_ui_default_bp: u32,
    pub ca_ett_bp: u32,
    pub ca_ui_wage_base: i64,
    pub minimum_wage_hourly: i64,
    pub sick_leave_hours_worked_per_hour: u32,
}

impl TaxTable {
    /// The bundled table for `year`, if there is one.
    pub fn for_year(year: i32) -> Option<TaxTable> {
        all().into_iter().find(|t| t.year == year)
    }

    pub fn minimum_wage(&self) -> Cents {
        Cents(self.minimum_wage_hourly)
    }
}

/// Every bundled table. Panics only if a bundled file is malformed, which the tests catch.
pub fn all() -> Vec<TaxTable> {
    BUNDLED
        .iter()
        .map(|s| serde_json::from_str(s).expect("bundled tax table is valid JSON"))
        .collect()
}

pub fn years() -> Vec<i32> {
    all().iter().map(|t| t.year).collect()
}

/// Tax on an annual amount (cents) through progressive brackets, in units of cents x basis points
/// (so no rounding happens until the caller divides).
pub fn bracket_tax_scaled(amount: i64, brackets: &[Bracket]) -> i128 {
    let mut tax: i128 = 0;
    for (i, b) in brackets.iter().enumerate() {
        let top = brackets.get(i + 1).map(|n| n.over).unwrap_or(i64::MAX);
        if amount > b.over {
            tax += (amount.min(top) - b.over) as i128 * b.bp as i128;
        }
    }
    tax
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_tables_parse_and_are_sorted() {
        for t in all() {
            for list in [&t.federal.brackets, &t.california.brackets] {
                assert!(list.windows(2).all(|w| w[0].over < w[1].over), "{}", t.year);
            }
        }
        assert!(TaxTable::for_year(2026).is_some());
        assert!(TaxTable::for_year(2027).is_some());
        assert!(TaxTable::for_year(1999).is_none());
    }

    #[test]
    fn bracket_tax() {
        let b = vec![
            Bracket { over: 0, bp: 1000 },
            Bracket {
                over: 1000,
                bp: 2000,
            },
        ];
        // 1000 at 10% + 500 at 20% = 100 + 100 cents, scaled by 10_000.
        assert_eq!(bracket_tax_scaled(1500, &b), 200 * 10_000);
        assert_eq!(bracket_tax_scaled(-5, &b), 0);
    }
}
