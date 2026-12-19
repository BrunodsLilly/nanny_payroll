//! Step 6 of `docs/designs/2026-12-19-tax-forms.md`: the repository is public, so no SSN or EIN
//! may be in it. Scans `crates/`, `docs/`, `e2e/` and `README.md` (text files only) for numbers
//! shaped like an SSN (`NNN-NN-NNNN`), an EIN (`NN-NNNNNNN`) or either without hyphens (nine
//! digits), and fails on anything but the fake values the tests use.
//!
//! A number counts only when it stands alone: a digit run next to a letter or digit (a hash, a
//! hex constant) is not an identity number.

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

/// Identity-shaped tokens in `text`: runs of digits and hyphens bounded by characters that are
/// neither alphanumeric nor a hyphen, whose digit groups are 3-2-4, 2-7 or 9.
fn identity_numbers(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit()
            || (i > 0
                && (chars[i - 1].is_alphanumeric()
                    || chars[i - 1] == '-'
                    || chars[i - 1] == '_'
                    || chars[i - 1] == '.'))
        {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '-') {
            i += 1;
        }
        let mut end = i;
        // A trailing hyphen is punctuation, not part of the number.
        while end > start && chars[end - 1] == '-' {
            end -= 1;
        }
        let next = chars.get(end).copied();
        if next.is_some_and(|c| {
            c.is_alphanumeric()
                || c == '_'
                || (c == '.' && chars.get(end + 1).is_some_and(|d| d.is_ascii_digit()))
        }) {
            continue;
        }
        let token: String = chars[start..end].iter().collect();
        let groups: Vec<usize> = token.split('-').map(str::len).collect();
        if matches!(groups.as_slice(), [3, 2, 4] | [2, 7] | [9]) {
            found.push(token);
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
    ] {
        assert!(identity_numbers(ok).is_empty(), "{ok:?} flagged");
    }
}

#[test]
fn no_identity_numbers_in_the_repository() {
    let root = repo_root();
    let mut paths = Vec::new();
    for d in ["crates", "docs", "e2e"] {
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
