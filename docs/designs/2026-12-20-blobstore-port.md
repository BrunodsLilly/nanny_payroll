# Brief: nanny_payroll, move the BlobStore port into the core and check the crate graph

Date: 2026-12-20. Repo: BrunodsLilly/nanny_payroll (local ~/Code/nanny_payroll; master = 7e6f163 on both). Size: substantial (touches 6 crates, adds the xtask crate and one dev feature).
Owner's ask: "follow through on the fixes" (picks 1 of the Dec 20 architecture review: https://claude.ai/artifact/QziaR1bMnVG29ix73AjU2G). Standard: How we code v1, rules P4, A2, E1, T1 (https://claude.ai/artifact/VjL4nf9yUi1gW3s2SLubGS; source /mnt/project-files/architect/standard.html).

## Goal
The `BlobStore` port (and `BlobError`) is defined in the core, so every blob adapter (memory, Google Drive, the web's Drive glue, a future S3 adapter from the AWS plan) depends only on the core, never on another adapter. A machine check stops the graph from drifting back, and a shared contract suite proves each blob adapter keeps the port's promises.

## Today
- `crates/adapters/archive-files/src/lib.rs:25-56` defines `BlobError` and `pub trait BlobStore { put, remove, is_active }` (async fn in trait).
- Users of that trait import it from `nanny_archive_files`: `crates/adapters/blob-memory/src/lib.rs:7`, `crates/adapters/blob-gdrive/src/lib.rs:21`, `crates/adapters/blob-gdrive/tests/gdrive.rs:5`, `crates/adapters/web/src/drive/mod.rs:21`.
- So `nanny_blob_memory` and `nanny_blob_gdrive` depend on `nanny_archive_files` (Cargo.toml).
- `impl From<BlobError> for ArchiveError` lives in archive-files.

## Plan
1. Move `BlobError` and `BlobStore` (doc comments unchanged) into `crates/app/src/ports.rs`, re-exported from `nanny_app` like the other ports. Move `impl From<BlobError> for ArchiveError` with them.
2. archive-files uses `nanny_app::{BlobStore, BlobError}`. It may keep `pub use nanny_app::{BlobError, BlobStore};` for one release only if removing it breaks a caller outside this workspace (there is none known); default is no re-export.
3. blob-memory and blob-gdrive depend on `nanny_app` instead of `nanny_archive_files`; update the imports in web and the gdrive test.
4. Contract suite: `nanny_app::ports::contract::blob_store(make)` behind a `contract` feature of nanny_app (async, run with pollster in tests). It checks the promises the trait's docs state: put then put again on the same key replaces (name included); remove of a never-written key is Ok; remove after put is Ok and a later put works; `is_active` is stable across calls. Run it from blob-memory's tests and from blob-gdrive's tests over its existing in-memory Drive stand-in (`src/memory.rs`/`tests/support`). The suite only uses the trait's methods; adapter-specific checks (what a write logs, Drive file ids) stay in each adapter's own tests.
5. `xtask` crate (copy the shape of ~/Code/story-pictures/xtask/src/main.rs, `cargo_metadata` is its only dependency) with `cargo xtask deps`: an `allowed()` table listing, for each workspace crate, the workspace crates it may use in normal and build dependencies (dev-dependencies are free), and `RESERVED` outside crates: `printpdf` (or whatever render-pdf uses) only in render-pdf; wasm-bindgen/web-sys/js-sys only in web and store-indexeddb; percent-encoding/sha2 only in blob-gdrive. Legacy crates (`crates/core`, `crates/cli`, `crates/server`) get a line that lets them keep exactly today's dependencies and forbids any new crate from using `nanny_payroll`. Add `.cargo/config.toml` alias `xtask = "run -p xtask --"`.
6. Add `cargo xtask deps` to the CI workflow that already builds the site (`.github/workflows/site.yml`) as a separate step, or a new small workflow if that one only runs on Pages paths.

## Done when (tests can check)
- `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass (same set of tests as before plus the new contract tests).
- `cargo tree -p nanny_blob_memory -e normal` and `-p nanny_blob_gdrive` show no `nanny_archive_files`.
- `grep -rn "pub trait BlobStore" crates/` finds it only in crates/app.
- `cargo xtask deps` passes; giving blob-gdrive a normal dependency on nanny_archive_files makes it fail with a message naming the crate (the coding agent shows this once, then reverts).
- The contract suite runs from both blob adapters; a deliberately broken in-memory store (put that ignores the second write) fails it (shown once in a test marked `#[should_panic]` or described in the PR).
- The web build used by CI (`scripts/` or the site workflow's build command) still succeeds; the live site behaves the same (no change to files written, keys or names).

## Rules that must hold
- Owner's architecture: DDD with ports and adapters in a modular Cargo workspace; core knows nothing of how it is driven (SecondBrain AGENTS.md). Smallest change that meets this brief: no other refactors, no renames, no new runtime dependencies (cargo_metadata in xtask only; pollster already used in dev-deps).
- No behaviour change: same files, keys, names, MIME types; the archive still never fails payroll.
- No real payroll data in tests or fixtures; the repo is public. Do not touch the legacy crates' code.
- Tests-first: first commit adds the contract suite and the xtask check (the xtask check is expected to fail on that commit), second commit moves the port.
- Branch `claude/blobstore-port`, PR to master, owner merges.

## Open questions
- Is `is_active` part of the contract or adapter policy? Proposed: contract only checks it does not panic and is stable; its meaning stays in docs.

## Goldfish findings folded in (1 critic + ready check, 7 findings; all fixed below; these override the plan above where they differ)
1. Contract suite needs a read-back: `contract::blob_store(make)` where `make()` returns `(store, probe)`; the probe has `peek(key) -> Option<(name, mime, bytes)>` and `flush()` (blob-gdrive queues writes; flush drains the queue). blob-memory's probe reads its map; blob-gdrive's uses the fake Drive HTTP in `crates/adapters/blob-gdrive/tests/support/mod.rs` (not src/memory.rs, which is a StateStore/Sleep fake). `is_active` is checked only for stability.
2. Commit order: commit 1 = xtask with the dependency table (expected to fail on the blob crates; say so in the message); commit 2 = move the trait and add the contract suite and its calls.
3. Also update `crates/adapters/archive-files/tests/files_archive.rs:4` and `:315` (`impl BlobStore for Switch`). Web's `src/drive/mod.rs:255` implements BlobStore too.
4. Done-when uses CI's exact commands from `.github/workflows/site.yml` (its test, clippy and wasm clippy steps) plus the e2e steps `site.test.mjs` and `drive.test.mjs`, not `--workspace` (legacy crates are outside today's lint gate).
5. Reserved crates come from `cargo metadata`: render-pdf owns pdf-writer, skrifa, miniz_oxide; store-indexeddb owns serde-wasm-bindgen, wasm-bindgen-futures (with web); nanny_cli may use pollster as a normal dep. The coding agent writes the table from `cargo metadata` and shows it in the PR.
6. CI: site.yml runs on every push and PR; add a step "Dependency rules: cargo xtask deps" after Format. Add xtask to workspace members (not default-members), create `.cargo/config.toml` (no `.cargo/` today), accept the Cargo.lock change from cargo_metadata, add `nanny_app = { workspace = true, features = ["contract"] }` under dev-dependencies of blob-memory and blob-gdrive.
7. xtask tells legacy crates apart by package name (nanny_payroll, nanny_payroll_cli, nanny_payroll_server). story-pictures' xtask is not in this repo: shape is "read cargo metadata, for each workspace package compare its normal/build deps that are workspace members against allowed(), and its outside deps against RESERVED; print every violation; exit 1".
