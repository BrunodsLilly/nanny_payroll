//! The year-end tax documents: the W-2 employee copies (a substitute form following Pub 1141,
//! Rev. 08-2026, section 2.3) and the W-2 and W-3 entry sheet for SSA Business Services Online.
//! Box captions follow the 2026 Form W-2 and W-3; see `docs/designs/2026-12-19-tax-forms.md`.

use crate::format::plain;
use crate::model::{Block, Document, Kind, Styles, Text};
use nanny_app::TaxForms;
use nanny_domain::Cents;

const NOT_SET: &str = "(not set)";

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

fn or_not_set(v: Option<String>) -> String {
    v.filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| NOT_SET.into())
}

/// The identity values as printed: (SSN, EIN, employer name and address, employee name,
/// employee address, state ID).
struct Who {
    ssn: String,
    ein: String,
    employer: String,
    employee: String,
    employee_address: String,
    state_id: String,
}

fn who(f: &TaxForms) -> Who {
    let p = &f.profile;
    let employer = match (p.employer_name.trim(), &p.employer_address) {
        ("", None) => NOT_SET.into(),
        (name, address) => format!(
            "{}, {}",
            if name.is_empty() { NOT_SET } else { name },
            address
                .as_ref()
                .map_or_else(|| NOT_SET.to_string(), ToString::to_string)
        ),
    };
    Who {
        ssn: or_not_set(p.employee_ssn_last4.as_ref().map(ToString::to_string)),
        ein: or_not_set(p.employer_ein.as_ref().map(ToString::to_string)),
        employer,
        employee: or_not_set(Some(p.employee_name.clone())),
        employee_address: or_not_set(p.employee_address.as_ref().map(ToString::to_string)),
        state_id: or_not_set(p.employer_state_id.as_ref().map(ToString::to_string)),
    }
}

const COPIES: [(&str, Option<&str>); 3] = [
    (
        "Copy B, To Be Filed With Employee's FEDERAL Tax Return.",
        Some("This information is being furnished to the Internal Revenue Service."),
    ),
    (
        "Copy C, For EMPLOYEE'S RECORDS.",
        Some(
            "This information is being furnished to the Internal Revenue Service. If you are required to file a tax return, a negligence penalty or other sanction may be imposed on you if this income is taxable and you fail to report it.",
        ),
    ),
    (
        "Copy 2, To Be Filed With Employee's State, City, or Local Income Tax Return.",
        None,
    ),
];

/// One copy: title, identity boxes, money boxes (1-6, 12, 14a, then the state boxes last),
/// legend and notice. Boxes 1 and 2 are bold on Copy B (Pub 1141 2.3.12).
fn copy(f: &TaxForms, w: &Who, legend: &str, notice: Option<&str>, bold: bool) -> Vec<Block> {
    let w2 = &f.w2;
    let money = |c: Cents| Text::plain(c.to_string());
    let strong = |c: Cents| {
        if bold {
            Text::default().bold(c.to_string())
        } else {
            money(c)
        }
    };
    let mut boxes = vec![
        (
            "1 Wages, tips, other compensation".to_string(),
            strong(w2.box1_wages),
        ),
        (
            "2 Federal income tax withheld".into(),
            strong(w2.box2_federal_income_tax),
        ),
        (
            "3 Social security wages".into(),
            money(w2.box3_social_security_wages),
        ),
        (
            "4 Social security tax withheld".into(),
            money(w2.box4_social_security_tax),
        ),
        (
            "5 Medicare wages and tips".into(),
            money(w2.box5_medicare_wages),
        ),
        (
            "6 Medicare tax withheld".into(),
            money(w2.box6_medicare_tax),
        ),
    ];
    if w2.box12_tt_qualified_overtime.0 != 0 {
        boxes.push(("12a TT".into(), money(w2.box12_tt_qualified_overtime)));
    }
    boxes.extend([
        (
            "14a Other".into(),
            Text::plain(format!("CASDI {}", w2.box14_ca_sdi)),
        ),
        ("15 State".into(), Text::plain("CA")),
        (
            "15 Employer's state ID number".into(),
            Text::plain(w.state_id.clone()),
        ),
        (
            "16 State wages, tips, etc.".into(),
            money(w2.box16_state_wages),
        ),
        (
            "17 State income tax".into(),
            money(w2.box17_state_income_tax),
        ),
    ]);
    let mut blocks = vec![
        heading(2, format!("Form W-2 Wage and Tax Statement {}", f.year)),
        paragraph(
            "Department of the Treasury—Internal Revenue Service",
            Styles::MUTED_SMALL,
        ),
        Block::Facts(vec![
            (
                "a Employee's social security number".into(),
                Text::plain(w.ssn.clone()),
            ),
            (
                "b Employer identification number (EIN)".into(),
                Text::plain(w.ein.clone()),
            ),
            (
                "c Employer's name, address, and ZIP code".into(),
                Text::plain(w.employer.clone()),
            ),
            ("e Employee's name".into(), Text::plain(w.employee.clone())),
            (
                "f Employee's address and ZIP code".into(),
                Text::plain(w.employee_address.clone()),
            ),
        ]),
        Block::Facts(boxes),
        paragraph(legend, Styles::PLAIN),
    ];
    if let Some(n) = notice {
        blocks.push(paragraph(n, Styles::MUTED_SMALL));
    }
    blocks
}

