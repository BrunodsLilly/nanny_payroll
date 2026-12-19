//! Step 6 of `docs/designs/2026-12-19-tax-forms.md`: the repository is public, so no SSN or EIN
//! may be in it. Scans `crates/`, `docs/`, `e2e/`, `site-src/` and `README.md` (text files
//! only) for numbers shaped like an SSN (`NNN-NN-NNNN` or `NNN NN NNNN`), an EIN (`NN-NNNNNNN`)
//! or either without hyphens (nine digits), and fails on anything but the fake values the tests
//! use.
//!
//! A number counts only when it stands alone: a digit run inside a word (a hash, a hex constant)
//! is not an identity number, but one after a backslash escape (`\n`), `_` or `.` is.

use std::fs;
use std::path::{Path, PathBuf};

/// The only identity-shaped values allowed: the fake EIN, with and without its hyphen.
const ALLOWED: [&str; 2] = ["00-0000000", "000000000"];

const SKIP_DIRS: [&str; 3] = ["target", "node_modules", ".git"];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !SKIP_DIRS.contains(&name) {
                files(&p, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// Whether the character before `i` ends a word: not a letter, digit or hyphen, or a letter
/// that is part of a backslash escape such as `\n` or `\t`. `_` and `.` are boundaries.
fn boundary_before(chars: &[char], i: usize) -> bool {
    match i.checked_sub(1).map(|j| chars[j]) {
        None => true,
        Some(c) if c.is_ascii_alphabetic() => i >= 2 && chars[i - 2] == '\\',
        // A hyphen after a letter, as in `ssn-` followed by the number.
        Some('-') => i >= 2 && chars[i - 2].is_ascii_alphabetic(),
        Some(c) => !(c.is_alphanumeric() || c == '-'),
    }
}

/// Identity-shaped tokens in `text`. A run of digits, hyphens, and single spaces or dots between
/// digits is split at the spaces into segments; a segment whose hyphen groups are 3-2-4, 2-7 or
/// 9, or whose dot groups are 3.2.4, counts, and so do three space-separated plain segments of
/// 3, 2 and 4 digits. The run must
/// start at a word boundary; a last segment running into a letter (a hash) does not count.
fn identity_numbers(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() || !boundary_before(&chars, i) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || chars[i] == '-'
                || ((chars[i] == ' ' || chars[i] == '.')
                    && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
        {
            i += 1;
        }
        let mut end = i;
        // A trailing hyphen is punctuation, not part of the number.
        while end > start && chars[end - 1] == '-' {
            end -= 1;
        }
        let run: String = chars[start..end].iter().collect();
        let mut segments: Vec<&str> = run.split(' ').collect();
        let next = chars.get(end).copied();
        // Running into a letter or digit, the last segment is not a number on its own.
        if next.is_some_and(char::is_alphanumeric) {
            segments.pop();
        }
        for seg in &segments {
            let groups: Vec<usize> = seg.split(['-', '.']).map(str::len).collect();
            let dotted = seg.contains('.');
            let shape = if dotted && seg.contains('-') {
                false
            } else if dotted {
                groups == [3, 2, 4]
            } else {
                matches!(groups.as_slice(), [3, 2, 4] | [2, 7] | [9])
            };
            if shape {
                found.push(seg.to_string());
            }
        }
        for w in segments.windows(3) {
            if w.iter().all(|s| !s.contains(['-', '.']))
                && w.iter().map(|s| s.len()).collect::<Vec<_>>() == [3, 2, 4]
            {
                found.push(w.join(" "));
            }
        }
    }
    found
}

#[test]
fn the_scanner_finds_identity_shaped_numbers() {
    // Built at run time, so this file holds no identity-shaped literal itself.
    let ssn = ["123", "45", "6789"].join("-");
    let ein = ["12", "3456789"].join("-");
    let nine = ["1234", "56789"].concat();
    assert_eq!(identity_numbers(&format!("ssn {ssn}.")), vec![ssn.clone()]);
    assert_eq!(identity_numbers(&format!("ein: {ein},")), vec![ein.clone()]);
    assert_eq!(identity_numbers(&format!("({nine})")), vec![nine.clone()]);
    assert_eq!(identity_numbers("`00-0000000`"), vec!["00-0000000"]);
    // After an escape letter, `_` or `.`; space-separated; next to other numbers.
    let spaced = ["123", "45", "6789"].join(" ");
    for (text, want) in [
        (format!("\\n{ssn}"), ssn.clone()),
        (format!("\\t{ein}"), ein.clone()),
        (format!("x_{ssn}_y"), ssn.clone()),
        (format!("v.{nine}."), nine.clone()),
        (format!("ssn {spaced}."), spaced.clone()),
        (format!("pay 40 {spaced}"), spaced.clone()),
        (format!("{ssn} 1a"), ssn.clone()),
        (format!("\"{ein}\\n\""), ein.clone()),
        (format!("ssn-{ssn}"), ssn.clone()),
        (format!("ssn-{nine}"), nine.clone()),
        (
            format!("ssn {}.", ["123", "45", "6789"].join(".")),
            ["123", "45", "6789"].join("."),
        ),
    ] {
        assert_eq!(identity_numbers(&text), vec![want], "{text:?}");
    }
    // Not identity numbers: dates, phone numbers, money, hashes, hex, longer or shorter runs.
    for ok in [
        "2026-12-19",
        "1-888-745-3886",
        "Cents(18_450_000)",
        "6007800",
        "0x100000001b3",
        "c128245231f",
        "1234567890",
        "12345678",
        "60078.00",
        "12345678.5",
        "Hours(207_300)",
        "2026 12 19",
        "1 888 745 3886",
        "12 3456789x",
        "Form W-2 2026",
        "lopdf 0.48",
        "1.888.745.3886",
        "v1.2.3",
    ] {
        assert!(identity_numbers(ok).is_empty(), "{ok:?} flagged");
    }
}

#[test]
fn no_identity_numbers_in_the_repository() {
    let root = repo_root();
    let mut paths = Vec::new();
    for d in ["crates", "docs", "e2e", "site-src"] {
        files(&root.join(d), &mut paths);
    }
    paths.push(root.join("README.md"));
    assert!(paths.len() > 50, "scanned too few files: {}", paths.len());
    let mut bad = Vec::new();
    for p in &paths {
        let Ok(bytes) = fs::read(p) else { continue };
        let Ok(text) = String::from_utf8(bytes) else {
            continue; // binary: fonts, PDFs, images
        };
        for n in identity_numbers(&text) {
            if !ALLOWED.contains(&n.as_str()) {
                bad.push(format!(
                    "{}: {n}",
                    p.strip_prefix(&root).unwrap_or(p).display()
                ));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "identity-shaped numbers found:\n{}",
        bad.join("\n")
    );
}
