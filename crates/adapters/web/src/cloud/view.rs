//! Pages and the settings section of the cloud copy. No inline scripts or styles (CSP).

use super::logic::{Role, question_link};
use maud::{Html, html};
use nanny_archive_files::{NannyEntry, NannyIndex, layout};
use nanny_document::{hrs, minus, month_day, span, weekday};
use nanny_domain::{Cents, Hours};

/// What the settings section shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudView {
    /// `None` until signed in (in this tab).
    pub role: Option<Role>,
    /// The owner key is in this browser.
    pub has_keys: bool,
    pub pending: usize,
    pub last_error: Option<String>,
}

pub fn section(v: &CloudView) -> Html {
    html! {
        section.card {
            h2 { "Cloud copy (AWS)" }
            p { "Optional. Keeps an encrypted copy of the payroll on your own AWS account, and lets the employee read her own pay statements on her phone. The keys stay in browsers: AWS stores only data it cannot read." }
            @match v.role {
                None => {
                    p.muted { "Not signed in." }
                    div.actions { button type="button" data-action="cloud-signin" { "Sign in to the cloud copy" } }
                }
                Some(Role::Reader) => {
                    p { "This account reads pay statements. " a href="#/mine" { "Open my pay statements" } "." }
                    div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
                }
                Some(Role::Neither) => {
                    p.flash.warn { "This account is not allowed to use the cloud copy yet." }
                    div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
                }
                Some(Role::Writer) => {
                    @if !v.has_keys {
                        p { "Signed in. This browser has no keys yet." }
                        div.actions { button type="button" data-action="cloud-setup" { "Set up the cloud copy" } }
                        form.card data-form="cloud-recover" autocomplete="off" {
                            label {
                                "Or restore the keys with your recovery code"
                                input name="code" type="text" spellcheck="false" autocapitalize="characters" placeholder="XXXX-XXXX-…";
                            }
                            div.actions { button.secondary type="submit" { "Restore keys" } }
                        }
                    } @else {
                        @if v.pending > 0 {
                            p.flash.warn #cloud-pending { "Not in the cloud yet (" (v.pending) ")" }
                        } @else {
                            p.flash.good #cloud-pending { "Everything is in the cloud." }
                        }
                        @if let Some(e) = &v.last_error { p.flash.bad { "Last error: " (e) } }
                        div.actions {
                            button type="button" data-action="cloud-sync" { "Sync now" }
                            a.button href="#/cloud/link" { "Her card" }
                            button.secondary type="button" data-action="cloud-restore" { "Restore this browser from the cloud" }
                            button.secondary type="button" data-action="cloud-rotate" { "Replace her key" }
                            button.secondary type="button" data-action="cloud-signout" { "Sign out" }
                        }
                        p.muted.small { "Replace her key if her phone is lost: the old card stops working and you print a new one." }
                    }
                }
            }
        }
    }
}

/// The recovery code, shown once at set-up, with the confirmation form.
pub fn recovery(code: &str) -> Html {
    html! {
        section.card {
            h2 { "Your recovery code" }
            p { "Write this down on paper and keep it with your important documents. It is the only way to open the cloud copy from a new browser. Nobody else has it, not even AWS." }
            p.code #recovery-code { code { (code) } }
            div.actions { button.secondary type="button" data-action="print" { "Print" } }
            form data-form="cloud-confirm" autocomplete="off" {
                label {
                    "To confirm, type the last group of the code"
                    input name="last" type="text" spellcheck="false" autocapitalize="characters" required;
                }
                div.actions { button type="submit" { "I wrote it down" } }
            }
        }
    }
}