/// Copies B, C and 2 of the W-2, one to a page, then instructions for the employee and, when
/// no federal income tax was withheld, the earned income credit notice.
pub fn w2_employee_copies(f: &TaxForms) -> Document {
    let w = who(f);
    let mut blocks = Vec::new();
    for (i, (legend, notice)) in COPIES.iter().enumerate() {
        if i > 0 {
            blocks.push(Block::PageBreak);
        }
        blocks.extend(copy(f, &w, legend, *notice, i == 0));
    }
    blocks.push(Block::PageBreak);
    blocks.push(heading(2, "Instructions for the employee"));
    let tt = f.w2.box12_tt_qualified_overtime.0 != 0;
    for t in [
        "Copy B goes with your federal tax return, Copy 2 with your state return, and you keep Copy C. Your social security number shows only its last 4 digits.",
        "Box 1 is your taxable wages for the year, including overtime and sick pay. Boxes 3 and 5 are the wages social security and Medicare tax were taken from.",
        if tt {
            "Box 12, Code TT, is your qualified overtime: the extra half of your pay for hours past 40 in a week, which you may be able to deduct. California daily overtime is not included."
        } else {
            ""
        },
        "Box 14a, CASDI, is the California State Disability Insurance taken from your pay.",
        "Boxes 15 to 17 are for your California return.",
        "This is a summary. The official instructions for each box are at irs.gov/w2.",
    ]
    .into_iter()
    .filter(|t| !t.is_empty())
    {
        blocks.push(paragraph(t, Styles::PLAIN));
    }
    if f.w2.box2_federal_income_tax == Cents::ZERO {
        blocks.push(Block::PageBreak);
        blocks.push(heading(2, "Earned income credit (EIC) notice"));
        blocks.push(paragraph(
            "No federal income tax was withheld from your pay. You may still be able to get a refund if you qualify for the earned income credit (EIC). To claim it, file a federal tax return. IRS Notice 797 explains who qualifies; see irs.gov/eitc.",
            Styles::PLAIN,
        ));
    }
    Document {
        title: format!("W-2 {} employee copies", f.year),
        kind: Kind::TaxForm,
        blocks,
    }
}

