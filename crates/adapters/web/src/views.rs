//! HTML, rendered with Maud. Every value is escaped by Maud; no inline styles or scripts
//! (the page's Content-Security-Policy forbids them).

use maud::{Html, html};
use nanny_app::{MissingField, Profile, Statement, YearReport};
use nanny_document::{Slot, employer, signed, slip};
use nanny_domain::{Cents, Date, Hours, PayResult, PayRun, WeekInput};

/// The pay statement page: the shared statement document with this page's buttons on top.
pub fn statement(st: &Statement) -> Html {
    let id = &st.run.id;
    let actions = html! {
        div.no-print.actions {
            button type="button" data-action="print" { "Print or save as PDF" }
            button type="button" data-action="share-pdf" data-id=(id) { "Send her copy (PDF)" }
            button.secondary type="button" data-action="download-pdf" data-id=(id) { "Download PDF" }
            a.button.secondary href={ "#/edit/" (id) } { "Edit" }
            button.danger type="button" data-action="delete" data-id=(id) { "Delete" }
        }
    };
    nanny_render::html(
        &nanny_document::statement(st),
        &[(Slot::StatementActions, actions)],
    )
}

/// The year page: the shared summary document with links to the other years.
pub fn year(report: &YearReport, years: &[i32]) -> Html {
    let nav = html! { p { @for y in years { a href={ "#/year/" (y) } { (y) } " " } } };
    nanny_render::html(&nanny_document::year(report), &[(Slot::YearLinks, nav)])
}

/// The downloads page: for each year with pay weeks (newest first), its files and tax forms,
/// and what Settings still lacks for the tax forms.
pub fn downloads(years: &[i32], missing: &[MissingField]) -> Html {
    html! {
        section.card {
            h2 { "Downloads" }
            @if years.is_empty() {
                p { "No weeks yet. " a href="#/" { "Pay this week" } ", or import past weeks on the " a href="#/backup" { "Backup" } " page." }
            } @else {
                p { "Files are made in this browser from the weeks saved here; nothing is sent anywhere. Each week's pay statement can also be downloaded from its page." }
                @for y in years {
                    h3 { (y) }
                    div.actions {
                        button type="button" data-action="download-year-pdf" data-year=(y) { "Year summary (PDF)" }
                        button type="button" data-action="download-statements-pdf" data-year=(y) { "All pay statements (PDF, one file)" }
                        button.secondary type="button" data-action="download-csv" data-year=(y) { "Pay runs (CSV)" }
                    }
                    h3 { "Tax forms " (y) }
                    div.actions {
                        button type="button" data-action="download-w2-pdf" data-year=(y) { "W-2 for the employee (PDF)" }
                        button type="button" data-action="download-w2-entry-pdf" data-year=(y) { "W-2 and W-3 entry sheet (PDF)" }
                    }
                }
                @if !missing.is_empty() {
                    h3 { "Missing for tax forms" }
                    ul { @for m in missing { li { (m.label()) } } }
                    p { "Until these are set, the forms show \"(not set)\" in their place. " a href="#/settings" { "Add them in Settings" } "." }
                }
                p.muted.small { "Tax forms are not tax advice; check them against the official instructions. You file Copy A and the W-3 yourself in SSA Business Services Online." }
            }
        }
    }
}

pub fn error(msg: &str) -> Html {
    html! { p.flash.bad role="alert" { (msg) } }
}

pub fn notice(msg: &str) -> Html {
    html! { p.flash.good role="status" { (msg) } }
}

