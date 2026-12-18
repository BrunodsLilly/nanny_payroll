//! HTML, rendered with Maud. Every value is escaped by Maud; no inline styles or scripts
//! (the page's Content-Security-Policy forbids them).

use maud::{Html, html};
use nanny_app::Profile;
use nanny_domain::{Cents, Date, Hours, PayResult, PayRun, Totals, WeekInput, YearSummary};

fn pct(bp: u32) -> String {
    let s = Hours(bp).to_string();
    format!("{s}%")
}

fn hrs(h: Hours) -> String {
    let s = h.to_string();
    if s == "1" {
        "1 hour".into()
    } else {
        format!("{s} hours")
    }
}

fn signed(c: Cents) -> String {
    if c.0 > 0 {
        format!("+{c}")
    } else {
        c.to_string()
    }
}

fn row(label: &str, note: &str, amount: String) -> Html {
    html! { tr { td { (label) @if !note.is_empty() { small { (note) } } } td.num { (amount) } } }
}

fn minus(c: Cents) -> String {
    format!("−{c}")
}

pub fn error(msg: &str) -> Html {
    html! { p.flash.bad role="alert" { (msg) } }
}

pub fn notice(msg: &str) -> Html {
    html! { p.flash.good role="status" { (msg) } }
}

pub fn needs_settings() -> Html {
    html! {
        section.card {
            h2 { "Start here" }
            p { "Set the hourly rate and withholding in " a href="#/settings" { "Settings" } " first. Everything you enter stays in this browser." }
        }
    }
}

pub fn run_form(input: &WeekInput, editing: Option<&str>, profile: &Profile) -> Html {
    let opt_h = |h: Hours| {
        if h.0 == 0 {
            String::new()
        } else {
            h.to_string()
        }
    };
    let sent = input
        .amount_sent
        .map(|c| format!("{}.{:02}", c.0 / 100, c.0 % 100))
        .unwrap_or_default();
    html! {
        section.card {
            h2 { @if editing.is_some() { "Edit pay week" } @else { "Pay this week" } }
            p.muted { (profile.pay.hourly_rate) " an hour. " a href="#/settings" { "Change settings" } }
            form #run-form data-form="run" novalidate {
                @if let Some(id) = editing { input type="hidden" name="id" value=(id); }
                div.grid {
                    label { "Pay date" input type="date" name="pay_date" required value=(input.pay_date.to_string()); }
                    label { "Hours worked" input type="text" inputmode="decimal" name="hours" autocomplete="off" placeholder="40" value=(opt_h(input.hours)); }
                    label { "Of those, hours past 9 in a day" input type="text" inputmode="decimal" name="daily_overtime" autocomplete="off" placeholder="0" value=(opt_h(input.daily_overtime)); }
                    label { "Paid sick hours used" input type="text" inputmode="decimal" name="sick_hours_used" autocomplete="off" placeholder="0" value=(opt_h(input.sick_hours_used)); }
                    label { "Amount you sent (optional)" input type="text" inputmode="decimal" name="amount_sent" autocomplete="off" placeholder="leave blank until paid" value=(sent); }
                    label { "Note (optional)" input type="text" name="note" autocomplete="off" value=(input.note); }
                }
                div #preview aria-live="polite" {}
                div.actions {
                    button type="submit" { @if editing.is_some() { "Save changes" } @else { "Save this week" } }
                    @if let Some(id) = editing { a.button.secondary href={ "#/run/" (id) } { "Cancel" } }
                }
            }
        }
    }
}