/// Her card: the QR code that opens her page, to print and hand over.
pub fn link(qr_svg: &str, link: &str) -> Html {
    html! {
        section.card.no-print {
            h2 { "Her card" }
            p { "Print this card and hand it to her. She points her phone's camera at it to open her pay page, now and on any phone later. It holds her key, so do not send it by email or text. It opens nothing without her sign-in." }
            div.actions {
                button type="button" data-action="print" { "Print her card" }
                a.button.secondary href="#/settings" { "Back to settings" }
            }
        }
        section.pay-card {
            h2 { "Your pay page" }
            div.qr { (Html::from_already_escaped(qr_svg.to_string())) }
            p { "Point your phone's camera here." }
            p.small { "Keep this card. It opens your page again on any phone." }
        }
        section.card.no-print {
            p { "The first time, sit with her: she scans the card, taps Sign in, types her email and the code it gets, and says yes to Face ID or fingerprint." }
            details {
                summary { "Show the link" }
                p.code { code #her-link { (link) } }
            }
        }
    }
}

/// What the employee's page knows.
pub enum MineView<'a> {
    /// No key in this browser.
    NoKey,
    /// Key here, not signed in.
    SignIn,
    /// Signed in, but the account cannot read (no group).
    NotAllowed,
    /// Nothing published yet.
    Empty,
    Year {
        index: &'a NannyIndex,
        years: &'a [i32],
        /// Her W-2 for each year that is over, newest first.
        tax_forms: &'a [TaxFormYear],
        /// Just signed in: offer Face ID or fingerprint.
        offer_passkey: bool,
    },
    /// One statement, line by line.
    Statement { year: i32, entry: &'a NannyEntry },
}

/// A finished year, and whether its W-2 is in her space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaxFormYear {
    pub year: i32,
    pub ready: bool,
}

fn statement_href(year: i32, e: &NannyEntry) -> String {
    format!("#/mine/{year}/{}", layout::safe(&e.run_id))
}

fn row(label: &str, note: Option<String>, amount: String) -> Html {
    html! {
        div.row { span { (label) @if let Some(n) = note { small { (n) } } } span { (amount) } }
    }
}

fn mine_year(
    index: &NannyIndex,
    years: &[i32],
    tax_forms: &[TaxFormYear],
    offer_passkey: bool,
) -> Html {
    let y = index.year;
    html! {
        @if offer_passkey {
            section.card #passkey-offer {
                h2 { "Open with Face ID or fingerprint next time?" }
                p { "Then you don't need a code from your email." }
                div.actions {
                    button type="button" data-action="mine-passkey" { "Yes, set it up" }
                    button.secondary type="button" data-action="mine-passkey-no" { "Not now" }
                }
            }
        }
        h2 { "Your pay" }
        @if years.len() > 1 {
            nav.years aria-label="Years" {
                @for n in years {
                    @if *n == y { strong { (n) } } @else { a href={ "#/mine/" (n) } { (n) } }
                }
            }
        }
        @if let Some(e) = index.statements.first() {
            a.latest href=(statement_href(y, e)) {
                span { (weekday(e.pay_date)) }
                strong { (e.net) }
                span { (hrs(e.hours)) ", " (span(e.period_start, e.period_end)) }
                span.see { "See the details" }
            }
        } @else {
            p { "No pay statements yet." }
        }
        div.sick { span { "Sick time you can use" } strong { (hrs(Hours(index.sick_balance.max(0) as u32))) } }
        @if index.statements.len() > 1 {
            h3 { "Earlier" }
            div.rows {
                @for e in &index.statements[1..] {
                    a.row href=(statement_href(y, e)) {
                        span { (month_day(e.pay_date)) small { (hrs(e.hours)) } }
                        strong { (e.net) }
                    }
                }
            }
        }
        h3 { "All of " (y) }
        div.rows {
            (row("You earned", Some(hrs(index.hours)), index.gross.to_string()))
            (row("Taxes and deductions", None, minus(index.withheld)))
            div.row.total { span { "You took home" } span { (index.net) } }
        }
        h3 { "Tax forms" }
        @if tax_forms.is_empty() {
            p.muted { "Your W-2 for " (y) " will be here after the year ends." }
        } @else {
            div.rows {
                @for t in tax_forms {
                    div.row {
                        span { "W-2 for " (t.year) small { "For your " (t.year) " tax return" } }
                        @if t.ready {
                            button.secondary type="button" data-action="mine-w2" data-year=(t.year) { "Save or print" }
                        } @else { span.muted { "Not ready yet" } }
                    }
                }
            }
        }
        div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
    }
}

