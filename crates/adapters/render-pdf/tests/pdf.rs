//! The PDF renderer on synthetic payroll: bytes, determinism, extractable text, page counts,
//! metadata and the missing-glyph rule. Text is read back with `lopdf` through the fonts'
//! ToUnicode maps; every check fails loudly on empty text.

use lopdf::{Object, ObjectId};
use nanny_app::{Profile, Statement};
use nanny_document::test_support::{self, YEAR};
use nanny_document::{Block, Document, DocumentRenderer, Kind, Styles, Text, hrs};
use nanny_domain::{Hours, PaySettings, WeekInput};
use nanny_render_pdf::PdfRenderer;

fn pdf(doc: &Document) -> Vec<u8> {
    let r = PdfRenderer::new().render(doc);
    assert_eq!((r.mime, r.extension), ("application/pdf", "pdf"));
    r.bytes
}

fn load(bytes: &[u8]) -> lopdf::Document {
    lopdf::Document::load_mem(bytes).expect("lopdf reads the PDF")
}

/// The text of every page, whitespace collapsed to single spaces. Panics on no text.
fn text(bytes: &[u8]) -> String {
    let d = load(bytes);
    let pages: Vec<u32> = d.get_pages().keys().copied().collect();
    let raw = d.extract_text(&pages).expect("lopdf extracts the text");
    let t = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        t.chars().filter(|c| c.is_ascii_alphanumeric()).count() > 20,
        "no text extracted: {raw:?}"
    );
    t
}

fn has(t: &str, needle: &str) {
    assert!(
        t.contains(needle),
        "{needle:?} missing from extracted text:\n{t}"
    );
}

fn pages(bytes: &[u8]) -> usize {
    load(bytes).get_pages().len()
}

/// Week 16 of the synthetic year (overtime, sick hours), with a note, and 15 weeks before it.
fn one_statement() -> Statement {
    let rep = test_support::year(16);
    let mut st = rep.statements[15].clone();
    assert!(st.run.result.overtime_hours.0 > 0 && st.run.result.sick_hours.0 > 0);
    st.run.input.note = "Synthetic note & <test>".into();
    st
}

#[test]
fn a_statement_is_a_pdf_with_its_figures_as_text() {
    let st = one_statement();
    let bytes = pdf(&nanny_document::statement(&st));
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(pages(&bytes), 1);
    let t = text(&bytes);
    let r = &st.run.result;
    has(&t, "Pay statement");
    has(&t, "Test Household");
    has(&t, "Test Employee");
    has(&t, &format!("Pay date {}", st.run.input.pay_date));
    has(&t, &format!("Gross pay {}", r.gross));
    has(&t, &format!("Social Security −{} 6.2%", r.social_security));
    has(&t, &format!("Medicare −{} 1.45%", r.medicare));
    has(&t, &format!("California SDI −{}", r.sdi));
    assert!(r.federal_income_tax.0 > 0 && r.california_income_tax.0 > 0);
    has(&t, &format!("Federal income tax −{}", r.federal_income_tax));
    has(
        &t,
        &format!("California income tax −{}", r.california_income_tax),
    );
    has(&t, &format!("Net pay {}", r.net));
    has(&t, &format!("Year to date ({YEAR}, through this pay date)"));
    has(&t, &format!("Gross pay {}", st.ytd.gross));
    has(&t, &format!("Withheld {}", st.ytd.withheld));
    has(&t, &format!("Net pay {}", st.ytd.net));
    has(&t, "Paid sick leave");
    has(
        &t,
        &format!(
            "Accrued this week: {}. This year: {} accrued, {} used, {} hours available",
            hrs(r.sick_hours_accrued),
            hrs(st.ytd.sick_hours_accrued),
            hrs(st.ytd.sick_hours_used),
            Hours(st.ytd.sick_balance().max(0) as u32)
        ),
    );
    has(&t, "Note: Synthetic note & <test>");
    // Slots render nothing.
    for absent in ["Print", "Edit", "Delete"] {
        assert!(!t.contains(absent), "{absent} in the PDF");
    }
}

/// docs/designs/2026-12-31-bonus-line.md, "Done when" 8.
#[test]
fn a_bonus_prints_on_the_statement_only_when_there_is_one() {
    let mut week = test_support::week(1);
    assert!(
        !text(&pdf(&nanny_document::statement(&test_support::statement(
            &test_support::profile(),
            week.clone()
        ))))
        .contains("Bonus")
    );
    week.bonus = nanny_domain::Cents(50_000);
    let st = test_support::statement(&test_support::profile(), week);
    has(
        &text(&pdf(&nanny_document::statement(&st))),
        &format!("Bonus $500.00 Gross pay {}", st.run.result.gross),
    );
}

