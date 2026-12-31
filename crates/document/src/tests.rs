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
    assert_eq!(f[1].0, "Employer address");
    assert_eq!(f[2], ("Employee".into(), "Test Employee".into()));
    assert_eq!(f[3].0, "Employee SSN");
    let (ps, pe) = st.run.input.period();
    assert_eq!(f[4], ("Pay period".into(), format!("{ps} to {pe}")));
    assert_eq!(f[5], ("Pay date".into(), st.run.input.pay_date.to_string()));
    assert_eq!(
        f[6].1,
        format!("{} regular; overtime at 1.5x", p.pay.hourly_rate)
    );
    assert_eq!(f[7].1, st.run.input.hours.to_string());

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
        ..Profile::default()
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

/// docs/designs/2026-12-31-bonus-line.md, "Done when" 8: its own line after sick pay, only when
/// there is one, on the owner's and the employee's copies.
#[test]
fn a_bonus_has_its_own_line_only_when_there_is_one() {
    let p = test_support::profile();
    let mut w = busy_week();
    w.bonus = Cents(50_000);
    let st = test_support::statement(&p, w);
    for doc in [statement(&st), statement_for_employee(&st)] {
        let slip = find_lines(&doc, "Regular pay");
        let labels: Vec<&str> = slip.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(
            labels[..5],
            [
                "Regular pay",
                "Overtime pay",
                "Sick pay",
                "Bonus",
                "Gross pay"
            ]
        );
        assert_eq!(slip[3].amount, "$500.00");
        assert_eq!(slip[3].note, "");
    }
    let none = statement(&test_support::statement(&p, busy_week()));
    assert_eq!(amount(find_lines(&none, "Regular pay"), "Bonus"), None);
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

// ---------------------------------------------------------------------------------------------
// Tax forms (step 4 of docs/designs/2026-12-19-tax-forms.md): one test per Pub 1141 rule
// applied, on the fixture year of crates/domain/tests/fixtures/w2_2026.md with fake identity.

mod tax_forms {
    use crate::test_support;
    use crate::*;
    use nanny_app::{MissingField, Profile};
    use nanny_domain::Cents;

    const COPY_B: &str = "Copy B, To Be Filed With Employee's FEDERAL Tax Return.";
    const COPY_C: &str = "Copy C, For EMPLOYEE'S RECORDS.";
    const COPY_2: &str =
        "Copy 2, To Be Filed With Employee's State, City, or Local Income Tax Return.";
    const FURNISHED: &str = "This information is being furnished to the Internal Revenue Service.";
    const NEGLIGENCE: &str = "This information is being furnished to the Internal Revenue Service. If you are required to file a tax return, a negligence penalty or other sanction may be imposed on you if this income is taxable and you fail to report it.";

    /// The fixture W-2 boxes on the employee copies, in form order: (caption, value).
    const BOXES: [(&str, &str); 12] = [
        ("1 Wages, tips, other compensation", "$60,078.00"),
        ("2 Federal income tax withheld", "$5,060.53"),
        ("3 Social security wages", "$60,078.00"),
        ("4 Social security tax withheld", "$3,724.82"),
        ("5 Medicare wages and tips", "$60,078.00"),
        ("6 Medicare tax withheld", "$871.14"),
        ("12a TT", "$270.75"),
        ("14a Other", "CASDI $781.02"),
        ("15 State", "CA"),
        ("15 Employer's state ID number", "000-0000-0"),
        ("16 State wages, tips, etc.", "$60,078.00"),
        ("17 State income tax", "$1,820.18"),
    ];

    fn pages(doc: &Document) -> Vec<&[Block]> {
        doc.blocks.split(|b| *b == Block::PageBreak).collect()
    }

    fn text_of(b: &Block) -> String {
        match b {
            Block::Heading { text, .. } => text.clone(),
            Block::Facts(f) => f
                .iter()
                .map(|(k, v)| format!("{k} {}", v.to_plain()))
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Lines(l) => l
                .iter()
                .map(|x| format!("{} {} {}", x.label, x.note, x.amount))
                .collect::<Vec<_>>()
                .join("\n"),
            Block::Grid(g) => g
                .columns
                .iter()
                .chain(g.rows.iter().flat_map(|r| r.cells.iter()))
                .map(|c| c.text.clone())
                .collect::<Vec<_>>()
                .join(" "),
            Block::Paragraph { text, .. } => text.to_plain(),
            Block::PageBreak | Block::Slot(_) => String::new(),
        }
    }

    fn page_text(page: &[Block]) -> String {
        page.iter().map(text_of).collect::<Vec<_>>().join("\n")
    }

    fn all_text(doc: &Document) -> String {
        page_text(&doc.blocks)
    }

    fn facts(page: &[Block]) -> Vec<(String, Text)> {
        page.iter()
            .flat_map(|b| match b {
                Block::Facts(f) => f.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    fn fact<'a>(f: &'a [(String, Text)], label: &str) -> Option<&'a Text> {
        f.iter().find(|(k, _)| k == label).map(|(_, v)| v)
    }

    fn position(f: &[(String, Text)], label: &str) -> usize {
        f.iter().position(|(k, _)| k == label).unwrap_or_else(|| {
            panic!(
                "no box {label:?} in {:?}",
                f.iter().map(|x| &x.0).collect::<Vec<_>>()
            )
        })
    }

    fn copies() -> Document {
        w2_employee_copies(&test_support::tax_forms())
    }

    /// The fixture's profile with every identity field cleared.
    fn without_identity() -> Profile {
        Profile {
            employee_name: String::new(),
            employer_name: String::new(),
            pay: test_support::tax_profile().pay,
            ..Profile::default()
        }
    }

    #[test]
    fn the_fixture_forms_hold_the_fixture_figures() {
        let f = test_support::tax_forms();
        assert_eq!(f.w2.box1_wages, Cents(6_007_800));
        assert_eq!(f.w2.box12_tt_qualified_overtime, Cents(27_075));
        assert!(f.missing.is_empty());
    }

    #[test]
    fn employee_copies_are_a_tax_form_titled_without_names() {
        let doc = copies();
        assert_eq!(doc.kind, Kind::TaxForm);
        assert_eq!(doc.title, "W-2 2026 employee copies");
        assert!(!doc.title.contains("Test"));
    }

    // Pub 1141 2.3.10: the copy legends, one copy to a page, B then C then 2, then the
    // employee instructions (2.3.19).
    #[test]
    fn rule_2_3_10_copy_legends_one_copy_per_page() {
        let doc = copies();
        let p = pages(&doc);
        assert!(
            p.len() >= 4,
            "three copies and the instructions, got {} pages",
            p.len()
        );
        for (i, legend) in [COPY_B, COPY_C, COPY_2].iter().enumerate() {
            let t = page_text(p[i]);
            assert!(t.contains(legend), "page {i} lacks {legend:?}:\n{t}");
            for (j, other) in [COPY_B, COPY_C, COPY_2].iter().enumerate() {
                if i != j {
                    assert!(!t.contains(other), "page {i} also has {other:?}");
                }
            }
        }
    }

    // Pub 1141 2.3.09 and 2.3.11: form number, title and tax year together, and the
    // Department of the Treasury line, on every copy.
    #[test]
    fn rule_2_3_09_form_title_year_and_treasury_on_every_copy() {
        let doc = copies();
        for page in &pages(&doc)[..3] {
            let t = page_text(page);
            assert!(t.contains("Form W-2 Wage and Tax Statement 2026"), "{t}");
            assert!(
                t.contains("Department of the Treasury—Internal Revenue Service"),
                "{t}"
            );
        }
    }

    // Pub 1141 2.3.08 and 2.3.13-2.3.17: box numbers and captions as on the official form,
    // the fixture figures, core boxes 1-6 in order before the rest, state boxes 15-17 last,
    // box 12 with code TT, box 14a labeled CASDI, unused boxes 7-11 and 14b left out.
    #[test]
    fn rule_2_3_08_boxes_captions_figures_and_order() {
        let doc = copies();
        for (i, page) in pages(&doc)[..3].iter().enumerate() {
            let f = facts(page);
            for (caption, value) in BOXES {
                let v = fact(&f, caption)
                    .unwrap_or_else(|| panic!("copy {i}: no box {caption:?}"))
                    .to_plain();
                assert_eq!(v, value, "copy {i}, box {caption:?}");
            }
            let at: Vec<usize> = BOXES.iter().map(|(c, _)| position(&f, c)).collect();
            assert!(
                at.windows(2).all(|w| w[0] < w[1]),
                "copy {i}: boxes out of order {at:?}"
            );
            let last_state = position(&f, "17 State income tax");
            assert_eq!(last_state, f.len() - 1, "copy {i}: box 17 is not last");
            for unused in [
                "7 Social security tips",
                "8 Allocated tips",
                "10 Dependent care benefits",
                "11 Nonqualified plans",
                "14b Treasury Tipped Occupation Code(s)",
            ] {
                assert!(
                    fact(&f, unused).is_none(),
                    "copy {i}: unused box {unused:?} shown"
                );
            }
        }
    }

    // Pub 1141 2.3.08 (boxes a, b, c, e, f) and the W-2 instructions: the EIN is never
    // truncated; the SSN shows only XXX-XX- and the last 4.
    #[test]
    fn rule_2_3_08_identity_boxes_ein_whole_ssn_truncated() {
        let doc = copies();
        for (i, page) in pages(&doc)[..3].iter().enumerate() {
            let f = facts(page);
            let get = |l: &str| {
                fact(&f, l)
                    .unwrap_or_else(|| panic!("copy {i}: no {l:?}"))
                    .to_plain()
            };
            assert_eq!(get("a Employee's social security number"), "XXX-XX-0000");
            assert_eq!(get("b Employer identification number (EIN)"), "00-0000000");
            let c = get("c Employer's name, address, and ZIP code");
            assert!(
                c.contains("Test Household") && c.contains("1 Test Street, Testville, CA 90000"),
                "{c}"
            );
            assert_eq!(get("e Employee's name"), "Test Employee");
            assert_eq!(
                get("f Employee's address and ZIP code"),
                "1 Test Street, Testville, CA 90000"
            );
            assert!(fact(&f, "d Control number").is_none());
        }
        // Nothing SSN-shaped but the truncated form anywhere in the document.
        let t = all_text(&doc);
        let digits_ssn = t.as_bytes().windows(11).any(|w| {
            w.iter().enumerate().all(|(k, c)| {
                if k == 3 || k == 6 {
                    *c == b'-'
                } else {
                    c.is_ascii_digit()
                }
            })
        });
        assert!(!digits_ssn, "a full SSN pattern is in the copies");
    }

    // Pub 1141 2.3.12: boxes 1 and 2 bold on Copy B.
    #[test]
    fn rule_2_3_12_boxes_1_and_2_bold_on_copy_b() {
        let doc = copies();
        let f = facts(pages(&doc)[0]);
        for caption in [
            "1 Wages, tips, other compensation",
            "2 Federal income tax withheld",
        ] {
            let v = fact(&f, caption).unwrap();
            assert!(
                !v.0.is_empty() && v.0.iter().all(|r| r.bold),
                "{caption} is not bold on Copy B: {v:?}"
            );
        }
        let v = fact(&f, "3 Social security wages").unwrap();
        assert!(v.0.iter().all(|r| !r.bold), "box 3 should not be bold");
    }

    // Pub 1141 2.3.18 and the official 2026 form: the short sentence on Copy B, the full note
    // on Copy C, neither on Copy 2.
    #[test]
    fn rule_2_3_18_furnished_notice_on_copy_b_and_negligence_note_on_copy_c() {
        let doc = copies();
        let p = pages(&doc);
        let (b, c, two) = (page_text(p[0]), page_text(p[1]), page_text(p[2]));
        assert!(b.contains(FURNISHED), "{b}");
        assert!(
            !b.contains("negligence penalty"),
            "Copy B has the Copy C note"
        );
        assert!(c.contains(NEGLIGENCE), "{c}");
        assert!(!two.contains(FURNISHED), "{two}");
    }

    // Pub 1141 2.3.19: instructions for the employee, our own short wording pointing to the
    // official instructions, explaining the boxes this form uses.
    #[test]
    fn rule_2_3_19_employee_instructions_page() {
        let doc = copies();
        let p = pages(&doc);
        let t = page_text(p[3]);
        assert!(
            p[3].first()
                == Some(&Block::Heading {
                    level: 2,
                    text: "Instructions for the employee".into()
                }),
            "{:?}",
            p[3].first()
        );
        for needle in [
            "Code TT",
            "qualified overtime",
            "14a",
            "CASDI",
            "irs.gov/w2",
        ] {
            assert!(t.contains(needle), "instructions lack {needle:?}:\n{t}");
        }
    }

    // Pub 1141 2.3.20: the EIC notice when no federal income tax is withheld, and only then.
    #[test]
    fn rule_2_3_20_eic_notice_only_without_federal_withholding() {
        let heading = Block::Heading {
            level: 2,
            text: "Earned income credit (EIC) notice".into(),
        };
        assert!(
            !copies().blocks.contains(&heading),
            "EIC notice shown although tax was withheld"
        );
        let mut f = test_support::tax_forms();
        f.w2.box2_federal_income_tax = Cents::ZERO;
        let doc = w2_employee_copies(&f);
        assert!(
            doc.blocks.contains(&heading),
            "no EIC notice without withholding"
        );
        assert!(all_text(&doc).contains("Notice 797"));
    }

    // Pub 1141 2.3.14-2.3.15: box 12 left out when TT is zero (a live-in employee).
    #[test]
    fn no_box_12_when_tt_is_zero() {
        let p = Profile {
            employee_lives_in: true,
            ..test_support::tax_profile()
        };
        let doc = w2_employee_copies(&test_support::tax_forms_for(&p));
        for page in &pages(&doc)[..3] {
            assert!(
                facts(page).iter().all(|(k, _)| !k.starts_with("12")),
                "box 12 shown with TT 0"
            );
        }
    }

    // Review P3: the Code TT instruction only when box 12 is printed.
    #[test]
    fn no_code_tt_instruction_when_tt_is_zero() {
        let p = Profile {
            employee_lives_in: true,
            ..test_support::tax_profile()
        };
        let doc = w2_employee_copies(&test_support::tax_forms_for(&p));
        let t = page_text(pages(&doc)[3]);
        assert!(t.contains("CASDI"), "{t}");
        assert!(!t.contains("Code TT"), "{t}");
    }

    #[test]
    fn missing_identity_shows_not_set() {
        let forms = test_support::tax_forms_for(&without_identity());
        assert_eq!(forms.missing.len(), 7);
        let doc = w2_employee_copies(&forms);
        let f = facts(pages(&doc)[0]);
        for label in [
            "a Employee's social security number",
            "b Employer identification number (EIN)",
            "e Employee's name",
            "f Employee's address and ZIP code",
            "15 Employer's state ID number",
        ] {
            assert_eq!(fact(&f, label).unwrap().to_plain(), "(not set)", "{label}");
        }
        // Figures still print.
        assert_eq!(
            fact(&f, "1 Wages, tips, other compensation")
                .unwrap()
                .to_plain(),
            "$60,078.00"
        );
    }

    // ------------------------------------------------------------------------------------------
    // The W-2 and W-3 entry sheet.

    fn sheet() -> Document {
        w2_entry_sheet(&test_support::tax_forms())
    }

    #[test]
    fn plain_amounts_are_what_bso_takes() {
        assert_eq!(plain(Cents(6_007_800)), "60078.00");
        assert_eq!(plain(Cents(5)), "0.05");
        assert_eq!(plain(Cents::ZERO), "0.00");
    }

    #[test]
    fn entry_sheet_is_a_tax_form_titled_without_names() {
        let doc = sheet();
        assert_eq!(doc.kind, Kind::TaxForm);
        assert_eq!(doc.title, "W-2 W-3 entry sheet 2026");
    }

    #[test]
    fn entry_sheet_holds_every_w2_box_as_typed_into_bso() {
        let doc = sheet();
        let f = facts(&doc.blocks);
        for (label, value) in [
            (
                "a Employee's social security number",
                "Type the full number in BSO; this app keeps only the last 4 (XXX-XX-0000)",
            ),
            ("b Employer identification number (EIN)", "00-0000000"),
            (
                "c Employer's name, address, and ZIP code",
                "Test Household, 1 Test Street, Testville, CA 90000",
            ),
            ("e Employee's name", "Test Employee"),
            (
                "f Employee's address and ZIP code",
                "1 Test Street, Testville, CA 90000",
            ),
            ("1 Wages, tips, other compensation", "60078.00"),
            ("2 Federal income tax withheld", "5060.53"),
            ("3 Social security wages", "60078.00"),
            ("4 Social security tax withheld", "3724.82"),
            ("5 Medicare wages and tips", "60078.00"),
            ("6 Medicare tax withheld", "871.14"),
            ("12a Code", "TT"),
            ("12a Amount", "270.75"),
            ("14a Other", "CASDI 781.02"),
            ("15 State", "CA"),
            ("15 Employer's state ID number", "000-0000-0"),
            ("16 State wages, tips, etc.", "60078.00"),
            ("17 State income tax", "1820.18"),
        ] {
            assert_eq!(
                fact(&f, label).map(Text::to_plain).as_deref(),
                Some(value),
                "{label}"
            );
        }
    }

    #[test]
    fn entry_sheet_w3_is_household_and_leaves_out_tt() {
        let doc = sheet();
        let p = doc
            .blocks
            .iter()
            .position(|b| {
                *b == Block::Heading {
                    level: 2,
                    text: "Form W-3".into(),
                }
            })
            .expect("a Form W-3 section");
        let f = facts(&doc.blocks[p..]);
        for (label, value) in [
            ("b Kind of Payer", "Hshld. emp."),
            ("b Kind of Employer", "None apply"),
            ("c Total number of Forms W-2", "1"),
            ("e Employer identification number (EIN)", "00-0000000"),
            ("1 Wages, tips, other compensation", "60078.00"),
            ("2 Federal income tax withheld", "5060.53"),
            ("3 Social security wages", "60078.00"),
            ("4 Social security tax withheld", "3724.82"),
            ("5 Medicare wages and tips", "60078.00"),
            ("6 Medicare tax withheld", "871.14"),
            ("15 State", "CA"),
            ("15 Employer's state ID number", "000-0000-0"),
            ("16 State wages, tips, etc.", "60078.00"),
            ("17 State income tax", "1820.18"),
        ] {
            assert_eq!(
                fact(&f, label).map(Text::to_plain).as_deref(),
                Some(value),
                "W-3 {label}"
            );
        }
        assert!(
            f.iter()
                .all(|(k, _)| !k.starts_with("12") && !k.starts_with("14")),
            "W-3 has box 12 or 14: {f:?}"
        );
    }

    #[test]
    fn entry_sheet_notes() {
        let t = all_text(&sheet());
        for needle in [
            "SSA's W-2 Online builds the W-3",
            "Each pay week is treated as one FLSA workweek",
            "Not tax advice",
        ] {
            assert!(t.contains(needle), "entry sheet lacks {needle:?}:\n{t}");
        }
        assert!(
            !t.contains("live-in"),
            "live-in note shown for an employee who does not live in"
        );
    }

    #[test]
    fn entry_sheet_for_a_live_in_employee_explains_tt_zero() {
        let p = Profile {
            employee_lives_in: true,
            ..test_support::tax_profile()
        };
        let doc = w2_entry_sheet(&test_support::tax_forms_for(&p));
        let t = all_text(&doc);
        assert!(t.contains("live-in"), "{t}");
        assert!(t.contains("29 USC 213(b)(21)"), "{t}");
        assert!(
            fact(&facts(&doc.blocks), "12a Code").is_none(),
            "box 12 entered with TT 0"
        );
    }

    #[test]
    fn entry_sheet_lists_missing_fields() {
        let forms = test_support::tax_forms_for(&without_identity());
        let doc = w2_entry_sheet(&forms);
        let t = all_text(&doc);
        assert!(doc.blocks.contains(&Block::Heading {
            level: 3,
            text: "Missing for tax forms".into()
        }));
        for m in &forms.missing {
            assert!(t.contains(m.label()), "missing {:?} not listed", m.label());
        }
        assert!(!all_text(&sheet()).contains("Missing for tax forms"));
        let _ = MissingField::EmployerEin;
    }
}

#[test]
fn employee_copy_leaves_out_private_lines() {
    let p = crate::test_support::profile();
    let mut w = crate::test_support::week(0);
    w.note = "Synthetic note".into();
    w.amount_sent = Some(nanny_domain::Cents(1));
    let st = crate::test_support::statement(&p, w);
    let text = |d: &crate::Document| format!("{:?}", d.blocks);
    let full = text(&crate::statement(&st));
    let mine = text(&crate::statement_for_employee(&st));
    assert!(full.contains("Synthetic note") && full.contains("Recorded as sent"));
    assert!(!mine.contains("Synthetic note") && !mine.contains("Recorded as sent"));
    assert!(!mine.contains("StatementActions"));
    assert!(mine.contains("Pay period"));
}