fn mine_statement(year: i32, e: &NannyEntry) -> Html {
    let day = month_day(e.pay_date);
    html! {
        p { a.back href={ "#/mine/" (year) } { "‹ Your pay" } }
        h2 { (weekday(e.pay_date)) }
        p.muted { "For " (span(e.period_start, e.period_end)) }
        div.rows {
            @if let Some(d) = &e.detail {
                @let overtime_rate = Cents((d.hourly_rate.0 * 3 + 1) / 2);
                (row("Regular pay", Some(format!("{} at {}", hrs(d.regular_hours), d.hourly_rate)), d.regular_pay.to_string()))
                @if d.overtime_hours.0 > 0 {
                    (row("Overtime pay", Some(format!("{} at {overtime_rate}", hrs(d.overtime_hours))), d.overtime_pay.to_string()))
                }
                @if d.sick_hours.0 > 0 {
                    (row("Sick pay", Some(format!("{} at {}", hrs(d.sick_hours), d.hourly_rate)), d.sick_pay.to_string()))
                }
                @if d.bonus_pay.0 > 0 { (row("Bonus", None, d.bonus_pay.to_string())) }
                div.row.total { span { "You earned" } span { (e.gross) } }
                @for (label, amount) in [
                    ("Social Security", d.social_security),
                    ("Medicare", d.medicare),
                    ("California disability insurance", d.sdi),
                    ("Federal income tax", d.federal_income_tax),
                    ("California income tax", d.california_income_tax),
                ] {
                    @if amount.0 > 0 { (row(label, None, minus(amount))) }
                }
            } @else {
                (row("You earned", Some(hrs(e.hours)), e.gross.to_string()))
                (row("Taxes and deductions", None, minus(e.withheld)))
            }
            div.row.total.net-row { span { "You took home" } span { (e.net) } }
        }
        div.actions.wide {
            button type="button" data-action="mine-pdf" data-id=(layout::safe(&e.run_id)) data-year=(year) { "Save or print the statement" }
            a.button.secondary href=(question_link(&day)) { "Something looks wrong?" }
        }
    }
}

