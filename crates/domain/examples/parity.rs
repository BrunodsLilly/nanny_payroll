//! Reads lines `hours_ch daily_ot_ch rate_cents sdi_bp allowances income_tax(0|1)` and prints
//! `gross ss medicare sdi fed ca net` in cents, for `scripts/parity/check.mjs`.

use nanny_domain::{Cents, Date, Hours, PaySettings, TaxTable, WeekInput, YearToDate, calculate};
use std::io::BufRead;

fn main() {
    let table = TaxTable::for_year(2026).unwrap();
    for line in std::io::stdin().lock().lines() {
        let v: Vec<i64> = line
            .unwrap()
            .split_whitespace()
            .map(|x| x.parse().unwrap())
            .collect();
        let tax = v[5] == 1;
        let settings = PaySettings {
            hourly_rate: Cents(v[2]),
            sdi_bp: v[3] as u32,
            ca_allowances: v[4] as u8,
            withhold_federal: tax,
            withhold_california: tax,
            ca_ui_bp: 340,
        };
        let input = WeekInput {
            pay_date: Date::new(2026, 6, 5).unwrap(),
            hours: Hours(v[0] as u32),
            daily_overtime: Hours(v[1] as u32),
            ..WeekInput::default()
        };
        let r = calculate(&input, &settings, YearToDate::default(), &table);
        println!(
            "{} {} {} {} {} {} {}",
            r.gross.0,
            r.social_security.0,
            r.medicare.0,
            r.sdi.0,
            r.federal_income_tax.0,
            r.california_income_tax.0,
            r.net.0
        );
    }
}
