//! The "Google Drive" section of the settings page. No inline scripts or styles (CSP).

use maud::{Html, html};

/// What the section shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DriveView {
    /// The owner connected Drive and has not disconnected.
    pub on: bool,
    /// A token is set and Drive has not asked for a new one.
    pub signed_in: bool,
    pub pending: usize,
    pub last_error: Option<String>,
}

/// The section's contents; the settings page wraps them in `#drive`, which is redrawn after
/// each sync.
pub fn section(v: &DriveView) -> Html {
    html! {
        section.card {
            h2 { "Google Drive" }
            p { "Optional. When on, this page saves a copy of the backup file, the pay statements, the year summaries and the CSV of pay runs to a folder named “Nanny payroll” in your own Google Drive, and nothing else. It can see only the files it made there." }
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
            last_error: None,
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
