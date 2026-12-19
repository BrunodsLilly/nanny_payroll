//! HTML, rendered with Maud. Every value is escaped by Maud; no inline styles or scripts
//! (the page's Content-Security-Policy forbids them).

use maud::{Html, html};
use nanny_app::Profile;
use nanny_domain::{Cents, Date, Hours, PayResult, PayRun, Totals, WeekInput, YearSummary};
use nanny_render::{employer, signed, slip};

/// The pay statement page: the shared statement with this page's buttons on top.
pub fn statement(run: &PayRun, profile: &Profile, ytd: &Totals) -> Html {
    let actions = html! {
        div.no-print.actions {
            button type="button" data-action="print" { "Print or save as PDF" }
            a.button.secondary href={ "#/edit/" (run.id) } { "Edit" }
            button.danger type="button" data-action="delete" data-id=(run.id) { "Delete" }
        }
    };
    nanny_render::statement(run, profile, ytd, actions)
}

/// The year page: the shared summary with links to the other years.
pub fn year(sum: &YearSummary, years: &[i32]) -> Html {
    let nav = html! { @for y in years { a href={ "#/year/" (y) } { (y) } " " } };
    nanny_render::year(sum, Some(nav))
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

pub fn about(drive_available: bool) -> Html {
    html! {
        section.card {
            h2 { "About" }
            @if drive_available {
                p { "Weekly payroll for one household employee in San Diego, California, with 2026 tax tables. Everything runs in your browser and is stored in this browser. Nothing is sent anywhere unless you connect Google Drive in " a href="#/settings" { "Settings" } "; then copies of the backup, pay statements, year summaries and CSV go to your own Drive, and nowhere else." }
            } @else {
                p { "Weekly payroll for one household employee in San Diego, California, with 2026 tax tables. Everything runs in your browser and is stored only in this browser. Nothing is sent anywhere." }
            }
            p { "It follows IRS Pub 15-T (percentage method, single, standard W-4) and the EDD Method B tables. Overtime is 1.5x for hours past 9 in a day and past 40 in a week, as for personal attendants. Employer FUTA, UI and ETT stop at $7,000 of wages a year." }
            p.bad { "Not tax or legal advice. Check figures against the IRS and EDD before filing." }
            p { a href="https://github.com/BrunodsLilly/nanny_payroll" rel="noopener" { "Source code" } }
        }
    }
}

#[cfg(test)]
mod tests {
    //! The statement and year pages render the same HTML as before they moved to
    //! `nanny_render`. The golden files were captured from `master` (e7a84dd) on this
    //! synthetic run.
    use super::*;
    use nanny_domain::{PaySettings, TaxTable, YearToDate, calculate};

    fn synthetic() -> (PayRun, Profile, YearSummary) {
        let settings = PaySettings {
            hourly_rate: Cents(2550),
            ..PaySettings::default()
        };
        let input = WeekInput {
            pay_date: Date::new(2026, 3, 13).unwrap(),
            hours: Hours(4650),
            daily_overtime: Hours(150),
            sick_hours_used: Hours(400),
            amount_sent: Some(Cents(98_000)),
            note: "Synthetic week & <test>".into(),
        };
        let table = TaxTable::for_year(2026).unwrap();
        let ytd = YearToDate {
            gross: Cents(500_000),
        };
        let result = calculate(&input, &settings, ytd, &table);
        let run = PayRun {
            id: "run-0007".into(),
            input,
            settings,
            result,
        };
        let profile = Profile {
            employee_name: "Test Employee".into(),
            employer_name: "Test Household".into(),
            pay: run.settings.clone(),
        };
        let sum = YearSummary::build(2026, std::slice::from_ref(&run));
        (run, profile, sum)
    }

    #[test]
    fn statement_html_unchanged() {
        let (run, profile, sum) = synthetic();
        assert_eq!(
            statement(&run, &profile, &sum.year_total).into_string(),
            include_str!("../tests/golden/statement.html")
        );
    }

    #[test]
    fn year_html_unchanged() {
        let (_, _, sum) = synthetic();
        assert_eq!(
            year(&sum, &[2026, 2025]).into_string(),
            include_str!("../tests/golden/year.html")
        );
    }
}
