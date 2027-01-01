//! The weekly pay calculation. Pure: everything it needs comes in as arguments.

use crate::date::Date;
use crate::money::{Cents, Hours, div_round};
use crate::table::{TaxTable, bracket_tax_scaled};
use serde::{Deserialize, Serialize};

/// Pay periods per year. Weekly only, for now.
pub const PERIODS: i64 = 52;
/// Hours in a week before weekly overtime.
pub const WEEKLY_OT_AFTER: Hours = Hours(4000);
/// Above this, a week gets a "check the number" warning.
pub const LONG_WEEK: Hours = Hours(6000);

/// How this employee is paid and what is withheld. Copied into every pay run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaySettings {
    pub hourly_rate: Cents,
    /// CA SDI, basis points. 130 = 1.3% (2026).
    pub sdi_bp: u32,
    /// Federal income tax, withheld only if the employee asked (Form W-4) and you agreed.
    pub withhold_federal: bool,
    /// California income tax (DE 4).
    pub withhold_california: bool,
    pub ca_allowances: u8,
    /// Your CA UI rate from the EDD's yearly notice. 340 = 3.4% (new employer).
    pub ca_ui_bp: u32,
}

impl Default for PaySettings {
    fn default() -> Self {
        PaySettings {
            hourly_rate: Cents::ZERO,
            sdi_bp: 130,
            withhold_federal: true,
            withhold_california: true,
            ca_allowances: 1,
            ca_ui_bp: 340,
        }
    }
}

/// One week as entered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeekInput {
    pub pay_date: Date,
    /// Hours worked, including any daily overtime hours. Excludes paid sick hours.
    pub hours: Hours,
    /// Of those, hours past 9 in a single day.
    pub daily_overtime: Hours,
    /// Paid sick leave used this week, paid at the regular rate.
    pub sick_hours_used: Hours,
    /// A discretionary bonus paid with this week's pay: wages, never hours or overtime.
    pub bonus: Cents,
    /// What was actually sent, if recorded.
    pub amount_sent: Option<Cents>,
    pub note: String,
    /// First and last day of the pay period. When absent, the 7 days ending on the pay date.
    pub period_start: Option<Date>,
    pub period_end: Option<Date>,
}

impl WeekInput {
    /// The pay period's inclusive dates, as the statement shows them (CA Labor Code 226).
    pub fn period(&self) -> (Date, Date) {
        let end = self.period_end.unwrap_or(self.pay_date);
        let start = self
            .period_start
            .or_else(|| end.add_days(-6))
            .unwrap_or(end);
        (start, end)
    }
}

impl Default for WeekInput {
    fn default() -> Self {
        WeekInput {
            pay_date: Date {
                year: 2026,
                month: 1,
                day: 1,
            },
            hours: Hours::ZERO,
            daily_overtime: Hours::ZERO,
            sick_hours_used: Hours::ZERO,
            bonus: Cents::ZERO,
            amount_sent: None,
            note: String::new(),
            period_start: None,
            period_end: None,
        }
    }
}

/// Wages already paid earlier in the same calendar year, for wage-base caps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearToDate {
    pub gross: Cents,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Warning {
    BelowMinimumWage {
        minimum: Cents,
    },
    DailyOvertimeAboveHours,
    LongWeek,
    SentDiffers {
        difference: Cents,
    },
    /// The SDI rate in Settings is not the year's rate (it changes every January).
    SdiRateDiffers {
        set_bp: u32,
        year: i32,
        year_bp: u32,
    },
}

