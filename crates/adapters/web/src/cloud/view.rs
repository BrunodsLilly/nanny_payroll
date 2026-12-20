//! Pages and the settings section of the cloud copy. No inline scripts or styles (CSP).

use super::logic::Role;
use maud::{Html, html};
use nanny_archive_files::{NannyIndex, layout};
use nanny_document::hrs;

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
                            a.button href="#/cloud/link" { "Her sign-in link" }
                            button.secondary type="button" data-action="cloud-restore" { "Restore this browser from the cloud" }
                            button.secondary type="button" data-action="cloud-rotate" { "Replace her key" }
                            button.secondary type="button" data-action="cloud-signout" { "Sign out" }
                        }
                        p.muted.small { "Replace her key if her phone is lost: the old link stops working and she gets a new one." }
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

/// Her sign-in link as a QR code.
pub fn link(qr_svg: &str, link: &str) -> Html {
    html! {
        section.card {
            h2 { "Her sign-in link" }
            p { "Let her scan this with her phone's camera, in person. The link carries her key, so do not send it by email or text." }
            div.qr { (Html::from_already_escaped(qr_svg.to_string())) }
            details {
                summary { "Show the link" }
                p.code { code #her-link { (link) } }
            }
            p { "Then she signs in with the email you set up for her and the temporary password AWS emails her, and adds an authenticator app when asked." }
            p { a href="#/settings" { "Back to settings" } }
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
    },
}

pub fn mine(v: &MineView) -> Html {
    html! {
        section.card {
            h2 { "My pay statements" }
            @match v {
                MineView::NoKey => {
                    p { "Open this page from the link (or QR code) your employer gave you. It holds the key that opens your statements, and stays in this browser." }
                }
                MineView::SignIn => {
                    p { "This browser has your key. Sign in to see your statements." }
                    ol {
                        li { "Use the email your employer set up for you. The first time, use the temporary password from the email you got." }
                        li { "Choose your own password." }
                        li { "Add an authenticator app when asked (for example Google Authenticator), and type its 6-digit code." }
                    }
                    div.actions { button type="button" data-action="cloud-signin" { "Sign in" } }
                }
                MineView::NotAllowed => {
                    p.flash.warn { "This account cannot read pay statements yet. Ask your employer." }
                    div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
                }
                MineView::Empty => {
                    p { "No pay statements yet." }
                }
                MineView::Year { index, years } => {
                    @if years.len() > 1 {
                        nav.years {
                            @for y in *years {
                                @if *y == index.year { strong { (y) } } @else { a href={ "#/mine/" (y) } { (y) } } " "
                            }
                        }
                    }
                    h3 { (index.year) " so far" }
                    dl.facts {
                        dt { "Hours" } dd { (hrs(index.hours)) }
                        dt { "Gross pay" } dd { (index.gross) }
                        dt { "Withheld" } dd { (index.withheld) }
                        dt { "Net pay" } dd { (index.net) }
                        dt { "Paid sick leave available" } dd { (hrs(nanny_domain::Hours(index.sick_balance.max(0) as u32))) }
                    }
                    table {
                        thead { tr { th { "Pay date" } th { "Period" } th.num { "Hours" } th.num { "Gross" } th.num { "Net" } th {} } }
                        tbody {
                            @for e in &index.statements {
                                tr {
                                    td { (e.pay_date) }
                                    td { (e.period_start) " to " (e.period_end) }
                                    td.num { (hrs(e.hours)) }
                                    td.num { (e.gross) }
                                    td.num { (e.net) }
                                    td { button.secondary type="button" data-action="mine-pdf" data-id=(layout::safe(&e.run_id)) data-year=(index.year) { "PDF" } }
                                }
                            }
                        }
                    }
                    div.actions { button.secondary type="button" data-action="cloud-signout" { "Sign out" } }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nanny_archive_files::NannyEntry;
    use nanny_domain::{Cents, Date, Hours};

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

    #[test]
    fn mine_lists_her_year() {
        let index = NannyIndex {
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
                file: "mine/run-1".into(),
            }],
            hours: Hours(4000),
            gross: Cents(100_000),
            withheld: Cents(10_000),
            net: Cents(90_000),
            sick_balance: 133,
        };
        let h = mine(&MineView::Year {
            index: &index,
            years: &[2026, 2025],
        })
        .into_string();
        assert!(h.contains("2026-01-03 to 2026-01-09"));
        assert!(h.contains(r#"data-action="mine-pdf" data-id="run-1" data-year="2026""#));
        assert!(h.contains(r##"href="#/mine/2025""##));
        assert!(
            mine(&MineView::SignIn)
                .into_string()
                .contains("authenticator app")
        );
        assert!(
            mine(&MineView::NoKey)
                .into_string()
                .contains("link (or QR code)")
        );
    }
}
