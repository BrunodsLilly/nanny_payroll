//! Arrival and departure times: the buttons for today, the Times page, and one day's form.
//! Views only; `lib.rs` turns the taps and submits into use-case calls.

use maud::{Html, html};
use nanny_domain::{Date, Hours, Punctuality, TimeOfDay, WorkWeek, Workday, WorkedTime, by_week};

/// `7h 05m`
fn length(minutes: u32) -> String {
    format!("{}h {:02}m", minutes / 60, minutes % 60)
}

fn count(n: u32, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `Mon, 2026-12-28`
fn day_name(d: Date) -> String {
    format!("{}, {d}", d.weekday())
}

/// `Mon 12/28`, where the year is already on the page.
fn short_day(d: Date) -> String {
    format!("{} {}/{}", d.weekday(), d.month, d.day)
}

fn lateness(d: &Workday) -> Html {
    html! {
        @match d.minutes_late() {
            Some(0) => "On time",
            Some(n) => strong.late { (n) " min late" },
            None => "",
        }
    }
}

/// What opening a times file did, in a sentence or two.
pub fn imported(r: &nanny_app::TimesImport) -> String {
    let mut msg = format!(
        "Done. {} added, {} completed.",
        count(r.added as u32, "day"),
        r.filled
    );
    if !r.kept.is_empty() {
        let days: Vec<String> = r.kept.iter().map(|d| short_day(*d)).collect();
        msg.push_str(&format!(
            " The file has other times for {}; the ones here were kept.",
            days.join(", ")
        ));
    }
    msg
}

/// Today's card, at the top of the Pay and Times pages: one tap at the door, one when leaving.
pub fn today(date: Date, day: Option<&Workday>) -> Html {
    let arrived = day.and_then(|d| d.arrived);
    let left = day.and_then(|d| d.left);
    html! {
        section #today .card.today {
            h2 { "Today" }
            @if let (Some(d), Some(a)) = (day, arrived) {
                p { "Arrived " strong { (a.clock()) } @if let Some(l) = left { ", left " strong { (l.clock()) } } ". " (lateness(d)) }
            }
            div.actions {
                @if arrived.is_none() {
                    button type="button" data-action="arrived" { "Arrived now" }
                } @else if left.is_none() {
                    button type="button" data-action="left" { "Left now" }
                }
                a.button.secondary href={ "#/times/" (date) } { @if day.is_some() { "Correct" } @else { "Enter a time" } }
            }
        }
    }
}

/// The Times page. `days` newest first; `start` is the agreed start from Settings.
pub fn page(date: Date, days: &[Workday], start: Option<TimeOfDay>) -> Html {
    let since = date.add_days(-27).unwrap_or(date);
    let recent = Punctuality::of(days.iter().filter(|d| (since..=date).contains(&d.date)));
    html! {
        (today(date, days.iter().find(|d| d.date == date)))
        section.card {
            h2 { "Arrival and departure" }
            @match start {
                Some(t) => p.muted { "The day starts at " (t.clock()) ". " a href="#/settings" { "Change" } },
                None => p.flash.warn { "Set the usual start time in " a href="#/settings" { "Settings" } " to see late arrivals from then on." },
            }
            @if recent.days > 0 {
                p #punctuality { "Last 4 weeks: late " strong { (recent.late_days) " of " (count(recent.days, "day")) }
                    @if recent.late_days > 0 { ", " (count(recent.minutes_late, "minute")) " in all" } "." }
            }
            @if days.is_empty() { p { "No times yet." } }
            div.actions {
                a.button.secondary href="#/times/new" { "Add a day" }
                @if !days.is_empty() { button.secondary type="button" data-action="share-times" { "Send or save the times (CSV)" } }
            }
        }
        @for w in by_week(days) { (week(&w)) }
        section.card {
            details {
                summary { "Using two devices?" }
                p { "Times are saved in the browser where you tap. To bring them to the browser that has your pay weeks, send the file from the first one and open it here. It adds the days that are missing here and fills in missing times; times already here stay as they are." }
                label.file { "Choose times file" input type="file" accept=".csv,text/csv" data-import="times"; }
            }
        }
    }
}

fn week(w: &WorkWeek) -> Html {
    let p = Punctuality::of(&w.days);
    html! {
        section.card {
            h3 { "Week of " (w.monday) }
            div.scroll {
                table.list.times {
                    thead { tr { th { "Day" } th { "Arrived" } th { "Left" } th.num { "Time" } } }
                    tbody {
                        @for d in &w.days {
                            tr {
                                td { a href={ "#/times/" (d.date) } { (short_day(d.date)) } @if !d.note.is_empty() { small { (d.note) } } }
                                td { (or_dash(d.arrived)) small { (lateness(d)) } }
                                td { (or_dash(d.left)) }
                                td.num { @if let Some(m) = d.minutes() { (length(m)) } }
                            }
                        }
                        tr.total {
                            td colspan="3" { "Week" @if p.late_days > 0 { ", late " (count(p.late_days, "day")) } }
                            td.num { (length(w.minutes())) }
                        }
                    }
                }
            }
        }
    }
}

