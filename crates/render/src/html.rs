//! The statement and year markup and the small helpers they use, moved from the web adapter.
//! Every value is escaped by Maud; no inline styles or scripts, so the web page's
//! Content-Security-Policy still holds.

use maud::{Html, html};
use nanny_app::Profile;
use nanny_domain::{Cents, Hours, PayResult, PayRun, Totals, YearSummary};

pub fn pct(bp: u32) -> String {
    let s = Hours(bp).to_string();
    format!("{s}%")
}

pub fn hrs(h: Hours) -> String {
    let s = h.to_string();
    if s == "1" {
        "1 hour".into()
    } else {
        format!("{s} hours")
    }
}

pub fn signed(c: Cents) -> String {
    if c.0 > 0 {
        format!("+{c}")
    } else {
        c.to_string()
    }
}

pub fn row(label: &str, note: &str, amount: String) -> Html {
    html! { tr { td { (label) @if !note.is_empty() { small { (note) } } } td.num { (amount) } } }
}

pub fn minus(c: Cents) -> String {
    format!("−{c}")
}

/// The employee's pay slip: pay lines, deductions, net.
pub fn slip(r: &PayResult, rate: Cents) -> Html {
    let ot_rate = Cents((rate.0 * 3 + 1) / 2);
    html! {
        table.slip {
            tbody {
                (row("Regular pay", &format!("{} at {}", hrs(r.regular_hours), rate), r.regular_pay.to_string()))
                @if r.overtime_hours.0 > 0 { (row("Overtime pay", &format!("{} at {}", hrs(r.overtime_hours), ot_rate), r.overtime_pay.to_string())) }
                @if r.sick_hours.0 > 0 { (row("Sick pay", &format!("{} at {}", hrs(r.sick_hours), rate), r.sick_pay.to_string())) }
                tr.total { td { "Gross pay" } td.num { (r.gross) } }
                (row("Social Security", "6.2%", minus(r.social_security)))
                (row("Medicare", "1.45%", minus(r.medicare)))
                (row("California SDI", "", minus(r.sdi)))
                @if r.federal_income_tax.0 > 0 { (row("Federal income tax", "", minus(r.federal_income_tax))) }
                @if r.california_income_tax.0 > 0 { (row("California income tax", "", minus(r.california_income_tax))) }
                tr.total { td { "Net pay" } td.num { (r.net) } }
            }
        }
    }
}

/// The employer's side of one week: what to set aside.
pub fn employer(r: &PayResult) -> Html {
    html! {
        table.slip {
            tbody {
                (row("Withheld from pay", "paid to the IRS and EDD for the employee", r.withheld.to_string()))
                (row("Your Social Security and Medicare", "7.65% match", (r.employer_social_security + r.employer_medicare).to_string()))
                (row("Federal unemployment (FUTA)", "on the first $7,000 of wages each year", r.futa.to_string()))
                (row("California UI and ETT", "on the first $7,000 of wages each year", (r.ca_ui + r.ca_ett).to_string()))
                tr.total { td { "Move to tax savings" } td.num { (r.set_aside) } }
            }
        }
    }
}

/// A California itemized wage statement (Labor Code 226) for one week. `top` goes first inside
/// the card: the web adapter puts its buttons there; a file passes nothing.
pub fn statement(run: &PayRun, profile: &Profile, ytd: &Totals, top: Html) -> Html {
    let r = &run.result;
    let s = &run.settings;
    let balance = ytd.sick_balance();
    html! {
        section.card.statement {
            (top)
            h2 { "Pay statement" }
            dl.meta {
                dt { "Employer" } dd { @if profile.employer_name.is_empty() { "(set in Settings)" } @else { (profile.employer_name) } }
                dt { "Employee" } dd { @if profile.employee_name.is_empty() { "(set in Settings)" } @else { (profile.employee_name) } }
                dt { "Pay date" } dd { (run.input.pay_date) }
                dt { "Hourly rate" } dd { (s.hourly_rate) " regular; overtime at 1.5x" }
                dt { "Total hours worked" } dd { (run.input.hours) }
            }
            (slip(r, s.hourly_rate))
            h3 { "Year to date (" (run.input.pay_date.year) ", through this pay date)" }
            table.slip {
                tbody {
                    (row("Gross pay", "", ytd.gross.to_string()))
                    (row("Withheld", "", ytd.withheld.to_string()))
                    (row("Net pay", "", ytd.net.to_string()))
                }
            }
            h3 { "Paid sick leave" }
            p { "Accrued this week: " (hrs(r.sick_hours_accrued)) ". This year: " (hrs(ytd.sick_hours_accrued)) " accrued, "
                (hrs(ytd.sick_hours_used)) " used, " strong { (Hours(balance.max(0) as u32)) " hours available" } "." }
            @if let Some(sent) = run.input.amount_sent {
                p.muted { "Recorded as sent: " (sent) @if sent != r.net { " (" (signed(sent - r.net)) " vs net)" } }
            }
            @if !run.input.note.is_empty() { p.muted { "Note: " (run.input.note) } }
            p.muted.small { "Withholding: federal " (if s.withhold_federal { "on" } else { "off" }) ", California " (if s.withhold_california { "on" } else { "off" })
                " (" (s.ca_allowances) " allowance" (if s.ca_allowances == 1 { "" } else { "s" }) "). CA SDI " (pct(s.sdi_bp)) "." }
        }
    }
}