/// Same bytes across renders and renderers, and the exact bytes captured at `f5e1518` (length and
/// FNV-1a hash), updated when the statement gained its pay period and identity facts.
#[test]
fn rendering_is_deterministic() {
    let rep = test_support::year(52);
    let r = PdfRenderer::new();
    for (doc, len, hash) in [
        (
            nanny_document::statement(&one_statement()),
            0x8d60,
            0x6ea0_b98d_bd6b_d4f3_u64,
        ),
        (nanny_document::year(&rep), 0x906e, 0x3d377194abaceb56),
        (
            nanny_document::statements(&rep),
            0x1c806,
            0xde5a_7daf_ca5f_1273,
        ),
    ] {
        let a = r.pdf(&doc);
        assert_eq!(a, r.pdf(&doc), "{}", doc.title);
        assert_eq!(a, PdfRenderer::new().pdf(&doc), "{}", doc.title);
        let fnv = a.iter().fold(0xcbf29ce484222325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
        assert_eq!((a.len(), fnv), (len, hash), "{} changed", doc.title);
    }
}

#[test]
fn a_year_of_statements_is_one_pdf_with_a_page_each() {
    let rep = test_support::year(52);
    assert_eq!(rep.statements.len(), 52);
    let bytes = pdf(&nanny_document::statements(&rep));
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(pages(&bytes), 52);
    let t = text(&bytes);
    assert_eq!(t.matches("Pay statement Employer").count(), 52);
    for st in [&rep.statements[0], &rep.statements[51]] {
        has(&t, &format!("Pay date {}", st.run.input.pay_date));
        has(&t, &format!("Net pay {}", st.run.result.net));
    }
    has(&t, "Page 52 of 52");
}

#[test]
fn the_year_summary_has_the_quarters_and_every_w2_box() {
    let rep = test_support::year(52);
    let bytes = pdf(&nanny_document::year(&rep));
    assert!(bytes.starts_with(b"%PDF-"));
    let t = text(&bytes);
    let sum = &rep.summary;
    has(&t, &format!("{YEAR} summary"));
    has(&t, "Q1 Q2 Q3 Q4 Year");
    let q = &sum.quarters;
    has(
        &t,
        &format!(
            "Gross wages {} {} {} {} {}",
            q[0].gross, q[1].gross, q[2].gross, q[3].gross, sum.year_total.gross
        ),
    );
    has(&t, &format!("Owed to the IRS {}", q[0].irs_total()));
    has(&t, "W-2 figures");
    let w2 = sum.w2();
    for (label, c) in [
        ("Box 1 Wages", w2.box1_wages),
        (
            "Box 2 Federal income tax withheld",
            w2.box2_federal_income_tax,
        ),
        ("Box 3 Social Security wages", w2.box3_social_security_wages),
        (
            "Box 4 Social Security tax withheld",
            w2.box4_social_security_tax,
        ),
        ("Box 5 Medicare wages", w2.box5_medicare_wages),
        ("Box 6 Medicare tax withheld", w2.box6_medicare_tax),
        ("Box 14 CA SDI", w2.box14_ca_sdi),
        ("Box 16 State wages", w2.box16_state_wages),
        ("Box 17 State income tax", w2.box17_state_income_tax),
    ] {
        has(&t, &format!("{label} {c}"));
    }
}

#[test]
fn a_missing_glyph_shows_as_a_question_mark() {
    let doc = Document {
        title: "Glyph test".into(),
        kind: Kind::Statement,
        blocks: vec![Block::Paragraph {
            text: Text::plain("Snowman \u{2603} and kanji \u{6f22} end"),
            styles: Styles::PLAIN,
        }],
    };
    let t = text(&pdf(&doc));
    has(&t, "Snowman ? and kanji ? end");
    assert!(!t.contains('\u{2603}') && !t.contains('\u{6f22}'));
}

#[test]
fn every_character_the_app_prints_renders_and_extracts() {
    let all =
        "ABCXYZ abcxyz 0123456789 $1,234.56 −$5.00 – — × ÷ • … ‘quoted’ “quoted” é ñ ü Å ß ł Œ";
    let doc = Document {
        title: "Characters".into(),
        kind: Kind::Statement,
        blocks: vec![Block::Paragraph {
            text: Text::plain(all),
            styles: Styles::PLAIN,
        }],
    };
    let t = text(&pdf(&doc));
    has(&t, all);
}

fn info(d: &lopdf::Document) -> &lopdf::Dictionary {
    let id: ObjectId = d
        .trailer
        .get(b"Info")
        .and_then(Object::as_reference)
        .expect("an Info dictionary");
    d.get_dictionary(id).expect("Info is a dictionary")
}

#[test]
fn metadata_is_the_title_only_and_fonts_have_tounicode() {
    let st = one_statement();
    let doc = nanny_document::statement(&st);
    let bytes = pdf(&doc);
    let d = load(&bytes);
    let info = info(&d);
    let title = info.get(b"Title").expect("a title");
    let title = lopdf::decode_text_string(title).expect("a text string");
    assert_eq!(title, doc.title);
    for key in [&b"Author"[..], b"CreationDate", b"ModDate", b"Creator"] {
        assert!(
            info.get(key).is_err(),
            "Info has {}",
            String::from_utf8_lossy(key)
        );
    }
    let mut fonts = 0;
    for obj in d.objects.values() {
        if let Ok(dict) = obj.as_dict()
            && dict.get(b"Type").and_then(Object::as_name).ok() == Some(&b"Font"[..])
            && dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(&b"Type0"[..])
        {
            fonts += 1;
            assert!(dict.has(b"ToUnicode"), "a Type0 font without ToUnicode");
        }
    }
    assert_eq!(fonts, 2, "regular and bold, each with ToUnicode");
}

#[test]
fn empty_names_and_withholding_off_render() {
    let profile = Profile {
        employee_name: String::new(),
        employer_name: String::new(),
        pay: PaySettings {
            withhold_federal: false,
            withhold_california: false,
            ..test_support::profile().pay
        },
        ..Profile::default()
    };
    let st = test_support::statement(
        &profile,
        WeekInput {
            pay_date: test_support::friday(0),
            hours: Hours(4000),
            ..WeekInput::default()
        },
    );
    let t = text(&pdf(&nanny_document::statement(&st)));
    has(
        &t,
        "Employer (set in Settings) Employer address (set in Settings) Employee (set in Settings) Employee SSN (set in Settings)",
    );
    has(&t, "Withholding: federal off, California off");
    assert!(!t.contains("Federal income tax"));
}

// Tax forms (step 4 of docs/designs/2026-12-19-tax-forms.md): both PDFs carry the fixture
// figures of crates/domain/tests/fixtures/w2_2026.md as text, with fake identity only.

#[test]
fn w2_employee_copies_pdf_has_the_copies_and_fixture_figures() {
    let doc = nanny_document::w2_employee_copies(&test_support::tax_forms());
    let bytes = pdf(&doc);
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(
        pages(&bytes) >= 4,
        "three copies and the instructions: {} pages",
        pages(&bytes)
    );
    let t = text(&bytes);
    has(
        &t,
        "Copy B, To Be Filed With Employee's FEDERAL Tax Return.",
    );
    has(&t, "Copy C, For EMPLOYEE'S RECORDS.");
    has(
        &t,
        "Copy 2, To Be Filed With Employee's State, City, or Local Income Tax Return.",
    );
    has(&t, "Form W-2 Wage and Tax Statement 2026");
    has(&t, "Department of the Treasury—Internal Revenue Service");
    has(
        &t,
        "This information is being furnished to the Internal Revenue Service.",
    );
    has(
        &t,
        "a negligence penalty or other sanction may be imposed on you",
    );
    has(&t, "XXX-XX-0000");
    has(&t, "00-0000000");
    has(&t, "Test Household");
    has(&t, "Test Employee");
    has(&t, "1 Test Street, Testville, CA 90000");
    for (caption, value) in [
        ("1 Wages, tips, other compensation", "$60,078.00"),
        ("2 Federal income tax withheld", "$5,060.53"),
        ("3 Social security wages", "$60,078.00"),
        ("4 Social security tax withheld", "$3,724.82"),
        ("5 Medicare wages and tips", "$60,078.00"),
        ("6 Medicare tax withheld", "$871.14"),
        ("12a TT", "$270.75"),
        ("14a Other", "CASDI $781.02"),
        ("16 State wages, tips, etc.", "$60,078.00"),
        ("17 State income tax", "$1,820.18"),
    ] {
        has(&t, &format!("{caption} {value}"));
    }
    has(&t, "Instructions for the employee");
}

#[test]
fn w2_entry_sheet_pdf_has_every_box_and_the_household_marker() {
    let doc = nanny_document::w2_entry_sheet(&test_support::tax_forms());
    let bytes = pdf(&doc);
    assert!(bytes.starts_with(b"%PDF-"));
    let t = text(&bytes);
    has(&t, "Hshld. emp.");
    has(&t, "None apply");
    has(&t, "00-0000000");
    has(&t, "XXX-XX-0000");
    for (caption, value) in [
        ("1 Wages, tips, other compensation", "60078.00"),
        ("2 Federal income tax withheld", "5060.53"),
        ("3 Social security wages", "60078.00"),
        ("4 Social security tax withheld", "3724.82"),
        ("5 Medicare wages and tips", "60078.00"),
        ("6 Medicare tax withheld", "871.14"),
        ("12a Code", "TT"),
        ("12a Amount", "270.75"),
        ("14a Other", "CASDI 781.02"),
        ("16 State wages, tips, etc.", "60078.00"),
        ("17 State income tax", "1820.18"),
    ] {
        has(&t, &format!("{caption} {value}"));
    }
    has(&t, "SSA's W-2 Online builds the W-3");
}

#[test]
fn tax_form_pdfs_are_deterministic_and_titled_without_names() {
    let forms = test_support::tax_forms();
    for doc in [
        nanny_document::w2_employee_copies(&forms),
        nanny_document::w2_entry_sheet(&forms),
    ] {
        assert_eq!(pdf(&doc), pdf(&doc));
        let bytes = pdf(&doc);
        let d = load(&bytes);
        let title = info(&d).get(b"Title").expect("a title");
        let title = lopdf::decode_text_string(title).expect("a text string");
        assert_eq!(title, doc.title);
        assert!(!title.contains("Test"), "a name in the PDF title: {title}");
    }
}