impl Warning {
    pub fn message(&self) -> String {
        match self {
            Warning::BelowMinimumWage { minimum } => {
                format!("The hourly rate is below the San Diego minimum wage of {minimum}.")
            }
            Warning::DailyOvertimeAboveHours => {
                "Daily overtime hours are more than the total hours. Check both numbers.".into()
            }
            Warning::LongWeek => "That is a very long week. Check the hours before you pay.".into(),
            Warning::SentDiffers { difference } => {
                let who = if difference.0 < 0 { "less" } else { "more" };
                format!(
                    "The amount sent differs from net pay by {difference} (the employee received {who})."
                )
            }
            Warning::SdiRateDiffers {
                set_bp,
                year,
                year_bp,
            } => format!(
                "CA SDI is set to {}%, but the {year} rate is {}%. Change it in Settings before you save this week.",
                Hours(*set_bp),
                Hours(*year_bp)
            ),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayResult {
    pub regular_hours: Hours,
    pub overtime_hours: Hours,
    pub sick_hours: Hours,
    pub regular_pay: Cents,
    pub overtime_pay: Cents,
    pub sick_pay: Cents,
    /// Absent (0) from runs stored before it existed.
    #[serde(default)]
    pub bonus_pay: Cents,
    pub gross: Cents,
    // Withheld from the employee.
    pub social_security: Cents,
    pub medicare: Cents,
    pub sdi: Cents,
    pub federal_income_tax: Cents,
    pub california_income_tax: Cents,
    pub withheld: Cents,
    pub net: Cents,
    // Paid by the employer.
    pub employer_social_security: Cents,
    pub employer_medicare: Cents,
    pub futa: Cents,
    pub ca_ui: Cents,
    pub ca_ett: Cents,
    pub employer_taxes: Cents,
    /// Withheld plus employer taxes: what to move to tax savings.
    pub set_aside: Cents,
    // Taxable wage bases this week (after caps).
    pub social_security_wages: Cents,
    pub futa_wages: Cents,
    pub ca_ui_wages: Cents,
    pub sick_hours_accrued: Hours,
    pub warnings: Vec<Warning>,
    /// This week's [`flsa_overtime_premium`]. Absent (0) from runs stored before it existed,
    /// so year totals compute it from the run's inputs instead ([`crate::PayRun`]).
    #[serde(default)]
    pub flsa_overtime_premium: Cents,
}

/// The FLSA overtime premium for a week (W-2 box 12 code TT): half of `rate` for each hour
/// worked past 40, daily-overtime hours included, sick hours not; rounded like overtime pay.
/// California-only daily overtime adds nothing.
pub fn flsa_overtime_premium(hours_worked: Hours, rate: Cents) -> Cents {
    let over = hours_worked.saturating_sub(WEEKLY_OT_AFTER);
    Cents(div_round(over.0 as i128 * rate.0 as i128, 200) as i64)
}

/// Calculate one week. `table` must be the table for `input.pay_date.year`.
pub fn calculate(
    input: &WeekInput,
    settings: &PaySettings,
    ytd: YearToDate,
    table: &TaxTable,
) -> PayResult {
    let rate = settings.hourly_rate.0 as i128;
    let hours = input.hours;
    let daily_ot = Hours(input.daily_overtime.0.min(hours.0));
    // Hours past 40, not counting hours already paid as daily overtime, so none is paid twice.
    let weekly_ot = hours
        .saturating_sub(daily_ot)
        .saturating_sub(WEEKLY_OT_AFTER);
    let overtime_hours = daily_ot + weekly_ot;
    let regular_hours = hours.saturating_sub(overtime_hours);
    let sick_hours = input.sick_hours_used;

    let regular_pay = Cents(div_round(regular_hours.0 as i128 * rate, 100) as i64);
    let overtime_pay = Cents(div_round(overtime_hours.0 as i128 * rate * 3, 200) as i64);
    let sick_pay = Cents(div_round(sick_hours.0 as i128 * rate, 100) as i64);
    let flsa_overtime_premium = flsa_overtime_premium(hours, settings.hourly_rate);
    let bonus_pay = input.bonus;
    let gross = regular_pay + overtime_pay + sick_pay + bonus_pay;

    let ss_room = Cents(table.social_security_wage_base) - ytd.gross;
    let social_security_wages = gross.min(ss_room.max(Cents::ZERO));
    let social_security = social_security_wages.times_bp(table.social_security_bp);
    let medicare = gross.times_bp(table.medicare_bp);
    let sdi = gross.times_bp(settings.sdi_bp);

    let annual = gross.0 * PERIODS;
    let per_period = |scaled: i128| Cents(div_round(scaled, 10_000 * PERIODS as i128) as i64);
    let federal_income_tax = if settings.withhold_federal {
        let f = &table.federal;
        per_period(bracket_tax_scaled(
            annual - f.annual_adjustment,
            &f.brackets,
        ))
    } else {
        Cents::ZERO
    };
    let california_income_tax = if settings.withhold_california {
        let c = &table.california;
        let i = usize::from(settings.ca_allowances >= 2);
        if annual > c.low_income_exemption[i] {
            let tax = bracket_tax_scaled(annual - c.standard_deduction[i], &c.brackets)
                - (c.allowance_credit * settings.ca_allowances as i64) as i128 * 10_000;
            per_period(tax.max(0))
        } else {
            Cents::ZERO
        }
    } else {
        Cents::ZERO
    };

    let withheld = social_security + medicare + sdi + federal_income_tax + california_income_tax;
    let net = gross - withheld;

    let room = |base: i64| gross.min((Cents(base) - ytd.gross).max(Cents::ZERO));
    let futa_wages = room(table.futa_wage_base);
    let ca_ui_wages = room(table.ca_ui_wage_base);
    let futa = futa_wages.times_bp(table.futa_bp);
    let ca_ui = ca_ui_wages.times_bp(settings.ca_ui_bp);
    let ca_ett = ca_ui_wages.times_bp(table.ca_ett_bp);
    let employer_social_security = social_security;
    let employer_medicare = medicare;
    let employer_taxes = employer_social_security + employer_medicare + futa + ca_ui + ca_ett;

    let sick_hours_accrued = Hours(hours.0 / table.sick_leave_hours_worked_per_hour);

    let mut warnings = Vec::new();
    if settings.hourly_rate < table.minimum_wage() {
        warnings.push(Warning::BelowMinimumWage {
            minimum: table.minimum_wage(),
        });
    }
    if input.daily_overtime > hours {
        warnings.push(Warning::DailyOvertimeAboveHours);
    }
    if hours > LONG_WEEK {
        warnings.push(Warning::LongWeek);
    }
    if settings.sdi_bp != table.sdi_bp {
        warnings.push(Warning::SdiRateDiffers {
            set_bp: settings.sdi_bp,
            year: table.year,
            year_bp: table.sdi_bp,
        });
    }
    if let Some(sent) = input.amount_sent
        && sent != net
    {
        warnings.push(Warning::SentDiffers {
            difference: sent - net,
        });
    }

    PayResult {
        regular_hours,
        overtime_hours,
        sick_hours,
        regular_pay,
        overtime_pay,
        sick_pay,
        bonus_pay,
        gross,
        social_security,
        medicare,
        sdi,
        federal_income_tax,
        california_income_tax,
        withheld,
        net,
        employer_social_security,
        employer_medicare,
        futa,
        ca_ui,
        ca_ett,
        employer_taxes,
        set_aside: withheld + employer_taxes,
        social_security_wages,
        futa_wages,
        ca_ui_wages,
        sick_hours_accrued,
        warnings,
        flsa_overtime_premium,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TaxTable {
        TaxTable::for_year(2026).unwrap()
    }

    fn week(hours: u32, daily_ot: u32) -> WeekInput {
        WeekInput {
            pay_date: Date::parse("2026-06-05").unwrap(),
            hours: Hours(hours),
            daily_overtime: Hours(daily_ot),
            ..WeekInput::default()
        }
    }

    fn settings(rate: i64) -> PaySettings {
        PaySettings {
            hourly_rate: Cents(rate),
            ..PaySettings::default()
        }
    }

    #[test]
    fn forty_hours_at_twenty_five() {
        let r = calculate(
            &week(4000, 0),
            &settings(2500),
            YearToDate::default(),
            &table(),
        );
        assert_eq!(r.gross, Cents(100_000));
        assert_eq!(r.social_security, Cents(6200));
        assert_eq!(r.medicare, Cents(1450));
        assert_eq!(r.sdi, Cents(1300));
        // Annual 52,000 - 8,600 = 43,400: 7,500..19,900 at 10% = 1,240; 19,900..43,400 at 12% = 2,820.
        // 4,060 / 52 = 78.0769 -> 78.08.
        assert_eq!(r.federal_income_tax, Cents(7808));
        // CA: 52,000 - 5,706 = 46,294. 11,079*1.1% + 15,185*2.2% + 15,188*4.4% + 4,842*6.6%
        // = 121.869 + 334.07 + 668.272 + 319.572 = 1,443.783; minus 168.30 = 1,275.483; /52 = 24.53.
        assert_eq!(r.california_income_tax, Cents(2453));
        assert_eq!(r.withheld, Cents(6200 + 1450 + 1300 + 7808 + 2453));
        assert_eq!(r.net, r.gross - r.withheld);
        assert_eq!(r.futa, Cents(2100));
        assert_eq!(r.ca_ui, Cents(3400));
        assert_eq!(r.ca_ett, Cents(100));
        assert_eq!(r.sick_hours_accrued, Hours(133));
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn forty_hours_at_twenty_five_in_2027() {
        let w = WeekInput {
            pay_date: Date::parse("2027-01-08").unwrap(),
            ..week(4000, 0)
        };
        let r = calculate(
            &w,
            &settings(2500),
            YearToDate::default(),
            &TaxTable::for_year(2027).unwrap(),
        );
        // Settings still say 1.3% (the 2026 rate): withheld as set, with a warning.
        assert_eq!(r.sdi, Cents(1300));
        assert_eq!(
            r.warnings[0].message(),
            "CA SDI is set to 1.3%, but the 2027 rate is 1.4%. Change it in Settings before you save this week."
        );
        let s = PaySettings {
            sdi_bp: 140,
            ..settings(2500)
        };
        let r = calculate(
            &w,
            &s,
            YearToDate::default(),
            &TaxTable::for_year(2027).unwrap(),
        );
        assert_eq!(r.sdi, Cents(1400));
        assert!(r.warnings.is_empty());
        // Annual 52,000 - 8,600 = 43,400: 8,000..20,800 at 10% = 1,280; 20,800..43,400 at 12% =
        // 2,712. 3,992 / 52 = 76.769 -> 76.77.
        assert_eq!(r.federal_income_tax, Cents(7677));
        // CA: 52,000 - 5,900 = 46,100. 11,456*1.1% + 15,701*2.2% + 15,704*4.4% + 3,239*6.6%
        // = 126.016 + 345.422 + 690.976 + 213.774 = 1,376.188; minus 173.80 = 1,202.388; /52 = 23.12.
        assert_eq!(r.california_income_tax, Cents(2312));
        assert_eq!(r.futa, Cents(2400));
        assert_eq!(r.ca_ui, Cents(3400));
        assert_eq!(r.ca_ett, Cents(100));
    }

    #[test]
    fn overtime_is_never_paid_twice() {
        // 45 h with 2 h past 9 in a day: 43 h count toward the week, 3 past 40, plus 2 daily = 5.
        let r = calculate(
            &week(4500, 200),
            &settings(2000),
            YearToDate::default(),
            &table(),
        );
        assert_eq!(r.overtime_hours, Hours(500));
        assert_eq!(r.regular_hours, Hours(4000));
        assert_eq!(r.overtime_pay, Cents(15_000));
        // 30 h with 2 daily: only the daily hours.
        let r = calculate(
            &week(3000, 200),
            &settings(2000),
            YearToDate::default(),
            &table(),
        );
        assert_eq!(r.overtime_hours, Hours(200));
    }

    #[test]
    fn wage_bases_cap_employer_taxes() {
        let s = settings(2500);
        let r = calculate(
            &week(4000, 0),
            &s,
            YearToDate {
                gross: Cents(650_000),
            },
            &table(),
        );
        assert_eq!(r.futa_wages, Cents(50_000));
        assert_eq!(r.futa, Cents(1050));
        let r = calculate(
            &week(4000, 0),
            &s,
            YearToDate {
                gross: Cents(700_000),
            },
            &table(),
        );
        assert_eq!(r.futa, Cents::ZERO);
        assert_eq!(r.ca_ui, Cents::ZERO);
        let r = calculate(
            &week(4000, 0),
            &s,
            YearToDate {
                gross: Cents(18_440_000),
            },
            &table(),
        );
        assert_eq!(r.social_security_wages, Cents(10_000));
    }

    #[test]
    fn low_income_is_exempt_from_california_tax() {
        // 14 h at $20 = $280/week, $14,560/yr, under the $18,896 exemption.
        let r = calculate(
            &week(1400, 0),
            &settings(2000),
            YearToDate::default(),
            &table(),
        );
        assert_eq!(r.california_income_tax, Cents::ZERO);
    }

    #[test]
    fn switches_turn_withholding_off() {
        let s = PaySettings {
            withhold_federal: false,
            withhold_california: false,
            ..settings(2500)
        };
        let r = calculate(&week(4000, 0), &s, YearToDate::default(), &table());
        assert_eq!(r.federal_income_tax, Cents::ZERO);
        assert_eq!(r.california_income_tax, Cents::ZERO);
    }

    #[test]
    fn sick_pay_is_regular_rate_and_not_overtime() {
        let mut w = week(4000, 0);
        w.sick_hours_used = Hours(800);
        let r = calculate(&w, &settings(2500), YearToDate::default(), &table());
        assert_eq!(r.overtime_hours, Hours::ZERO);
        assert_eq!(r.sick_pay, Cents(20_000));
        assert_eq!(r.gross, Cents(120_000));
    }

    #[test]
    fn warnings() {
        let mut w = week(6500, 7000);
        w.amount_sent = Some(Cents(1));
        let r = calculate(&w, &settings(1000), YearToDate::default(), &table());
        assert_eq!(r.warnings.len(), 4);
    }
}
