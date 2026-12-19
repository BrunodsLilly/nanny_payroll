//! Each builder's structure and figures, checked against the domain on synthetic runs.

use crate::test_support::{self, YEAR};
use crate::*;
use nanny_app::{Profile, YearReport};
use nanny_domain::{Cents, Hours, PaySettings, WeekInput};

fn lines(b: &Block) -> &[Line] {
    match b {
        Block::Lines(l) => l,
        other => panic!("expected lines, got {other:?}"),
    }
}

fn find_lines<'a>(doc: &'a Document, first_label: &str) -> &'a [Line] {
    doc.blocks
        .iter()
        .find_map(|b| match b {
            Block::Lines(l) if l.first().is_some_and(|x| x.label == first_label) => {
                Some(l.as_slice())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no lines starting with {first_label}"))
}

fn amount<'a>(rows: &'a [Line], label: &str) -> Option<&'a str> {
    rows.iter()
        .find(|l| l.label == label)
        .map(|l| l.amount.as_str())
}

fn paragraphs(doc: &Document) -> Vec<(String, Styles)> {
    doc.blocks
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph { text, styles } => Some((text.to_plain(), *styles)),
            _ => None,
        })
        .collect()
}

fn facts(doc: &Document) -> Vec<(String, String)> {
    doc.blocks
        .iter()
        .find_map(|b| match b {
            Block::Facts(f) => Some(f.iter().map(|(k, v)| (k.clone(), v.to_plain())).collect()),
            _ => None,
        })
        .expect("facts")
}

/// Overtime, sick hours, an amount sent that differs from net, a note.
fn busy_week() -> WeekInput {
    let mut w = test_support::week(0);
    w.amount_sent = Some(Cents(98_000));
    w
}

#[test]
fn statement_structure_and_figures() {
    let p = test_support::profile();
    let st = test_support::statement(&p, busy_week());
    let r = &st.run.result;
    assert!(r.overtime_hours.0 > 0 && r.sick_hours.0 > 0);
    let doc = statement(&st);

    assert_eq!(doc.kind, Kind::Statement);
    assert_eq!(
        doc.title,
        format!("Pay statement {}", st.run.input.pay_date)
    );
    assert_eq!(doc.blocks[0], Block::Slot(Slot::StatementActions));
    assert_eq!(
        doc.blocks[1],
        Block::Heading {
            level: 2,
            text: "Pay statement".into()
        }
    );

    let f = facts(&doc);
    assert_eq!(f[0], ("Employer".into(), "Test Household".into()));
    assert_eq!(f[1], ("Employee".into(), "Test Employee".into()));
    assert_eq!(f[2], ("Pay date".into(), st.run.input.pay_date.to_string()));
    assert_eq!(
        f[3].1,
        format!("{} regular; overtime at 1.5x", p.pay.hourly_rate)
    );
    assert_eq!(f[4].1, st.run.input.hours.to_string());

    let slip = lines(&doc.blocks[3]);
    assert_eq!(
        amount(slip, "Regular pay"),
        Some(&*r.regular_pay.to_string())
    );
    assert_eq!(
        amount(slip, "Overtime pay"),
        Some(&*r.overtime_pay.to_string())
    );
    assert_eq!(amount(slip, "Sick pay"), Some(&*r.sick_pay.to_string()));
    assert_eq!(amount(slip, "Gross pay"), Some(&*r.gross.to_string()));
    assert_eq!(
        amount(slip, "Social Security"),
        Some(&*minus(r.social_security))
    );
    assert_eq!(amount(slip, "Medicare"), Some(&*minus(r.medicare)));
    assert_eq!(amount(slip, "California SDI"), Some(&*minus(r.sdi)));
    assert_eq!(
        amount(slip, "Federal income tax"),
        Some(&*minus(r.federal_income_tax))
    );
    assert_eq!(
        amount(slip, "California income tax"),
        Some(&*minus(r.california_income_tax))
    );
    assert_eq!(amount(slip, "Net pay"), Some(&*r.net.to_string()));
    let totals: Vec<&str> = slip
        .iter()
        .filter(|l| l.kind == LineKind::Total)
        .map(|l| l.label.as_str())
        .collect();
    assert_eq!(totals, ["Gross pay", "Net pay"]);
    assert_eq!(slip[1].note, format!("{} at $38.25", hrs(r.overtime_hours)));

    let ytd = find_lines(&doc, "Gross pay");
    assert_eq!(amount(ytd, "Gross pay"), Some(&*st.ytd.gross.to_string()));
    assert_eq!(amount(ytd, "Withheld"), Some(&*st.ytd.withheld.to_string()));
    assert_eq!(amount(ytd, "Net pay"), Some(&*st.ytd.net.to_string()));

    let ps = paragraphs(&doc);
    assert!(ps[0].0.starts_with(&format!(
        "Accrued this week: {}.",
        hrs(r.sick_hours_accrued)
    )));
    assert!(ps[0].0.ends_with("0 hours available."), "{}", ps[0].0);
    let sent = Cents(98_000);
    assert_eq!(
        ps[1],
        (
            format!("Recorded as sent: {sent} ({} vs net)", signed(sent - r.net)),
            Styles::MUTED
        )
    );
    assert_eq!(
        ps[2],
        ("Note: Synthetic note 0 & <test>".into(), Styles::MUTED)
    );
    assert_eq!(
        ps[3],
        (
            "Withholding: federal on, California on (1 allowance). CA SDI 1.3%.".into(),
            Styles::MUTED_SMALL
        )
    );
    // The balance is the only bold run.
    let bold: Vec<&Block> = doc
        .blocks
        .iter()
        .filter(|b| matches!(b, Block::Paragraph { text, .. } if text.0.iter().any(|r| r.bold)))
        .collect();
    assert_eq!(bold.len(), 1);
}

