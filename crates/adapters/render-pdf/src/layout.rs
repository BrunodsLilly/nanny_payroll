//! Page layout: a document's blocks as positioned text and rules on US Letter pages. Coordinates
//! are points from the top left. Knows nothing of fonts beyond a width function, and nothing of
//! PDF.

use crate::{PAGE_HEIGHT, PAGE_WIDTH};
use nanny_document::{Align, Block, Document, Grid, Line, LineKind, Styles, Text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Color(pub u8, pub u8, pub u8);

/// The page's colors, as in the HTML files' stylesheet.
const INK: Color = Color(0x1d, 0x1d, 0x1b);
const MUTED: Color = Color(0x6b, 0x6a, 0x66);
const LINE: Color = Color(0xe4, 0xe0, 0xd6);
const WARN: Color = Color(0x8a, 0x5a, 0x00);

const MARGIN: f32 = 54.0;
const LEFT: f32 = MARGIN;
const RIGHT: f32 = PAGE_WIDTH - MARGIN;
const WIDTH: f32 = RIGHT - LEFT;
/// Where content starts, under the running title.
const TOP: f32 = MARGIN + 22.0;
/// Where content must end, above the page number.
const BOTTOM: f32 = PAGE_HEIGHT - MARGIN - 16.0;
/// Pay slips are narrower than the page, to keep labels near their amounts.
const LINES_WIDTH: f32 = 432.0;

const BODY: f32 = 10.0;
const SMALL: f32 = 8.5;
const H2: f32 = 15.0;
const H3: f32 = 11.5;
/// Line height, as a multiple of the font size.
const LEADING: f32 = 1.35;
/// Baseline below the top of a line box, as a multiple of the font size.
const ASCENT: f32 = 1.0;
/// Space inside table rows, above and below the text.
const PAD: f32 = 3.5;
/// Space between table columns.
const GAP: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Op {
    Text {
        x: f32,
        baseline: f32,
        size: f32,
        bold: bool,
        color: Color,
        text: String,
    },
    Rule {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Color,
    },
}

/// Width of a string, bold or not, at a font size.
pub(crate) type Measure<'a> = &'a dyn Fn(&str, bool, f32) -> f32;

/// A piece of a laid-out line: offset from the line's start, text, bold.
type Piece = (f32, String, bool);

/// `doc` as pages of drawing operations. Always at least one page.
pub(crate) fn layout(doc: &Document, measure: Measure<'_>) -> Vec<Vec<Op>> {
    let mut l = Layout {
        measure,
        pages: vec![Vec::new()],
        y: TOP,
        fresh: true,
    };
    for b in &doc.blocks {
        l.block(b);
    }
    let n = l.pages.len();
    for (i, page) in l.pages.iter_mut().enumerate() {
        page.insert(
            0,
            Op::Text {
                x: LEFT,
                baseline: MARGIN + SMALL,
                size: SMALL,
                bold: false,
                color: MUTED,
                text: doc.title.clone(),
            },
        );
        let label = format!("Page {} of {n}", i + 1);
        let w = measure(&label, false, SMALL);
        page.push(Op::Text {
            x: RIGHT - w,
            baseline: PAGE_HEIGHT - MARGIN,
            size: SMALL,
            bold: false,
            color: MUTED,
            text: label,
        });
    }
    l.pages
}

struct Layout<'a> {
    measure: Measure<'a>,
    pages: Vec<Vec<Op>>,
    /// Top of the next thing on the current page.
    y: f32,
    /// Nothing drawn on the current page yet.
    fresh: bool,
}

