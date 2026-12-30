//! `cargo xtask deps`: reads `cargo metadata` and checks every workspace package's normal and
//! build dependencies against two tables. [`allowed`] says which workspace crates each one may
//! use; [`RESERVED`] says which outside crates only some packages may use. Dev-dependencies are
//! free. Prints every violation and exits 1 if there is any.

use cargo_metadata::{DependencyKind, MetadataCommand};
use std::collections::BTreeSet;
use std::process::ExitCode;

/// Workspace crates each workspace package may use as a normal or build dependency. A package
/// missing from this table is a violation: add it here, with what it may use.
fn allowed(package: &str) -> Option<&'static [&'static str]> {
    Some(match package {
        // Legacy (floating-point) crates: exactly today's dependencies. No other crate may use
        // `nanny_payroll`.
        "nanny_payroll" => &[],
        "nanny_payroll_cli" | "nanny_payroll_server" => &["nanny_payroll"],
        // Hexagonal core.
        "nanny_domain" => &[],
        "nanny_app" => &["nanny_domain"],
        "nanny_document" => &["nanny_app", "nanny_domain"],
        "nanny_render" => &["nanny_document", "nanny_domain"],
        // Pure shared libraries any adapter may use: sealing files, the HTTP port.
        "nanny_crypto" | "nanny_http" => &[],
        // Driven adapters: the core only, never another adapter.
        "nanny_store_memory" | "nanny_store_indexeddb" => &["nanny_app", "nanny_domain"],
        "nanny_archive_files" => &[
            "nanny_app",
            "nanny_document",
            "nanny_crypto",
            "nanny_domain",
            "nanny_render",
        ],
        "nanny_blob_memory" => &["nanny_app"],
        "nanny_blob_gdrive" | "nanny_blob_api" => &["nanny_app", "nanny_http"],
        // The API's own hexagon: the router defines its ports (ObjectStore, Identify); S3 is a
        // driven adapter of those ports; the Lambda binary wires them.
        "nanny_api_server" => &[],
        "nanny_object_s3" => &["nanny_api_server"],
        "nanny_api_lambda" => &["nanny_api_server", "nanny_object_s3"],
        "nanny_render_pdf" => &["nanny_document"],
        // Driving adapters: they wire the core to adapters.
        "nanny_cli" => &["nanny_app", "nanny_domain"],
        "nanny_web" => &[
            "nanny_app",
            "nanny_archive_files",
            "nanny_blob_api",
            "nanny_blob_gdrive",
            "nanny_crypto",
            "nanny_document",
            "nanny_domain",
            "nanny_http",
            "nanny_render",
            "nanny_render_pdf",
            "nanny_store_indexeddb",
        ],
        "xtask" => &[],
        _ => return None,
    })
}

/// Outside crates only the listed packages may use as a normal or build dependency.
const RESERVED: &[(&str, &[&str])] = &[
    ("pdf-writer", &["nanny_render_pdf"]),
    ("skrifa", &["nanny_render_pdf"]),
    ("miniz_oxide", &["nanny_render_pdf"]),
    ("wasm-bindgen", &["nanny_web", "nanny_store_indexeddb"]),
    (
        "wasm-bindgen-futures",
        &["nanny_web", "nanny_store_indexeddb"],
    ),
    ("web-sys", &["nanny_web", "nanny_store_indexeddb"]),
    ("js-sys", &["nanny_web", "nanny_store_indexeddb"]),
    ("serde-wasm-bindgen", &["nanny_store_indexeddb"]),
    ("sha2", &["nanny_blob_gdrive", "nanny_crypto"]),
    ("aes-gcm", &["nanny_crypto"]),
    ("hmac", &["nanny_crypto"]),
    ("aws-sdk-s3", &["nanny_object_s3", "nanny_api_lambda"]),
    ("lambda_http", &["nanny_api_lambda"]),
    ("percent-encoding", &["nanny_blob_gdrive"]),
    ("pollster", &["nanny_cli"]),
];

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        Some("deps") => deps(),
        _ => {
            eprintln!("usage: cargo xtask deps");
            ExitCode::FAILURE
        }
    }
}

fn deps() -> ExitCode {
    let metadata = match MetadataCommand::new().no_deps().exec() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("cargo metadata failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let workspace: BTreeSet<&str> = metadata
        .workspace_packages()
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    let mut violations = Vec::new();
    for package in metadata.workspace_packages() {
        let name = package.name.as_str();
        let Some(may_use) = allowed(name) else {
            violations.push(format!("{name}: not in xtask's allowed() table"));
            continue;
        };
        for dep in &package.dependencies {
            if dep.kind == DependencyKind::Development {
                continue;
            }
            let used = dep.name.as_str();
            if workspace.contains(used) {
                if !may_use.contains(&used) {
                    violations.push(format!(
                        "{name}: may not depend on {used} (allowed: {})",
                        list(may_use)
                    ));
                }
            } else if let Some((_, owners)) = RESERVED.iter().find(|(c, _)| *c == used)
                && !owners.contains(&name)
            {
                violations.push(format!(
                    "{name}: may not depend on {used} (reserved for {})",
                    list(owners)
                ));
            }
        }
    }
    if violations.is_empty() {
        println!("deps: ok ({} workspace packages)", workspace.len());
        ExitCode::SUCCESS
    } else {
        for v in &violations {
            eprintln!("{v}");
        }
        eprintln!("deps: {} violation(s)", violations.len());
        ExitCode::FAILURE
    }
}

fn list(names: &[&str]) -> String {
    if names.is_empty() {
        "no workspace crates".to_string()
    } else {
        names.join(", ")
    }
}