#[test]
fn statement_with_empty_names_and_withholding_off() {
    let p = Profile {
        employee_name: String::new(),
        employer_name: String::new(),
        pay: PaySettings {
            hourly_rate: Cents(2333),
            withhold_federal: false,
            withhold_california: false,
            ca_allowances: 2,
            ..PaySettings::default()
        },
    };
    let input = WeekInput {
        pay_date: test_support::friday(4),
        hours: Hours(4000),
        amount_sent: None,
        ..WeekInput::default()
    };
    let st = test_support::statement(&p, input);
    let doc = statement(&st);
    let f = facts(&doc);
    assert_eq!(f[0].1, "(set in Settings)");
    assert_eq!(f[1].1, "(set in Settings)");
    let slip = lines(&doc.blocks[3]);
    assert_eq!(amount(slip, "Federal income tax"), None);
    assert_eq!(amount(slip, "California income tax"), None);
    assert_eq!(amount(slip, "Overtime pay"), None);
    assert_eq!(amount(slip, "Sick pay"), None);
    let ps = paragraphs(&doc);
    assert_eq!(ps.len(), 2, "no amount sent, no note");
    assert_eq!(
        ps[1].0,
        "Withholding: federal off, California off (2 allowances). CA SDI 1.3%."
    );
}

#[test]
fn amount_sent_equal_to_net_shows_no_difference() {
    let p = test_support::profile();
    let mut st = test_support::statement(&p, test_support::week(1));
    st.run.input.amount_sent = Some(st.run.result.net);
    let ps = paragraphs(&statement(&st));
    assert_eq!(ps[1].0, format!("Recorded as sent: {}", st.run.result.net));
}

#[test]
fn titles_never_hold_names() {
    let rep = test_support::year(3);
    for doc in [statement(&rep.statements[0]), year(&rep), statements(&rep)] {
        assert!(!doc.title.contains("Test"), "{}", doc.title);
    }
    assert_eq!(year(&rep).title, "2026 summary");
    assert_eq!(statements(&rep).title, "Pay statements 2026");
}

