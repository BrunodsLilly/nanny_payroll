//! The "Google Drive" section of the settings page. No inline scripts or styles (CSP).

use maud::{Html, html};
use nanny_blob_gdrive::Access;

/// What the section shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveView {
    /// The owner connected Drive and has not disconnected.
    pub on: bool,
    /// A token is set and Drive has not asked for a new one.
    pub signed_in: bool,
    pub pending: usize,
    pub last_error: Option<String>,
    pub sharing: Sharing,
}

/// Who besides the owner can open the two folders; `None` until Drive has said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sharing {
    /// The employee's folder.
    pub hers: Option<Access>,
    /// The owner's folder, which nobody else should open.
    pub own: Option<Access>,
}

fn folder_url(a: &Access) -> String {
    format!("https://drive.google.com/drive/folders/{}", a.folder)
}

/// Her folder: a link to share it from, and who can open it now.
fn sharing(s: &Sharing) -> Html {
    html! {
        @if let Some(own) = s.own.as_ref().filter(|a| a.open_to_others || !a.people.is_empty()) {
            p.flash.bad #drive-own-shared {
                "Your own folder “Nanny payroll” is shared. It holds your notes and the backup. "
                a href=(folder_url(own)) target="_blank" rel="noopener" { "Open it in Drive" }
                " and stop sharing it."
            }
        }
        @if let Some(a) = &s.hers {
            h3 { "Her folder" }
            p { "“Pay statements and tax forms” is a separate folder with only her copies: each pay statement as PDF, without your notes, and her W-2 once the year is over and Settings has everything the form needs." }
            div #drive-access {
                @if a.open_to_others {
                    p.flash.bad { "Other people can open this folder: it is open to a link or a group. In Drive, set “General access” to “Restricted”." }
                }
                @match a.people.as_slice() {
                    [] if a.open_to_others => {}
                    [] => p { "Only you can open it. To give it to her: open the folder, choose Share, type the address of her Google account, and pick “Viewer”. This page never shares anything itself." },
                    [one] if !a.open_to_others => p.flash.good { "Only you and " (one) " can open it." },
                    [one] => p { "Shared with " (one) "." },
                    many => p.flash.warn { "Shared with " (many.len()) " people: " (many.join(", ")) ". Check that each one should see her pay." },
                }
            }
            div.actions { a.button href=(folder_url(a)) target="_blank" rel="noopener" { "Open her folder in Drive" } }
        }
    }
}

/// The section's contents; the settings page wraps them in `#drive`, which is redrawn after
/// each sync.
pub fn section(v: &DriveView) -> Html {
    html! {
        section.card {
            h2 { "Google Drive" }
            p { "Optional. When on, this page saves a copy of the backup file, the pay statements, the year summaries and the CSV of pay runs to a folder named “Nanny payroll” in your own Google Drive, and the employee's own copies to a second folder that you can share with her. Nothing else. It can see only the files it made there." }
            @if !v.on {
                p.muted { "Off. Nothing leaves this browser." }
                div.actions { button type="button" data-action="drive-connect" { "Connect Google Drive" } }
            } @else {
                @if v.signed_in {
                    p role="status" { "Connected." }
                } @else {
                    p.flash.warn role="status" { "Sign in to Google again to keep saving. The sign-in lasts about an hour and ends when this page is reloaded." }
                }
                @if v.pending > 0 {
                    p.flash.warn #drive-pending { "Not saved to Drive yet (" (v.pending) " " @if v.pending == 1 { "file" } @else { "files" } ")" }
                } @else if v.signed_in {
                    p.flash.good #drive-pending { "All files are saved to Drive." }
                }
                (sharing(&v.sharing))
                @if let Some(e) = &v.last_error { p.flash.bad { "Last error: " (e) } }
                div.actions {
                    @if v.signed_in {
                        button type="button" data-action="drive-sync" { "Sync to Drive now" }
                    } @else {
                        button type="button" data-action="drive-connect" { "Reconnect Google Drive" }
                    }
                    button.secondary type="button" data-action="drive-disconnect" { "Disconnect" }
                }
                p.muted.small { "Disconnect stops saving and forgets the sign-in in this browser. The files already in your Drive stay there." }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn access(people: &[&str], open_to_others: bool) -> Option<Access> {
        Some(Access {
            folder: "abc".into(),
            people: people.iter().map(|p| p.to_string()).collect(),
            open_to_others,
        })
    }

    fn shared(hers: Option<Access>, own: Option<Access>) -> String {
        sharing(&Sharing { hers, own }).into_string()
    }

    #[test]
    fn her_folder_says_who_can_open_it() {
        let none = shared(access(&[], false), access(&[], false));
        assert!(none.contains("Only you can open it."));
        assert!(none.contains("https://drive.google.com/drive/folders/abc"));
        assert!(!none.contains("is shared"));
        let her = shared(access(&["her@example.com"], false), None);
        assert!(her.contains("Only you and her@example.com can open it."));
        let two = shared(access(&["a@example.com", "b@example.com"], false), None);
        assert!(two.contains("Shared with 2 people") && !two.contains("Only you"));
        let link = shared(access(&["her@example.com"], true), None);
        assert!(link.contains("Other people can open this folder") && !link.contains("Only you"));
        let link_only = shared(access(&[], true), None);
        assert!(!link_only.contains("Only you"));
        assert_eq!(shared(None, None), "");
    }

    #[test]
    fn warns_when_the_owners_own_folder_is_shared() {
        assert!(shared(None, access(&["her@example.com"], false)).contains("stop sharing it"));
        assert!(shared(None, access(&[], true)).contains("stop sharing it"));
        assert_eq!(shared(None, access(&[], false)), "");
    }

    #[test]
    fn off_offers_connect_only() {
        let h = section(&DriveView::default()).into_string();
        assert!(h.contains("Connect Google Drive"));
        assert!(!h.contains("Reconnect") && !h.contains("Disconnect") && !h.contains("Sync"));
        assert!(h.contains("Nothing leaves this browser."));
    }

    #[test]
    fn on_without_sign_in_asks_to_reconnect_and_counts_pending() {
        let h = section(&DriveView {
            on: true,
            signed_in: false,
            pending: 3,
            last_error: Some("x & y".into()),
            ..DriveView::default()
        })
        .into_string();
        assert!(h.contains("Reconnect Google Drive"));
        assert!(h.contains("Not saved to Drive yet (3 files)"));
        assert!(h.contains("Last error: x &amp; y"));
        assert!(!h.contains("Sync to Drive now"));
    }

    #[test]
    fn on_and_signed_in_offers_sync_and_disconnect() {
        let one = section(&DriveView {
            on: true,
            signed_in: true,
            pending: 1,
            ..DriveView::default()
        })
        .into_string();
        assert!(one.contains("Not saved to Drive yet (1 file)"));
        assert!(one.contains("Sync to Drive now") && one.contains("Disconnect"));
        let done = section(&DriveView {
            on: true,
            signed_in: true,
            ..DriveView::default()
        })
        .into_string();
        assert!(done.contains("All files are saved to Drive."));
    }
}