/// Every W-2 box in the order of the form, as typed into SSA's W-2 Online, then the W-3 for
/// reference. The full SSN is typed there and is never in the app.
pub fn w2_entry_sheet(f: &TaxForms) -> Document {
    let w = who(f);
    let w2 = &f.w2;
    let w3 = &f.w3;
    let amount = |c: Cents| Text::plain(plain(c));
    let mut blocks = vec![
        heading(2, format!("W-2 and W-3 entry sheet {}", f.year)),
        paragraph(
            "For filing Copy A of the W-2 in SSA Business Services Online (W-2 Online). Amounts are as BSO takes them. Not tax advice; check against the official instructions.",
            Styles::MUTED,
        ),
    ];
    if !f.missing.is_empty() {
        blocks.push(heading(3, "Missing for tax forms"));
        let names: Vec<&str> = f.missing.iter().map(|m| m.label()).collect();
        blocks.push(paragraph(
            format!("Set these in Settings: {}.", names.join(", ")),
            Styles::PLAIN,
        ));
    }
    let mut w2_facts = vec![
        (
            "a Employee's social security number".to_string(),
            Text::plain(format!(
                "Type the full number in BSO; this app keeps only the last 4 ({})",
                w.ssn
            )),
        ),
        (
            "b Employer identification number (EIN)".into(),
            Text::plain(w.ein.clone()),
        ),
        (
            "c Employer's name, address, and ZIP code".into(),
            Text::plain(w.employer.clone()),
        ),
        ("e Employee's name".into(), Text::plain(w.employee.clone())),
        (
            "f Employee's address and ZIP code".into(),
            Text::plain(w.employee_address.clone()),
        ),
        (
            "1 Wages, tips, other compensation".into(),
            amount(w2.box1_wages),
        ),
        (
            "2 Federal income tax withheld".into(),
            amount(w2.box2_federal_income_tax),
        ),
        (
            "3 Social security wages".into(),
            amount(w2.box3_social_security_wages),
        ),
        (
            "4 Social security tax withheld".into(),
            amount(w2.box4_social_security_tax),
        ),
        (
            "5 Medicare wages and tips".into(),
            amount(w2.box5_medicare_wages),
        ),
        (
            "6 Medicare tax withheld".into(),
            amount(w2.box6_medicare_tax),
        ),
    ];
    if w2.box12_tt_qualified_overtime.0 != 0 {
        w2_facts.push(("12a Code".into(), Text::plain("TT")));
        w2_facts.push(("12a Amount".into(), amount(w2.box12_tt_qualified_overtime)));
    }
    w2_facts.extend([
        (
            "14a Other".into(),
            Text::plain(format!("CASDI {}", plain(w2.box14_ca_sdi))),
        ),
        ("15 State".into(), Text::plain("CA")),
        (
            "15 Employer's state ID number".into(),
            Text::plain(w.state_id.clone()),
        ),
        (
            "16 State wages, tips, etc.".into(),
            amount(w2.box16_state_wages),
        ),
        (
            "17 State income tax".into(),
            amount(w2.box17_state_income_tax),
        ),
    ]);
    blocks.push(heading(2, "Form W-2"));
    blocks.push(Block::Facts(w2_facts));
    blocks.push(paragraph(
        "Each pay week is treated as one FLSA workweek: Code TT is half the hourly rate for each hour worked past 40 in a pay week. California daily overtime alone is not included.",
        Styles::MUTED_SMALL,
    ));
    if f.profile.employee_lives_in {
        blocks.push(paragraph(
            "The employee lives in your home. A live-in domestic worker is exempt from FLSA overtime (29 USC 213(b)(21)), so there is no Code TT.",
            Styles::MUTED_SMALL,
        ));
    }
    blocks.push(heading(2, "Form W-3"));
    blocks.push(Block::Facts(vec![
        (
            "b Kind of Payer".into(),
            Text::plain(w3.kind_of_payer.label()),
        ),
        (
            "b Kind of Employer".into(),
            Text::plain(w3.kind_of_employer.label()),
        ),
        (
            "c Total number of Forms W-2".into(),
            Text::plain(w3.forms.to_string()),
        ),
        (
            "e Employer identification number (EIN)".into(),
            Text::plain(w.ein.clone()),
        ),
        (
            "1 Wages, tips, other compensation".into(),
            amount(w3.box1_wages),
        ),
        (
            "2 Federal income tax withheld".into(),
            amount(w3.box2_federal_income_tax),
        ),
        (
            "3 Social security wages".into(),
            amount(w3.box3_social_security_wages),
        ),
        (
            "4 Social security tax withheld".into(),
            amount(w3.box4_social_security_tax),
        ),
        (
            "5 Medicare wages and tips".into(),
            amount(w3.box5_medicare_wages),
        ),
        (
            "6 Medicare tax withheld".into(),
            amount(w3.box6_medicare_tax),
        ),
        ("15 State".into(), Text::plain("CA")),
        (
            "15 Employer's state ID number".into(),
            Text::plain(w.state_id.clone()),
        ),
        (
            "16 State wages, tips, etc.".into(),
            amount(w3.box16_state_wages),
        ),
        (
            "17 State income tax".into(),
            amount(w3.box17_state_income_tax),
        ),
    ]));
    blocks.push(paragraph(
        "SSA's W-2 Online builds the W-3 from the W-2s you enter, so these are for checking. Code TT and box 14a are not carried to the W-3. Choose Hshld. emp. as the kind of payer if asked.",
        Styles::MUTED_SMALL,
    ));
    Document {
        title: format!("W-2 W-3 entry sheet {}", f.year),
        kind: Kind::TaxForm,
        blocks,
    }
}