#[test]
fn year_structure_and_figures() {
    let rep = test_support::year(52);
    let sum = &rep.summary;
    let doc = year(&rep);
    assert_eq!(doc.kind, Kind::Year);
    assert_eq!(
        doc.blocks[0],
        Block::Heading {
            level: 2,
            text: "2026 summary".into()
        }
    );
    assert_eq!(doc.blocks[1], Block::Slot(Slot::YearLinks));
    let Block::Grid(g) = &doc.blocks[2] else {
        panic!("grid")
    };
    assert!(g.emphasize_last_column && g.scroll);
    let head: Vec<&str> = g.columns.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(head, ["", "Q1", "Q2", "Q3", "Q4", "Year"]);
    assert_eq!(g.rows.len(), 16);
    assert!(g.rows.iter().all(|r| r.cells.len() == 6));
    assert!(
        g.rows.iter().all(|r| r.cells[0].align == Align::Left
            && r.cells[1..].iter().all(|c| c.align == Align::Right))
    );
    let row = |label: &str| {
        g.rows
            .iter()
            .find(|r| r.cells[0].text == label)
            .unwrap_or_else(|| panic!("{label}"))
    };
    let values = |label: &str| -> Vec<String> {
        row(label).cells[1..]
            .iter()
            .map(|c| c.text.clone())
            .collect()
    };
    let all = |f: &dyn Fn(&nanny_domain::Totals) -> String| -> Vec<String> {
        sum.quarters
            .iter()
            .chain([&sum.year_total])
            .map(f)
            .collect()
    };
    assert_eq!(values("Pay weeks"), all(&|t| t.pay_runs.to_string()));
    assert_eq!(values("Pay weeks")[4], "52");
    assert_eq!(values("Gross wages"), all(&|t| t.gross.to_string()));
    assert_eq!(values("Net pay"), all(&|t| t.net.to_string()));
    assert_eq!(
        values("Sent minus net (recorded weeks)"),
        all(&|t| signed(t.sent_minus_net))
    );
    assert_eq!(
        values("Owed to the EDD"),
        all(&|t| t.edd_total().to_string())
    );
    assert_eq!(
        values("Owed to the IRS"),
        all(&|t| t.irs_total().to_string())
    );
    assert_eq!(row("Owed to the IRS").kind, LineKind::Total);
    assert_eq!(row("FUTA").kind, LineKind::Normal);

    let w2 = sum.w2();
    let boxes = find_lines(&doc, "Box 1 Wages");
    assert_eq!(boxes.len(), 9);
    assert_eq!(
        amount(boxes, "Box 1 Wages"),
        Some(&*w2.box1_wages.to_string())
    );
    assert_eq!(
        amount(boxes, "Box 17 State income tax"),
        Some(&*w2.box17_state_income_tax.to_string())
    );
}

#[test]
fn statements_one_after_another() {
    let rep = test_support::year(52);
    let doc = statements(&rep);
    assert_eq!(doc.kind, Kind::Statements);
    let breaks = doc
        .blocks
        .iter()
        .filter(|b| **b == Block::PageBreak)
        .count();
    assert_eq!(breaks, 51);
    assert!(!doc.blocks.iter().any(|b| matches!(b, Block::Slot(_))));
    // Each part is that statement's own document, without its slot.
    let parts: Vec<&[Block]> = doc.blocks.split(|b| *b == Block::PageBreak).collect();
    assert_eq!(parts.len(), 52);
    for (part, st) in parts.iter().zip(&rep.statements) {
        assert_eq!(*part, &statement(st).blocks[1..]);
    }
    // Year to date grows to the year's total.
    let last = find_lines(
        &Document {
            blocks: parts[51].to_vec(),
            ..doc.clone()
        },
        "Gross pay",
    )
    .to_vec();
    assert_eq!(
        amount(&last, "Gross pay"),
        Some(&*rep.summary.year_total.gross.to_string())
    );
}

#[test]
fn statements_of_an_empty_year() {
    let p = test_support::profile();
    let rep = YearReport::build(YEAR, &[], &p);
    let doc = statements(&rep);
    assert_eq!(paragraphs(&doc)[0].0, "No pay weeks in 2026.");
}

#[test]
fn employer_side() {
    let st = test_support::statement(&test_support::profile(), busy_week());
    let r = &st.run.result;
    let rows = match employer(r) {
        Block::Lines(l) => l,
        _ => unreachable!(),
    };
    assert_eq!(
        amount(&rows, "Withheld from pay"),
        Some(&*r.withheld.to_string())
    );
    assert_eq!(
        amount(&rows, "Move to tax savings"),
        Some(&*r.set_aside.to_string())
    );
    assert_eq!(rows.last().unwrap().kind, LineKind::Total);
}