fn or_dash(t: Option<TimeOfDay>) -> String {
    t.map_or("—".to_string(), TimeOfDay::clock)
}

/// One day's form: a new day on `date`, or a correction of `day`.
pub fn day_form(date: Date, day: Option<&Workday>) -> Html {
    let value = |t: Option<TimeOfDay>| t.map(|t| t.to_string()).unwrap_or_default();
    html! {
        section.card {
            h2 { @if day.is_some() { "Correct " (day_name(date)) } @else { "Add a day" } }
            form data-form="workday" novalidate {
                @if day.is_some() { input type="hidden" name="editing" value=(date); }
                div.grid {
                    label { "Date" input type="date" name="date" required value=(date); }
                    label { "Arrived" input type="time" name="arrived" value=(value(day.and_then(|d| d.arrived))); }
                    label { "Left" input type="time" name="left" value=(value(day.and_then(|d| d.left))); }
                    label { "Note (optional)" input type="text" name="note" autocomplete="off" value=(day.map(|d| d.note.as_str()).unwrap_or_default()); }
                }
                div.actions {
                    button type="submit" { "Save" }
                    a.button.secondary href="#/times" { "Cancel" }
                    @if day.is_some() { button.danger type="button" data-action="delete-workday" data-id=(date) { "Delete" } }
                }
            }
        }
    }
}

/// Under the pay form's hours: what the recorded times add up to in its pay period.
pub fn hint(t: &WorkedTime) -> Html {
    html! {
        @if t.days > 0 {
            p { "Recorded times this pay period: " strong { (t.hours) " hours" } " over " (count(t.days, "day"))
                @if t.daily_overtime > Hours::ZERO { ", " (t.daily_overtime) " of them past 9 in a day" } ". "
                button.secondary.small type="button" data-action="use-times" data-hours=(t.hours) data-overtime=(t.daily_overtime) { "Use these hours" } }
        }
        @if !t.incomplete.is_empty() {
            p.flash.warn { "Not counted, a time is missing: "
                @for (i, d) in t.incomplete.iter().enumerate() { @if i > 0 { ", " } a href={ "#/times/" (d) } { (day_name(*d)) } } "." }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(date: &str, arrived: &str, left: &str) -> Workday {
        Workday {
            date: Date::parse(date).unwrap(),
            arrived: TimeOfDay::parse(arrived),
            left: TimeOfDay::parse(left),
            expected: TimeOfDay::parse("08:00"),
            note: "<b>bus</b>".into(),
        }
    }

    #[test]
    fn today_offers_the_next_tap_only() {
        let d = Date::parse("2026-03-03").unwrap();
        let (tap_in, tap_out) = (r#"data-action="arrived""#, r#"data-action="left""#);
        let h = today(d, None).into_string();
        assert!(h.contains(tap_in) && !h.contains(tap_out), "{h}");
        let h = today(d, Some(&day("2026-03-03", "08:12", ""))).into_string();
        assert!(!h.contains(tap_in) && h.contains(tap_out), "{h}");
        assert!(h.contains("8:12 AM") && h.contains("12 min late"), "{h}");
        let h = today(d, Some(&day("2026-03-03", "08:00", "16:00"))).into_string();
        assert!(!h.contains(tap_in) && !h.contains(tap_out), "{h}");
        assert!(h.contains("4:00 PM") && h.contains("On time"), "{h}");
    }

    #[test]
    fn the_page_sums_up_four_weeks_and_escapes_notes() {
        let date = Date::parse("2026-03-06").unwrap();
        let days = [
            day("2026-03-06", "08:12", "16:00"),
            day("2026-03-05", "08:00", "16:00"),
            day("2026-01-05", "09:00", "16:00"), // too old for the summary
        ];
        let h = page(date, &days, None).into_string();
        assert!(
            h.contains("late <strong>1 of 2 days</strong>, 12 minutes in all."),
            "{h}"
        );
        assert!(
            h.contains("Week of 2026-03-02") && h.contains("15h 48m"),
            "{h}"
        );
        assert!(h.contains("&lt;b&gt;bus") && !h.contains("<b>bus"), "{h}");
        assert!(h.contains("Set the usual start time"), "{h}");
    }

    #[test]
    fn the_hint_is_empty_without_times() {
        assert_eq!(hint(&WorkedTime::default()).into_string(), "");
    }
}
