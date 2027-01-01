//! The builders: read models in, documents out. All of the statement's and the year's wording
//! lives here.

use crate::format::{hrs, minus, pct, signed};
use crate::model::{
    Block, Cell, Document, Grid, GridRow, Kind, Line, LineKind, Slot, Styles, Text,
};
use nanny_app::{Statement, YearReport};
use nanny_domain::{Cents, Hours, PayResult, Totals};

fn line(label: &str, note: &str, amount: String) -> Line {
    Line {
        label: label.into(),
        note: note.into(),
        amount,
        kind: LineKind::Normal,
    }
}

fn total(label: &str, amount: String) -> Line {
    Line {
        label: label.into(),
        note: String::new(),
        amount,
        kind: LineKind::Total,
    }
}

fn heading(level: u8, text: impl Into<String>) -> Block {
    Block::Heading {
        level,
        text: text.into(),
    }
}

fn paragraph(text: impl Into<Text>, styles: Styles) -> Block {
    Block::Paragraph {
        text: text.into(),
        styles,
    }
}

/// The employee's pay slip: pay lines, deductions, net.
pub fn slip(r: &PayResult, rate: Cents) -> Block {
    let ot_rate = Cents((rate.0 * 3 + 1) / 2);
    let mut rows = vec![line(
        "Regular pay",
        &format!("{} at {}", hrs(r.regular_hours), rate),
        r.regular_pay.to_string(),
    )];
    if r.overtime_hours.0 > 0 {
        rows.push(line(
            "Overtime pay",
            &format!("{} at {}", hrs(r.overtime_hours), ot_rate),
            r.overtime_pay.to_string(),
        ));
    }
    if r.sick_hours.0 > 0 {
        rows.push(line(
            "Sick pay",
            &format!("{} at {}", hrs(r.sick_hours), rate),
            r.sick_pay.to_string(),
        ));
    }
    if r.bonus_pay.0 > 0 {
        rows.push(line("Bonus", "", r.bonus_pay.to_string()));
    }
    rows.push(total("Gross pay", r.gross.to_string()));
    rows.push(line("Social Security", "6.2%", minus(r.social_security)));
    rows.push(line("Medicare", "1.45%", minus(r.medicare)));
    rows.push(line("California SDI", "", minus(r.sdi)));
    if r.federal_income_tax.0 > 0 {
        rows.push(line("Federal income tax", "", minus(r.federal_income_tax)));
    }
    if r.california_income_tax.0 > 0 {
        rows.push(line(
            "California income tax",
            "",
            minus(r.california_income_tax),
        ));
    }
    rows.push(total("Net pay", r.net.to_string()));
    Block::Lines(rows)
}

/// The employer's side of one week: what to set aside.
pub fn employer(r: &PayResult) -> Block {
    Block::Lines(vec![
        line(
            "Withheld from pay",
            "paid to the IRS and EDD for the employee",
            r.withheld.to_string(),
        ),
        line(
            "Your Social Security and Medicare",
            "7.65% match",
            (r.employer_social_security + r.employer_medicare).to_string(),
        ),
        line(
            "Federal unemployment (FUTA)",
            "on the first $7,000 of wages each year",
            r.futa.to_string(),
        ),
        line(
            "California UI and ETT",
            "on the first $7,000 of wages each year",
            (r.ca_ui + r.ca_ett).to_string(),
        ),
        total("Move to tax savings", r.set_aside.to_string()),
    ])
}

fn name_or_hint(name: &str) -> Text {
    if name.is_empty() {
        Text::plain("(set in Settings)")
    } else {
        Text::plain(name)
    }
}

/// A California itemized wage statement (Labor Code 226) for one week.
pub fn statement(st: &Statement) -> Document {
    Document {
        title: format!("Pay statement {}", st.run.input.pay_date),
        kind: Kind::Statement,
        blocks: statement_blocks(st, true, false),
    }
}