impl Layout<'_> {
    fn new_page(&mut self) {
        self.pages.push(Vec::new());
        self.y = TOP;
        self.fresh = true;
    }

    /// Make room for `h` points, on a new page if needed (unless this page is empty: a block
    /// taller than a page is drawn anyway and runs off it).
    fn room(&mut self, h: f32) {
        if !self.fresh && self.y + h > BOTTOM {
            self.new_page();
        }
    }

    /// Vertical space, dropped at the top of a page.
    fn space(&mut self, h: f32) {
        if !self.fresh {
            self.y += h;
        }
    }

    fn push(&mut self, op: Op) {
        self.fresh = false;
        self.pages.last_mut().expect("a page").push(op);
    }

    fn text(&mut self, x: f32, top: f32, size: f32, bold: bool, color: Color, text: &str) {
        if text.is_empty() {
            return;
        }
        self.push(Op::Text {
            x,
            baseline: top + size * ASCENT,
            size,
            bold,
            color,
            text: text.to_string(),
        });
    }

    fn rule(&mut self, x: f32, y: f32, width: f32, height: f32, color: Color) {
        self.push(Op::Rule {
            x,
            y,
            width,
            height,
            color,
        });
    }

    fn width(&self, s: &str, bold: bool, size: f32) -> f32 {
        (self.measure)(s, bold, size)
    }

    fn block(&mut self, b: &Block) {
        match b {
            Block::Heading { level, text } => {
                let (size, before) = if *level <= 2 { (H2, 8.0) } else { (H3, 12.0) };
                let lines = self.wrap(&Text::plain(text.as_str()), size, WIDTH, true);
                let h = lines.len() as f32 * size * LEADING;
                // Keep a heading with at least two lines of what follows.
                self.room(before + h + 2.0 * BODY * LEADING);
                self.space(before);
                self.draw_lines(&lines, LEFT, size, INK);
                self.y += 3.0;
            }
            Block::Facts(facts) => self.facts(facts),
            Block::Lines(rows) => self.lines(rows),
            Block::Grid(g) => self.grid(g),
            Block::Paragraph { text, styles } => self.paragraph(text, *styles),
            Block::PageBreak => {
                if !self.fresh {
                    self.new_page();
                }
            }
            Block::Slot(_) => {}
        }
    }

    /// Lines of pieces at `size`, top at `self.y`, advancing it.
    fn draw_lines(&mut self, lines: &[Vec<Piece>], x: f32, size: f32, color: Color) {
        for line in lines {
            let top = self.y;
            for (dx, s, bold) in line {
                self.text(x + dx, top, size, *bold, color, s);
            }
            self.y += size * LEADING;
        }
    }

    fn facts(&mut self, facts: &[(String, Text)]) {
        let label_w = facts
            .iter()
            .map(|(k, _)| self.width(k, true, BODY))
            .fold(0.0, f32::max)
            .min(WIDTH / 3.0);
        let value_x = LEFT + label_w + 2.0 * GAP;
        let value_w = RIGHT - value_x;
        for (k, v) in facts {
            let label = self.wrap(&Text::plain(k.as_str()), BODY, label_w, true);
            let value = self.wrap(v, BODY, value_w, false);
            let h = label.len().max(value.len()) as f32 * BODY * LEADING + 2.0;
            self.room(h);
            let top = self.y;
            self.draw_lines(&label, LEFT, BODY, INK);
            self.y = top;
            self.draw_lines(&value, value_x, BODY, INK);
            self.y = top + h;
        }
        self.y += 6.0;
    }

    fn lines(&mut self, rows: &[Line]) {
        let width = WIDTH.min(LINES_WIDTH);
        let right = LEFT + width;
        self.space(4.0);
        for row in rows {
            let total = row.kind == LineKind::Total;
            let amount_w = self.width(&row.amount, total, BODY);
            let label_w = width - amount_w - GAP;
            let label = self.wrap(&Text::plain(row.label.as_str()), BODY, label_w, total);
            let note = if row.note.is_empty() {
                Vec::new()
            } else {
                self.wrap(&Text::plain(row.note.as_str()), SMALL, label_w, false)
            };
            let h = 2.0 * PAD
                + label.len() as f32 * BODY * LEADING
                + note.len() as f32 * SMALL * LEADING;
            self.room(h);
            let top = self.y;
            if total {
                self.rule(LEFT, top - 0.75, width, 1.5, INK);
            }
            self.y = top + PAD;
            // Label, then amount, then note: the order text is read back in.
            self.draw_lines(&label[..1], LEFT, BODY, INK);
            self.text(right - amount_w, top + PAD, BODY, total, INK, &row.amount);
            self.draw_lines(&label[1..], LEFT, BODY, INK);
            self.draw_lines(&note, LEFT, SMALL, MUTED);
            self.y = top + h;
            self.rule(LEFT, self.y - 0.25, width, 0.5, LINE);
        }
        self.y += 8.0;
    }

    fn grid(&mut self, g: &Grid) {
        let cols = g.columns.len();
        if cols == 0 {
            return;
        }
        // The smallest size, from 9 points down, at which every column but the first fits at
        // its natural width and leaves the first at least a third of the page.
        let mut size = 9.0;
        let mut widths = Vec::new();
        while size >= 6.0 {
            widths = (0..cols)
                .map(|i| {
                    let head = self.width(&g.columns[i].text, true, size);
                    g.rows
                        .iter()
                        .filter_map(|r| r.cells.get(i))
                        .map(|c| self.width(&c.text, true, size))
                        .fold(head, f32::max)
                })
                .collect();
            let rest: f32 = widths[1..].iter().sum::<f32>() + GAP * (cols - 1) as f32;
            if WIDTH - rest >= WIDTH / 3.0 || size <= 6.0 {
                widths[0] = (WIDTH - rest).max(WIDTH / 6.0);
                break;
            }
            size -= 0.5;
        }
        // Column starts.
        let mut xs = Vec::with_capacity(cols);
        let mut x = LEFT;
        for w in &widths {
            xs.push(x);
            x += w + GAP;
        }
        self.space(4.0);
        let header: Vec<(String, Align, bool)> = g
            .columns
            .iter()
            .map(|c| (c.text.clone(), c.align, true))
            .collect();
        self.grid_row(&header, &xs, &widths, size, false, true);
        for r in &g.rows {
            let total = r.kind == LineKind::Total;
            let last = r.cells.len().saturating_sub(1);
            let cells: Vec<(String, Align, bool)> = r
                .cells
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let bold = total || (g.emphasize_last_column && i == last);
                    (c.text.clone(), c.align, bold)
                })
                .collect();
            let h = self.row_height(&cells, &widths, size);
            if !self.fresh && self.y + h > BOTTOM {
                self.new_page();
                self.grid_row(&header, &xs, &widths, size, false, true);
            }
            self.grid_row(&cells, &xs, &widths, size, total, false);
        }
        self.y += 8.0;
    }

    fn row_height(&self, cells: &[(String, Align, bool)], widths: &[f32], size: f32) -> f32 {
        let lines = cells
            .iter()
            .zip(widths)
            .map(|((s, _, bold), w)| self.wrap(&Text::plain(s.as_str()), size, *w, *bold).len())
            .max()
            .unwrap_or(1)
            .max(1);
        2.0 * PAD + lines as f32 * size * LEADING
    }

    /// One row of a grid.
    fn grid_row(
        &mut self,
        cells: &[(String, Align, bool)],
        xs: &[f32],
        widths: &[f32],
        size: f32,
        total: bool,
        header: bool,
    ) {
        let h = self.row_height(cells, widths, size);
        self.room(h);
        let top = self.y;
        let full =
            xs.last().copied().unwrap_or(LEFT) + widths.last().copied().unwrap_or(0.0) - LEFT;
        if total {
            self.rule(LEFT, top - 0.75, full, 1.5, INK);
        }
        for (((s, align, bold), x), w) in cells.iter().zip(xs).zip(widths) {
            self.y = top + PAD;
            match align {
                Align::Left => {
                    let lines = self.wrap(&Text::plain(s.as_str()), size, *w, *bold);
                    self.draw_lines(&lines, *x, size, INK);
                }
                Align::Right => {
                    let tw = self.width(s, *bold, size);
                    self.text(x + w - tw, top + PAD, size, *bold, INK, s);
                }
            }
        }
        self.y = top + h;
        let (rule_h, color) = if header { (1.0, INK) } else { (0.5, LINE) };
        self.rule(LEFT, self.y - rule_h / 2.0, full, rule_h, color);
    }

    fn paragraph(&mut self, text: &Text, styles: Styles) {
        let size = if styles.small { SMALL } else { BODY };
        let color = if styles.warning {
            WARN
        } else if styles.muted {
            MUTED
        } else {
            INK
        };
        let lines = self.wrap(text, size, WIDTH, false);
        self.space(2.0);
        for line in lines {
            self.room(size * LEADING);
            self.draw_lines(&[line], LEFT, size, color);
        }
        self.y += 5.0;
    }

    /// `text` broken into lines no wider than `width` at `size`, at spaces (a word wider than
    /// the line is broken between characters). `bold` makes every run bold.
    fn wrap(&self, text: &Text, size: f32, width: f32, bold: bool) -> Vec<Vec<Piece>> {
        // Words: runs of non-space text, each a list of (text, bold) parts, since a word can
        // span runs ("available" then ".").
        let mut words: Vec<Vec<(String, bool)>> = Vec::new();
        let mut open = false;
        for run in &text.0 {
            let b = bold || run.bold;
            for (i, part) in run.text.split(' ').enumerate() {
                if i > 0 {
                    open = false;
                }
                if part.is_empty() {
                    continue;
                }
                if open {
                    words
                        .last_mut()
                        .expect("an open word")
                        .push((part.into(), b));
                } else {
                    words.push(vec![(part.into(), b)]);
                    open = true;
                }
            }
        }
        let mut lines: Vec<Vec<Piece>> = Vec::new();
        let mut line: Vec<Piece> = Vec::new();
        let mut x = 0.0;
        for word in words {
            let ww: f32 = word.iter().map(|(s, b)| self.width(s, *b, size)).sum();
            let space = if line.is_empty() {
                0.0
            } else {
                self.width(" ", false, size)
            };
            if !line.is_empty() && x + space + ww > width {
                lines.push(std::mem::take(&mut line));
                x = 0.0;
            }
            if line.is_empty() && ww > width {
                // Too long for any line: break between characters.
                for (s, b) in word {
                    for c in s.chars() {
                        let cw = self.width(c.encode_utf8(&mut [0; 4]), b, size);
                        if x > 0.0 && x + cw > width {
                            lines.push(std::mem::take(&mut line));
                            x = 0.0;
                        }
                        append(&mut line, x, &c.to_string(), b);
                        x += cw;
                    }
                }
                continue;
            }
            if !line.is_empty() {
                let b = line.last().map(|p| p.2).unwrap_or(false);
                append(&mut line, x, " ", b);
                x += space;
            }
            for (s, b) in word {
                let w = self.width(&s, b, size);
                append(&mut line, x, &s, b);
                x += w;
            }
        }
        if !line.is_empty() || lines.is_empty() {
            lines.push(line);
        }
        lines
    }
}

/// Add text at offset `x` to a line, joining the previous piece when the weight matches.
fn append(line: &mut Vec<Piece>, x: f32, s: &str, bold: bool) {
    match line.last_mut() {
        Some(last) if last.2 == bold => last.1.push_str(s),
        _ => line.push((x, s.to_string(), bold)),
    }
}