pub fn needs_settings(cloud: bool) -> Html {
    html! {
        section.card {
            h2 { "Start here" }
            p { "Set the hourly rate and withholding in " a href="#/settings" { "Settings" } " first. Everything you enter stays in this browser." }
            @if cloud { p.muted { "Here to see your own pay? Point your phone's camera at your card." } }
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
    let money = |c: Cents| format!("{}.{:02}", c.0 / 100, c.0 % 100);
    let sent = input.amount_sent.map(money).unwrap_or_default();
    let bonus = if input.bonus.0 == 0 {
        String::new()
    } else {
        money(input.bonus)
    };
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
                    label { "Bonus before taxes (optional)" input type="text" inputmode="decimal" name="bonus" autocomplete="off" placeholder="0" value=(bonus); small { "A thank-you gift, not promised for hours worked. Taxed with this week's pay. If you send it separately, enter the total of both as the amount you sent." } }
                    label { "Amount you sent (optional)" input type="text" inputmode="decimal" name="amount_sent" autocomplete="off" placeholder="leave blank until paid" value=(sent); }
                    label { "Note (optional, only for you)" input type="text" name="note" autocomplete="off" value=(input.note); }
                }
                details.period {
                    summary { "Pay period: the 7 days ending on the pay date, unless you change it" }
                    div.grid {
                        label { "Period starts" input type="date" name="period_start" value=(input.period_start.map(|d| d.to_string()).unwrap_or_default()); }
                        label { "Period ends" input type="date" name="period_end" value=(input.period_end.map(|d| d.to_string()).unwrap_or_default()); }
                    }
                }
                div #times-hint {}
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
            (nanny_render::block(&slip(r, rate)))
        }
        details {
            summary { "Your taxes this week" }
            (nanny_render::block(&employer(r)))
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
                    legend { "For tax forms (stay in this browser and your backup)" }
                    div.grid {
                        label { "Employer EIN" input type="text" name="employer_ein" autocomplete="off" value=(opt(&p.employer_ein)); }
                        label { "EDD employer account number" input type="text" inputmode="numeric" name="employer_state_id" autocomplete="off" value=(opt(&p.employer_state_id)); }
                    }
                    (address_fields("employer", "Employer", p.employer_address.as_ref()))
                    (address_fields("employee", "Employee", p.employee_address.as_ref()))
                    div.grid {
                        label { "Employee SSN, last 4 digits only" input type="text" inputmode="numeric" maxlength="4" name="employee_ssn_last4" autocomplete="off" value=(p.employee_ssn_last4.as_ref().map(|s| s.digits().to_string()).unwrap_or_default()); }
                    }
                    label.check { input type="checkbox" name="employee_lives_in" value="1" checked[p.employee_lives_in]; " The employee lives in my home (no overtime code TT on the W-2)" }
                    small { "The full SSN is never stored; you type it into SSA's site when you file." }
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
                    legend { "Working day" }
                    label { "Usual start time" input type="time" name="usual_start" value=(opt(&p.usual_start)); small { "Later arrivals count as late. Leave empty to only record times." } }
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

fn opt(v: &Option<impl ToString>) -> String {
    v.as_ref().map(ToString::to_string).unwrap_or_default()
}

/// Street, city, state and ZIP inputs named `<who>_street` and so on.
fn address_fields(who: &str, label: &str, a: Option<&nanny_domain::Address>) -> Html {
    let get =
        |f: fn(&nanny_domain::Address) -> &str| a.map(|a| f(a).to_string()).unwrap_or_default();
    html! {
        div.grid {
            label { (label) " street" input type="text" name={ (who) "_street" } autocomplete="off" value=(get(nanny_domain::Address::street)); }
            label { "City" input type="text" name={ (who) "_city" } autocomplete="off" value=(get(nanny_domain::Address::city)); }
            label { "State" input type="text" maxlength="2" name={ (who) "_state" } autocomplete="off" value=(get(nanny_domain::Address::state)); }
            label { "ZIP" input type="text" inputmode="numeric" name={ (who) "_zip" } autocomplete="off" value=(get(nanny_domain::Address::zip)); }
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
                code { "sick_hours_used" } ", " code { "bonus" } ", " code { "amount_sent" } ", " code { "hourly_rate" } " (defaults to Settings), " code { "note" } ". Rows are added to what is here." }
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
    //! `nanny_render` and then to the document model. `statement.html` and `year.html` were
    //! captured from `master` (e7a84dd) on this synthetic run; the others from `de38fe2`.
    //! The one change since: the statement page's "Download PDF" button, in the four statement
    //! goldens.
    use super::*;
    use nanny_domain::{PaySettings, TaxTable, Totals, YearSummary, YearToDate, calculate};

    fn st(run: &PayRun, profile: &Profile, ytd: &Totals) -> Statement {
        Statement {
            run: run.clone(),
            profile: profile.clone(),
            ytd: ytd.clone(),
        }
    }

    fn report(runs: &[PayRun], profile: &Profile) -> YearReport {
        YearReport::build(2026, runs, profile)
    }

    fn synthetic() -> (PayRun, Profile, YearSummary) {
        let settings = PaySettings {
            hourly_rate: Cents(2550),
            ..PaySettings::default()
        };
        let input = WeekInput {
            period_start: None,
            period_end: None,
            pay_date: Date::new(2026, 3, 13).unwrap(),
            hours: Hours(4650),
            daily_overtime: Hours(150),
            sick_hours_used: Hours(400),
            bonus: Cents(0),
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
            ..Profile::default()
        };
        let sum = YearSummary::build(2026, std::slice::from_ref(&run));
        (run, profile, sum)
    }

    /// Compare with a golden file, or rewrite it when `NANNY_BLESS_DIR` is set.
    fn golden(got: String, file: &str, expected: &str) {
        if let Ok(dir) = std::env::var("NANNY_BLESS_DIR") {
            std::fs::write(format!("{dir}/{file}"), &got).unwrap();
            return;
        }
        assert_eq!(got, expected, "{file}");
    }

    #[test]
    fn statement_html_unchanged() {
        let (run, profile, sum) = synthetic();
        golden(
            statement(&st(&run, &profile, &sum.year_total)).into_string(),
            "statement.html",
            include_str!("../tests/golden/statement.html"),
        );
    }

    #[test]
    fn year_html_unchanged() {
        let (run, profile, sum) = synthetic();
        let rep = report(&[run], &profile);
        assert_eq!(rep.summary, sum);
        golden(
            year(&rep, &[2026, 2025]).into_string(),
            "year.html",
            include_str!("../tests/golden/year.html"),
        );
    }

    // More goldens, captured from `de38fe2` before the statement and year moved to the
    // document model, for the branches the two above miss. Synthetic data only.

    /// One run on its own, its result computed as the first of its year plus `prior_gross`.
    fn run_with(id: &str, input: WeekInput, settings: PaySettings, prior_gross: i64) -> PayRun {
        let table = TaxTable::for_year(input.pay_date.year).unwrap();
        let ytd = YearToDate {
            gross: Cents(prior_gross),
        };
        let result = calculate(&input, &settings, ytd, &table);
        PayRun {
            id: id.into(),
            input,
            settings,
            result,
        }
    }

    fn named(pay: &PaySettings) -> Profile {
        Profile {
            employee_name: "Test Employee".into(),
            employer_name: "Test Household".into(),
            pay: pay.clone(),
            ..Profile::default()
        }
    }

    /// Empty names, withholding off (federal and California), 2 allowances, an odd-cent rate
    /// (overtime rate rounds), "1 hour" of sick pay, a note and no amount sent.
    fn empty_names_withholding_off() -> (PayRun, Profile) {
        let settings = PaySettings {
            hourly_rate: Cents(2333),
            withhold_federal: false,
            withhold_california: false,
            ca_allowances: 2,
            ..PaySettings::default()
        };
        let input = WeekInput {
            period_start: None,
            period_end: None,
            pay_date: Date::new(2026, 2, 6).unwrap(),
            hours: Hours(4200),
            daily_overtime: Hours(0),
            sick_hours_used: Hours(100),
            bonus: Cents(0),
            amount_sent: None,
            note: "Synthetic note only".into(),
        };
        let run = run_with("run-0101", input, settings, 0);
        let profile = Profile {
            employee_name: String::new(),
            employer_name: String::new(),
            pay: run.settings.clone(),
            ..Profile::default()
        };
        (run, profile)
    }

    /// Federal on, California off, 2 allowances; the amount sent is more than net; no note.
    fn sent_over_net() -> (PayRun, Profile) {
        let settings = PaySettings {
            hourly_rate: Cents(2400),
            withhold_federal: true,
            withhold_california: false,
            ca_allowances: 2,
            ..PaySettings::default()
        };
        let mut input = WeekInput {
            pay_date: Date::new(2026, 5, 15).unwrap(),
            hours: Hours(3800),
            ..WeekInput::default()
        };
        let net = run_with("x", input.clone(), settings.clone(), 0).result.net;
        input.amount_sent = Some(net + Cents(1234));
        let run = run_with("run-0102", input, settings, 0);
        let profile = named(&run.settings);
        (run, profile)
    }

    /// Federal off, California on, 0 allowances; the amount sent equals net; no note.
    fn sent_equals_net() -> (PayRun, Profile) {
        let settings = PaySettings {
            hourly_rate: Cents(3000),
            withhold_federal: false,
            withhold_california: true,
            ca_allowances: 0,
            ..PaySettings::default()
        };
        let mut input = WeekInput {
            pay_date: Date::new(2026, 8, 21).unwrap(),
            hours: Hours(4000),
            ..WeekInput::default()
        };
        let net = run_with("x", input.clone(), settings.clone(), 250_000)
            .result
            .net;
        input.amount_sent = Some(net);
        let run = run_with("run-0103", input, settings, 250_000);
        let profile = named(&run.settings);
        (run, profile)
    }

    #[test]
    fn statement_empty_names_withholding_off_unchanged() {
        let (run, profile) = empty_names_withholding_off();
        golden(
            statement(&Statement::build(
                std::slice::from_ref(&run),
                &run,
                &profile,
            ))
            .into_string(),
            "statement_empty_names_withholding_off.html",
            include_str!("../tests/golden/statement_empty_names_withholding_off.html"),
        );
    }

    #[test]
    fn statement_sent_over_net_unchanged() {
        let (run, profile) = sent_over_net();
        golden(
            statement(&Statement::build(
                std::slice::from_ref(&run),
                &run,
                &profile,
            ))
            .into_string(),
            "statement_sent_over_net.html",
            include_str!("../tests/golden/statement_sent_over_net.html"),
        );
    }

    #[test]
    fn statement_sent_equals_net_unchanged() {
        let (run, profile) = sent_equals_net();
        golden(
            statement(&Statement::build(
                std::slice::from_ref(&run),
                &run,
                &profile,
            ))
            .into_string(),
            "statement_sent_equals_net.html",
            include_str!("../tests/golden/statement_sent_equals_net.html"),
        );
    }

    /// Runs in three quarters (one in Q4 left empty), sent over and under net, one link.
    #[test]
    fn year_quarters_unchanged() {
        let (a, _) = empty_names_withholding_off();
        let (b, profile) = sent_over_net();
        let (c, _) = sent_equals_net();
        let mut runs = vec![a, b, c];
        nanny_domain::recompute_year(&mut runs, 2026).unwrap();
        golden(
            year(&report(&runs, &profile), &[2026]).into_string(),
            "year_quarters.html",
            include_str!("../tests/golden/year_quarters.html"),
        );
    }

    /// The preview's pay slip and employer tables: overtime, sick pay, both income taxes, and
    /// the warning for an amount sent that differs from net.
    #[test]
    fn preview_full_unchanged() {
        let (run, _, _) = synthetic();
        golden(
            preview(&run.result, run.settings.hourly_rate).into_string(),
            "preview_full.html",
            include_str!("../tests/golden/preview_full.html"),
        );
    }

    /// The preview with withholding off, an odd-cent rate and a very long week.
    #[test]
    fn preview_withholding_off_unchanged() {
        let (mut run, _) = empty_names_withholding_off();
        run.input.hours = Hours(6500);
        run.input.daily_overtime = Hours(300);
        let r = run_with("x", run.input.clone(), run.settings.clone(), 0).result;
        golden(
            preview(&r, run.settings.hourly_rate).into_string(),
            "preview_withholding_off.html",
            include_str!("../tests/golden/preview_withholding_off.html"),
        );
    }

    // docs/designs/2026-12-31-bonus-line.md, "Done when" 8 and 10.

    #[test]
    fn a_bonus_shows_in_the_preview_and_on_the_statement_only_when_there_is_one() {
        let (run, profile, sum) = synthetic();
        let mut input = run.input.clone();
        input.bonus = Cents(50_000);
        let with = run_with("run-0104", input, run.settings.clone(), 0);
        let row = r#"<tr><td>Bonus</td><td class="num">$500.00</td></tr>"#;
        let pages = |r: &PayRun| {
            [
                preview(&r.result, r.settings.hourly_rate).into_string(),
                statement(&st(r, &profile, &sum.year_total)).into_string(),
            ]
        };
        for h in pages(&with) {
            assert!(h.contains(row), "{h}");
        }
        for h in pages(&run) {
            assert!(!h.contains("Bonus"), "{h}");
        }
    }

    #[test]
    fn the_pay_form_has_an_optional_bonus_filled_in_when_editing() {
        let profile = identity();
        let mut input = WeekInput::default();
        let form = |i: &WeekInput| run_form(i, Some("run-1"), &profile).into_string();
        let value = |h: &str| {
            let field = h.split("name=\"bonus\"").nth(1).expect("a bonus field");
            let tag = field.split('>').next().unwrap();
            tag.split("value=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_string()
        };
        let h = form(&input);
        assert!(h.contains("Bonus before taxes (optional)"), "{h}");
        assert!(h.find("sick_hours_used") < h.find("name=\"bonus\""));
        assert!(h.find("name=\"bonus\"") < h.find("name=\"amount_sent\""));
        assert!(h.contains("A thank-you gift, not promised for hours worked. Taxed with this week's pay. If you send it separately, enter the total of both as the amount you sent."));
        assert_eq!(value(&h), "", "zero shows as empty");
        input.bonus = Cents(100_005);
        assert_eq!(value(&form(&input)), "1000.05");
    }

    // Tax forms (steps 2-5 of docs/designs/2026-12-19-tax-forms.md). Fake identity only.

    fn identity() -> Profile {
        let a = nanny_domain::Address::new("1 Test Street", "Testville", "CA", "90000").unwrap();
        Profile {
            employee_name: "Test Employee".into(),
            employer_name: "Test Household".into(),
            pay: PaySettings {
                hourly_rate: Cents(2850),
                ..PaySettings::default()
            },
            employer_ein: nanny_domain::Ein::parse("00-0000000"),
            employer_address: Some(a.clone()),
            employee_address: Some(a),
            employee_ssn_last4: nanny_domain::SsnLast4::parse("0000"),
            employer_state_id: nanny_domain::EddAccount::parse("00000000"),
            employee_lives_in: true,
            usual_start: nanny_domain::TimeOfDay::new(8, 30),
        }
    }

    #[test]
    fn downloads_offer_tax_forms_per_year() {
        let h = downloads(&[2026, 2025], &[]).into_string();
        for y in [2026, 2025] {
            assert!(h.contains(&format!("<h3>Tax forms {y}</h3>")), "{h}");
            assert!(h.contains(&format!(r#"data-action="download-w2-pdf" data-year="{y}">W-2 for the employee (PDF)</button>"#)), "{h}");
            assert!(h.contains(&format!(r#"data-action="download-w2-entry-pdf" data-year="{y}">W-2 and W-3 entry sheet (PDF)</button>"#)), "{h}");
        }
        assert!(!h.contains("Missing for tax forms"));
    }

    #[test]
    fn downloads_list_what_is_missing_for_tax_forms_with_a_link_to_settings() {
        use nanny_app::MissingField::*;
        let missing = [EmployerEin, EmployeeSsnLast4];
        let h = downloads(&[2026], &missing).into_string();
        assert!(h.contains("Missing for tax forms"), "{h}");
        assert!(
            h.contains("<li>Employer EIN</li>") && h.contains("<li>Employee SSN last 4</li>"),
            "{h}"
        );
        assert!(h.contains(r##"href="#/settings""##), "{h}");
        // The forms can still be downloaded, with "(not set)" in their place.
        assert!(h.contains(r#"data-action="download-w2-pdf""#));
    }

    #[test]
    fn downloads_without_years_offer_no_tax_forms() {
        use nanny_app::MissingField::*;
        let h = downloads(&[], &[EmployerEin]).into_string();
        assert!(
            !h.contains("Tax forms") && !h.contains("Missing for tax forms"),
            "{h}"
        );
    }

    #[test]
    fn settings_has_the_identity_fields_filled_in() {
        let h = settings(&identity()).into_string();
        for (name, value) in [
            ("employer_ein", "00-0000000"),
            ("employer_street", "1 Test Street"),
            ("employer_city", "Testville"),
            ("employer_state", "CA"),
            ("employer_zip", "90000"),
            ("employer_state_id", "000-0000-0"),
            ("employee_street", "1 Test Street"),
            ("employee_city", "Testville"),
            ("employee_state", "CA"),
            ("employee_zip", "90000"),
            ("employee_ssn_last4", "0000"),
        ] {
            assert!(h.contains(&format!(r#"name="{name}""#)), "no input {name}");
            assert!(
                h.contains(&format!(
                    r#"name="{name}" autocomplete="off" value="{value}""#
                )),
                "{name} not filled with {value}: {h}"
            );
        }
        assert!(h.contains(r#"name="usual_start" value="08:30""#), "{h}");
        assert!(
            h.contains(r#"name="employee_lives_in" value="1" checked"#),
            "{h}"
        );
        let empty = settings(&Profile::default()).into_string();
        assert!(
            empty.contains(r#"name="employer_ein" autocomplete="off" value="""#),
            "{empty}"
        );
        assert!(!empty.contains(r#"name="employee_lives_in" value="1" checked"#));
        // Never a full SSN field.
        assert!(!h.contains(r#"name="employee_ssn""#));
    }
}
