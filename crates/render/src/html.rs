//! Documents as HTML. Reproduces the markup the statement and year pages had before the
//! document model, byte for byte. Every value is escaped by Maud; no inline styles or scripts,
//! so the web page's Content-Security-Policy still holds.

use maud::{Html, html};
use nanny_document::{Align, Block, Document, Grid, Kind, Line, LineKind, Slot, Styles, Text};

/// `doc` as HTML for use inside a page. `slots` fills the document's slots; a slot not given
/// renders nothing. Statements are `section.card.statement` (one per statement, split at page
/// breaks), the year is `section.card`.
pub fn html(doc: &Document, slots: &[(Slot, Html)]) -> Html {
    let class = match doc.kind {
        Kind::Statement | Kind::Statements => "card statement",
        Kind::Year | Kind::TaxForm => "card",
    };
    html! {
        @for part in doc.blocks.split(|b| *b == Block::PageBreak) {
            section class=(class) {
                @for b in part { (block_with(b, slots)) }
            }
        }
    }
}

/// One block on its own, with no slots (for example a pay slip in the page's preview).
pub fn block(b: &Block) -> Html {
    block_with(b, &[])
}

fn block_with(b: &Block, slots: &[(Slot, Html)]) -> Html {
    match b {
        Block::Heading { level: 2, text } => html! { h2 { (text) } },
        Block::Heading { text, .. } => html! { h3 { (text) } },
        Block::Facts(facts) => html! {
            dl.meta { @for (k, v) in facts { dt { (k) } dd { (text(v)) } } }
        },
        Block::Lines(rows) => lines(rows),
        Block::Grid(g) => grid(g),
        Block::Paragraph { text: t, styles } => match classes(*styles) {
            Some(c) => html! { p class=(c) { (text(t)) } },
            None => html! { p { (text(t)) } },
        },
        Block::PageBreak => html! {},
        Block::Slot(s) => slots
            .iter()
            .find(|(name, _)| name == s)
            .map(|(_, h)| h.clone())
            .unwrap_or_default(),
    }
}

fn text(t: &Text) -> Html {
    html! {
        @for r in &t.0 {
            @if r.bold { strong { (r.text) } } @else { (r.text) }
        }
    }
}

fn classes(s: Styles) -> Option<String> {
    let c: Vec<&str> = [(s.muted, "muted"), (s.small, "small"), (s.warning, "warn")]
        .into_iter()
        .filter_map(|(on, c)| on.then_some(c))
        .collect();
    (!c.is_empty()).then(|| c.join(" "))
}

fn lines(rows: &[Line]) -> Html {
    html! {
        table.slip {
            tbody {
                @for l in rows {
                    @let cells = html! {
                        td { (l.label) @if !l.note.is_empty() { small { (l.note) } } }
                        td.num { (l.amount) }
                    };
                    @match l.kind {
                        LineKind::Normal => tr { (cells) },
                        LineKind::Total => tr.total { (cells) },
                    }
                }
            }
        }
    }
}

fn grid(g: &Grid) -> Html {
    let table = html! {
        table.list {
            thead {
                tr {
                    @for c in &g.columns {
                        @match c.align {
                            Align::Left => th { (c.text) },
                            Align::Right => th.num { (c.text) },
                        }
                    }
                }
            }
            tbody {
                @for r in &g.rows {
                    @let last = r.cells.len().saturating_sub(1);
                    @let strong = g.emphasize_last_column && r.kind == LineKind::Normal;
                    @let cells = html! {
                        @for (i, c) in r.cells.iter().enumerate() {
                            @match (c.align, strong && i == last) {
                                (Align::Left, false) => td { (c.text) },
                                (Align::Left, true) => td.strong { (c.text) },
                                (Align::Right, false) => td.num { (c.text) },
                                (Align::Right, true) => td.num.strong { (c.text) },
                            }
                        }
                    };
                    @match r.kind {
                        LineKind::Normal => tr { (cells) },
                        LineKind::Total => tr.total { (cells) },
                    }
                }
            }
        }
    };
    if g.scroll {
        html! { div.scroll { (table) } }
    } else {
        table
    }
}