/// The employee's copy of a statement: the same, without the employer's private note and the
/// amount the employer recorded as sent.
pub fn statement_for_employee(st: &Statement) -> Document {
    Document {
        title: format!("Pay statement {}", st.run.input.pay_date),
        kind: Kind::Statement,
        blocks: statement_blocks(st, false, true),
    }
}

fn optional<T: std::fmt::Display>(v: &Option<T>) -> Text {
    match v {
        Some(v) => Text::plain(v.to_string()),
        None => Text::plain("(set in Settings)"),
    }
}

fn statement_blocks(st: &Statement, actions: bool, employee_copy: bool) -> Vec<Block> {
    let run = &st.run;
    let r = &run.result;
    let s = &run.settings;
    let ytd = &st.ytd;
    let balance = ytd.sick_balance();
    let mut blocks = Vec::new();
    if actions {
        blocks.push(Block::Slot(Slot::StatementActions));
    }
    blocks.push(heading(2, "Pay statement"));
    blocks.push(Block::Facts(vec![
        ("Employer".into(), name_or_hint(&st.profile.employer_name)),
        (
            "Employer address".into(),
            optional(&st.profile.employer_address),
        ),
        ("Employee".into(), name_or_hint(&st.profile.employee_name)),
        (
            "Employee SSN".into(),
            optional(&st.profile.employee_ssn_last4),
        ),
        ("Pay period".into(), {
            let (start, end) = run.input.period();
            Text::plain(format!("{start} to {end}"))
        }),
        (
            "Pay date".into(),
            Text::plain(run.input.pay_date.to_string()),
        ),
        (
            "Hourly rate".into(),
            Text::plain(format!("{} regular; overtime at 1.5x", s.hourly_rate)),
        ),
        (
            "Total hours worked".into(),
            Text::plain(run.input.hours.to_string()),
        ),
    ]));
    blocks.push(slip(r, s.hourly_rate));
    blocks.push(heading(
        3,
        format!(
            "Year to date ({}, through this pay date)",
            run.input.pay_date.year
        ),
    ));
    blocks.push(Block::Lines(vec![
        line("Gross pay", "", ytd.gross.to_string()),
        line("Withheld", "", ytd.withheld.to_string()),
        line("Net pay", "", ytd.net.to_string()),
    ]));
    blocks.push(heading(3, "Paid sick leave"));
    blocks.push(paragraph(
        Text::plain(format!(
            "Accrued this week: {}. This year: {} accrued, {} used, ",
            hrs(r.sick_hours_accrued),
            hrs(ytd.sick_hours_accrued),
            hrs(ytd.sick_hours_used)
        ))
        .bold(format!("{} hours available", Hours(balance.max(0) as u32)))
        .then("."),
        Styles::PLAIN,
    ));
    if let (false, Some(sent)) = (employee_copy, run.input.amount_sent) {
        let mut t = format!("Recorded as sent: {sent}");
        if sent != r.net {
            t.push_str(&format!(" ({} vs net)", signed(sent - r.net)));
        }
        blocks.push(paragraph(t, Styles::MUTED));
    }
    if !employee_copy && !run.input.note.is_empty() {
        blocks.push(paragraph(
            format!("Note: {}", run.input.note),
            Styles::MUTED,
        ));
    }
    let on_off = |b: bool| if b { "on" } else { "off" };
    blocks.push(paragraph(
        format!(
            "Withholding: federal {}, California {} ({} allowance{}). CA SDI {}.",
            on_off(s.withhold_federal),
            on_off(s.withhold_california),
            s.ca_allowances,
            if s.ca_allowances == 1 { "" } else { "s" },
            pct(s.sdi_bp)
        ),
        Styles::MUTED_SMALL,
    ));
    blocks
}