/// The year by quarter, with W-2 figures. `nav`, when given, is shown under the heading (the
/// web adapter's links to other years).
pub fn year(sum: &YearSummary, nav: Option<Html>) -> Html {
    let q = &sum.quarters;
    let t = &sum.year_total;
    let w2 = sum.w2();
    let line = |label: &str, f: &dyn Fn(&Totals) -> String| {
        html! {
            tr { td { (label) } @for x in q { td.num { (f(x)) } } td.num.strong { (f(t)) } }
        }
    };
    html! {
        section.card {
            h2 { (sum.year) " summary" }
            @if let Some(nav) = nav { p { (nav) } }
            div.scroll {
                table.list {
                    thead { tr { th {} th.num { "Q1" } th.num { "Q2" } th.num { "Q3" } th.num { "Q4" } th.num { "Year" } } }
                    tbody {
                        (line("Pay weeks", &|x| x.pay_runs.to_string()))
                        (line("Hours", &|x| x.hours.to_string()))
                        (line("Gross wages", &|x| x.gross.to_string()))
                        (line("Social Security withheld", &|x| x.social_security.to_string()))
                        (line("Medicare withheld", &|x| x.medicare.to_string()))
                        (line("CA SDI withheld", &|x| x.sdi.to_string()))
                        (line("Federal income tax withheld", &|x| x.federal_income_tax.to_string()))
                        (line("CA income tax withheld", &|x| x.california_income_tax.to_string()))
                        (line("Net pay", &|x| x.net.to_string()))
                        (line("Sent minus net (recorded weeks)", &|x| signed(x.sent_minus_net)))
                        (line("Your Social Security + Medicare", &|x| (x.employer_social_security + x.employer_medicare).to_string()))
                        (line("FUTA", &|x| x.futa.to_string()))
                        (line("CA UI", &|x| x.ca_ui.to_string()))
                        (line("CA ETT", &|x| x.ca_ett.to_string()))
                        tr.total { td { "Owed to the EDD" } @for x in q { td.num { (x.edd_total()) } } td.num { (t.edd_total()) } }
                        tr.total { td { "Owed to the IRS" } @for x in q { td.num { (x.irs_total()) } } td.num { (t.irs_total()) } }
                    }
                }
            }
            h3 { "W-2 figures" }
            table.slip {
                tbody {
                    (row("Box 1 Wages", "", w2.box1_wages.to_string()))
                    (row("Box 2 Federal income tax withheld", "", w2.box2_federal_income_tax.to_string()))
                    (row("Box 3 Social Security wages", "", w2.box3_social_security_wages.to_string()))
                    (row("Box 4 Social Security tax withheld", "", w2.box4_social_security_tax.to_string()))
                    (row("Box 5 Medicare wages", "", w2.box5_medicare_wages.to_string()))
                    (row("Box 6 Medicare tax withheld", "", w2.box6_medicare_tax.to_string()))
                    (row("Box 14 CA SDI", "", w2.box14_ca_sdi.to_string()))
                    (row("Box 16 State wages", "", w2.box16_state_wages.to_string()))
                    (row("Box 17 State income tax", "", w2.box17_state_income_tax.to_string()))
                }
            }
            p.muted.small { "Totals use each week's pay date. FUTA, UI and ETT stop at $7,000 of wages a year. Check against IRS Schedule H and the EDD before filing." }
        }
    }
}