pub fn mine(v: &MineView) -> Html {
    let body = match v {
        MineView::NoKey => html! {
            h2 { "Your pay page" }
            p { "Point your phone's camera at your card to open this page. If you don't have the card, ask your employer for a new one." }
        },
        MineView::SignIn => html! {
            h2 { "Your pay page" }
            p { "Sign in to see your pay. Type your email, and we'll send you a code." }
            div.actions.wide { button type="button" data-action="cloud-signin" { "Sign in" } }
        },
        MineView::NotAllowed => html! {
            p.flash.warn { "This account cannot see this page. Ask your employer." }
            div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
        },
        MineView::Empty => html! {
            h2 { "Your pay" }
            p { "No pay statements yet." }
        },
        MineView::Year {
            index,
            years,
            tax_forms,
            offer_passkey,
        } => mine_year(index, years, tax_forms, *offer_passkey),
        MineView::Statement { year, entry } => mine_statement(*year, entry),
    };
    html! { div.mine { (body) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanny_archive_files::NannyDetail;
    use nanny_domain::Date;

    fn v(role: Option<Role>, has_keys: bool, pending: usize) -> String {
        section(&CloudView {
            role,
            has_keys,
            pending,
            last_error: None,
        })
        .into_string()
    }

    #[test]
    fn settings_section_follows_sign_in_and_keys() {
        assert!(v(None, false, 0).contains("Sign in to the cloud copy"));
        let setup = v(Some(Role::Writer), false, 0);
        assert!(setup.contains("Set up the cloud copy") && setup.contains("cloud-recover"));
        let on = v(Some(Role::Writer), true, 2);
        assert!(on.contains("Not in the cloud yet (2)") && on.contains("Sync now"));
        assert!(on.contains("#/cloud/link") && on.contains("Replace her key"));
        assert!(v(Some(Role::Writer), true, 0).contains("Everything is in the cloud."));
        assert!(v(Some(Role::Reader), false, 0).contains("#/mine"));
        assert!(!v(Some(Role::Reader), true, 0).contains("Sync now"));
    }

    fn index() -> NannyIndex {
        NannyIndex {
            year: 2026,
            statements: vec![NannyEntry {
                run_id: "run-1".into(),
                pay_date: Date::new(2026, 1, 9).unwrap(),
                period_start: Date::new(2026, 1, 3).unwrap(),
                period_end: Date::new(2026, 1, 9).unwrap(),
                hours: Hours(4000),
                gross: Cents(100_000),
                withheld: Cents(10_000),
                net: Cents(90_000),
                detail: Some(NannyDetail {
                    hourly_rate: Cents(2500),
                    regular_hours: Hours(4000),
                    regular_pay: Cents(100_000),
                    overtime_hours: Hours(0),
                    overtime_pay: Cents(0),
                    sick_hours: Hours(0),
                    sick_pay: Cents(0),
                    bonus_pay: Cents(0),
                    social_security: Cents(6_200),
                    medicare: Cents(1_450),
                    sdi: Cents(1_300),
                    federal_income_tax: Cents(1_050),
                    california_income_tax: Cents(0),
                }),
                file: "mine/run-1".into(),
            }],
            hours: Hours(4000),
            gross: Cents(100_000),
            withheld: Cents(10_000),
            net: Cents(90_000),
            sick_balance: 133,
            w2: true,
        }
    }

    fn year_page(tax_forms: &[TaxFormYear], offer_passkey: bool) -> String {
        mine(&MineView::Year {
            index: &index(),
            years: &[2026, 2025],
            tax_forms,
            offer_passkey,
        })
        .into_string()
    }

    #[test]
    fn her_page_leads_with_take_home_in_plain_dates() {
        let h = year_page(&[], false);
        assert!(h.contains("Friday, January 9") && h.contains("January 3 to 9"));
        assert!(h.contains(r##"href="#/mine/2026/run-1""##));
        assert!(h.contains(r##"href="#/mine/2025""##));
        assert!(!h.contains("2026-01-09") && !h.contains("passkey-offer"));
        assert!(year_page(&[], true).contains("passkey-offer"));
    }

    #[test]
    fn a_w2_is_offered_only_for_a_finished_year_that_has_one() {
        let h = year_page(&[], false);
        assert!(!h.contains("mine-w2") && h.contains("after the year ends"));
        let h = year_page(
            &[
                TaxFormYear {
                    year: 2026,
                    ready: true,
                },
                TaxFormYear {
                    year: 2025,
                    ready: false,
                },
            ],
            false,
        );
        assert!(h.contains(r#"data-action="mine-w2" data-year="2026""#));
        assert!(!h.contains(r#"data-action="mine-w2" data-year="2025""#));
        assert!(h.contains("Not ready yet"));
    }

    #[test]
    fn a_statement_shows_each_deduction_that_applies() {
        let i = index();
        let page = |e: &NannyEntry| {
            mine(&MineView::Statement {
                year: 2026,
                entry: e,
            })
            .into_string()
        };
        let h = page(&i.statements[0]);
        assert!(h.contains("40 hours at $25.00") && h.contains("−$62.00"));
        assert!(h.contains("Federal income tax") && !h.contains("California income tax"));
        assert!(!h.contains("Overtime"));
        assert!(h.contains(r#"data-action="mine-pdf" data-id="run-1" data-year="2026""#));
        assert!(h.contains("sms:?&amp;body=Hi%21"));
        // An index from before the detail existed still shows its totals.
        let old = NannyEntry {
            detail: None,
            ..i.statements[0].clone()
        };
        assert!(page(&old).contains("Taxes and deductions"));
    }

    /// docs/designs/2026-12-31-bonus-line.md, "Done when" 8.
    #[test]
    fn a_statement_shows_a_bonus_only_when_there_is_one() {
        let mut e = index().statements.remove(0);
        let page = |e: &NannyEntry| {
            mine(&MineView::Statement {
                year: 2026,
                entry: e,
            })
            .into_string()
        };
        assert!(!page(&e).contains("Bonus"));
        e.detail.as_mut().unwrap().bonus_pay = Cents(50_000);
        let h = page(&e);
        assert!(h.contains("<span>Bonus</span><span>$500.00</span>"), "{h}");
    }

    #[test]
    fn her_page_before_the_card_and_the_sign_in() {
        assert!(mine(&MineView::NoKey).into_string().contains("your card"));
        assert!(
            mine(&MineView::SignIn)
                .into_string()
                .contains("send you a code")
        );
    }
}