/// The year by quarter, with W-2 figures.
pub fn year(rep: &YearReport) -> Document {
    let sum = &rep.summary;
    let q = &sum.quarters;
    let t = &sum.year_total;
    let w2 = sum.w2();
    let row = |label: &str, kind: LineKind, f: &dyn Fn(&Totals) -> String| GridRow {
        cells: std::iter::once(Cell::left(label))
            .chain(
                q.iter()
                    .chain(std::iter::once(t))
                    .map(|x| Cell::right(f(x))),
            )
            .collect(),
        kind,
    };
    let normal = LineKind::Normal;
    let grid = Grid {
        columns: std::iter::once(Cell::left(""))
            .chain(["Q1", "Q2", "Q3", "Q4", "Year"].map(Cell::right))
            .collect(),
        rows: vec![
            row("Pay weeks", normal, &|x| x.pay_runs.to_string()),
            row("Hours", normal, &|x| x.hours.to_string()),
            row("Gross wages", normal, &|x| x.gross.to_string()),
            row("Social Security withheld", normal, &|x| {
                x.social_security.to_string()
            }),
            row("Medicare withheld", normal, &|x| x.medicare.to_string()),
            row("CA SDI withheld", normal, &|x| x.sdi.to_string()),
            row("Federal income tax withheld", normal, &|x| {
                x.federal_income_tax.to_string()
            }),
            row("CA income tax withheld", normal, &|x| {
                x.california_income_tax.to_string()
            }),
            row("Net pay", normal, &|x| x.net.to_string()),
            row("Sent minus net (recorded weeks)", normal, &|x| {
                signed(x.sent_minus_net)
            }),
            row("Your Social Security + Medicare", normal, &|x| {
                (x.employer_social_security + x.employer_medicare).to_string()
            }),
            row("FUTA", normal, &|x| x.futa.to_string()),
            row("CA UI", normal, &|x| x.ca_ui.to_string()),
            row("CA ETT", normal, &|x| x.ca_ett.to_string()),
            row("Owed to the EDD", LineKind::Total, &|x| {
                x.edd_total().to_string()
            }),
            row("Owed to the IRS", LineKind::Total, &|x| {
                x.irs_total().to_string()
            }),
        ],
        emphasize_last_column: true,
        scroll: true,
    };
    let w2_line = |label: &str, c: Cents| line(label, "", c.to_string());
    Document {
        title: format!("{} summary", sum.year),
        kind: Kind::Year,
        blocks: vec![
            heading(2, format!("{} summary", sum.year)),
            Block::Slot(Slot::YearLinks),
            Block::Grid(grid),
            heading(3, "W-2 figures"),
            Block::Lines(vec![
                w2_line("Box 1 Wages", w2.box1_wages),
                w2_line(
                    "Box 2 Federal income tax withheld",
                    w2.box2_federal_income_tax,
                ),
                w2_line("Box 3 Social Security wages", w2.box3_social_security_wages),
                w2_line(
                    "Box 4 Social Security tax withheld",
                    w2.box4_social_security_tax,
                ),
                w2_line("Box 5 Medicare wages", w2.box5_medicare_wages),
                w2_line("Box 6 Medicare tax withheld", w2.box6_medicare_tax),
                w2_line("Box 14 CA SDI", w2.box14_ca_sdi),
                w2_line("Box 16 State wages", w2.box16_state_wages),
                w2_line("Box 17 State income tax", w2.box17_state_income_tax),
            ]),
            paragraph(
                "Totals use each week's pay date. FUTA, UI and ETT stop at $7,000 of wages a year. Check against IRS Schedule H and the EDD before filing.",
                Styles::MUTED_SMALL,
            ),
        ],
    }
}

/// Every statement of the year in one document, in pay-date order, a page break between
/// statements. No slots. A year with no runs says so.
pub fn statements(rep: &YearReport) -> Document {
    let mut blocks = Vec::new();
    for (i, st) in rep.statements.iter().enumerate() {
        if i > 0 {
            blocks.push(Block::PageBreak);
        }
        blocks.extend(statement_blocks(st, false, false));
    }
    if blocks.is_empty() {
        blocks.push(heading(2, "Pay statements"));
        blocks.push(paragraph(
            format!("No pay weeks in {}.", rep.year()),
            Styles::MUTED,
        ));
    }
    Document {
        title: format!("Pay statements {}", rep.year()),
        kind: Kind::Statements,
        blocks,
    }
}