pub fn preview(r: &PayResult, rate: Cents) -> Html {
    html! {
        div.net { span { "Employee receives" } strong #net { (r.net) } }
        @for w in &r.warnings { p.flash.warn { (w.message()) } }
        details open {
            summary { "Pay slip" }
            (slip(r, rate))
        }
        details {
            summary { "Your taxes this week" }
            (employer(r))
        }
    }
}

fn slip(r: &PayResult, rate: Cents) -> Html {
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

fn employer(r: &PayResult) -> Html {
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

pub fn recent(runs: &[PayRun]) -> Html {
    html! {
        @if !runs.is_empty() {
            section.card {
                h2 { "Recent weeks" }
                (history_table(&runs[..runs.len().min(5)]))
                p { a href="#/history" { "All weeks" } }
            }
        }
    }
}

pub fn history(runs: &[PayRun], years: &[i32]) -> Html {
    html! {
        section.card {
            h2 { "Pay history" }
            @if runs.is_empty() {
                p { "No weeks yet. " a href="#/" { "Pay this week" } ", or import past weeks on the " a href="#/backup" { "Backup" } " page." }
            } @else {
                p { "Year summaries: " @for y in years { a href={ "#/year/" (y) } { (y) } " " } }
                (history_table(runs))
            }
        }
    }
}

fn history_table(runs: &[PayRun]) -> Html {
    html! {
        div.scroll {
            table.list {
                thead { tr { th { "Pay date" } th.num { "Hours" } th.num { "Gross" } th.num { "Net" } th.num { "Sent" } th.num { "Difference" } } }
                tbody {
                    @for r in runs {
                        tr {
                            td { a href={ "#/run/" (r.id) } { (r.input.pay_date) } }
                            td.num { (r.input.hours) }
                            td.num { (r.result.gross) }
                            td.num { (r.result.net) }
                            td.num { @if let Some(s) = r.input.amount_sent { (s) } @else { "—" } }
                            td.num { @if let Some(s) = r.input.amount_sent { (signed(s - r.result.net)) } @else { "" } }
                        }
                    }
                }
            }
        }
    }
}

/// A California itemized wage statement (Labor Code 226) for one week.
pub fn statement(run: &PayRun, profile: &Profile, ytd: &Totals) -> Html {
    let r = &run.result;
    let s = &run.settings;
    let balance = ytd.sick_balance();
    html! {
        section.card.statement {
            div.no-print.actions {
                button type="button" data-action="print" { "Print or save as PDF" }
                a.button.secondary href={ "#/edit/" (run.id) } { "Edit" }
                button.danger type="button" data-action="delete" data-id=(run.id) { "Delete" }
            }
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

pub fn year(sum: &YearSummary, years: &[i32]) -> Html {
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
            p { @for y in years { a href={ "#/year/" (y) } { (y) } " " } }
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

pub fn settings(p: &Profile) -> Html {
    let rate = if p.pay.hourly_rate.0 == 0 {
        String::new()
    } else {
        format!(
            "{}.{:02}",
            p.pay.hourly_rate.0 / 100,
            p.pay.hourly_rate.0 % 100
        )
    };
    html! {
        section.card {
            h2 { "Settings" }
            form data-form="settings" novalidate {
                fieldset {
                    legend { "Names for pay statements (stay in this browser)" }
                    div.grid {
                        label { "Employer name" input type="text" name="employer_name" autocomplete="off" value=(p.employer_name); }
                        label { "Employee name" input type="text" name="employee_name" autocomplete="off" value=(p.employee_name); }
                    }
                }
                fieldset {
                    legend { "Pay" }
                    div.grid {
                        label { "Hourly rate ($)" input type="text" inputmode="decimal" name="hourly_rate" required value=(rate); }
                        label { "CA SDI (%)" input type="text" inputmode="decimal" name="sdi" value=(Hours(p.pay.sdi_bp).to_string()); }
                        label { "Your CA UI rate (%)" input type="text" inputmode="decimal" name="ca_ui" value=(Hours(p.pay.ca_ui_bp).to_string()); small { "3.4 for new employers; the EDD sends your rate each year." } }
                    }
                }
                fieldset {
                    legend { "Income tax withholding (only if the employee asked, on Form W-4 or DE 4)" }
                    label.check { input type="checkbox" name="withhold_federal" value="1" checked[p.pay.withhold_federal]; " Withhold federal income tax (single, standard W-4)" }
                    label.check { input type="checkbox" name="withhold_california" value="1" checked[p.pay.withhold_california]; " Withhold California income tax" }
                    label { "California allowances (DE 4)" input type="number" min="0" max="20" name="ca_allowances" value=(p.pay.ca_allowances); }
                }
                div.actions { button type="submit" { "Save settings" } }
            }
            p.muted.small { "Changing settings affects new and edited weeks. Saved weeks keep the settings they were paid with." }
        }
    }
}

pub fn backup(today: Date, count: usize) -> Html {
    html! {
        section.card {
            h2 { "Back up and restore" }
            p { "Your " (count) " saved weeks live only in this browser. Browsers can clear site data (Safari does after a week unused, unless the site is on your home screen), so download a backup after each payday and keep it somewhere safe." }
            div.actions { button type="button" data-action="export" { "Download backup" } }
            p.muted.small { "File name: nanny-payroll-backup-" (today) ".json" }
            h3 { "Restore a backup" }
            p { "Replaces everything in this browser with the file's contents." }
            label.file { "Choose backup file" input type="file" accept=".json,application/json" data-import="backup"; }
            h3 { "Import past weeks (CSV)" }
            p { "A header row, then one row per week. Columns: " code { "pay_date" } " (required), " code { "hours" } ", " code { "daily_overtime" } ", "
                code { "sick_hours_used" } ", " code { "amount_sent" } ", " code { "hourly_rate" } " (defaults to Settings), " code { "note" } ". Rows are added to what is here." }
            pre { "pay_date,hours,amount_sent\n2026-01-09,40,900.00\n2026-01-16,32.5," }
            label.file { "Choose CSV file" input type="file" accept=".csv,text/csv" data-import="csv"; }
        }
    }
}

pub fn about() -> Html {
    html! {
        section.card {
            h2 { "About" }
            p { "Weekly payroll for one household employee in San Diego, California, with 2026 tax tables. Everything runs in your browser and is stored only in this browser. Nothing is sent anywhere." }
            p { "It follows IRS Pub 15-T (percentage method, single, standard W-4) and the EDD Method B tables. Overtime is 1.5x for hours past 9 in a day and past 40 in a week, as for personal attendants. Employer FUTA, UI and ETT stop at $7,000 of wages a year." }
            p.bad { "Not tax or legal advice. Check figures against the IRS and EDD before filing." }
            p { a href="https://github.com/BrunodsLilly/nanny_payroll" rel="noopener" { "Source code" } }
        }
    }
}
