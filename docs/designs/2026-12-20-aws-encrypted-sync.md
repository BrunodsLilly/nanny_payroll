# Brief: her statements every payday, and an encrypted cloud copy on AWS

Date: 2026-12-20. Owner: Bruno. Repo: `~/Code/nanny_payroll` (public), branch `aws-encrypted-sync`
from `master` at `7e6f163`. Status: approved ("Yes, build it", Dec 20, to the plan page
https://claude.ai/artifact/HZtxL3sKKPQg9Wsxc4pTPw). Nothing touches AWS until the owner has read
`pulumi preview` and said yes again.

Read first: `docs/designs/2026-12-18-static-site.md`, `2026-12-19-google-drive-archive.md`,
`2026-12-19-pdf-downloads.md`, `2026-12-19-tax-forms.md`; `crates/app/src/{ports,service,report,profile}.rs`;
`crates/adapters/archive-files/src/lib.rs` (`BlobStore`, `FilesArchive`); `crates/adapters/blob-gdrive`
(the pattern for an HTTP blob adapter with fake-client tests); `crates/document/src/build.rs`;
`crates/adapters/web/src/{lib,drive/*,downloads}.rs`; `site-src/index.html`; `e2e/*.mjs`.

## Goal
1. **Stage 1, no cloud.** Every pay statement carries what California requires (Labor Code 226,
   246): pay period dates, employer name and address, employee name and SSN last 4, rates and
   hours, deductions, net, sick leave available. The owner can hand the nanny her PDF from the
   statement page with the phone's share sheet. Her copy leaves out the owner's private note.
2. **Encrypted cloud copy.** When the owner signs in, the app keeps two encrypted spaces on the
   owner's own AWS API: `owner` (the full archive, including the backup, for restore) and
   `nanny` (only her statements and a small index of them). The nanny opens the same site on her
   phone, signs in, and reads and downloads her statements. AWS stores only ciphertext.

## Design (every rule of the earlier designs holds)

**Domain.** `WeekInput` gains optional `period_start`, `period_end` (serde default; when absent the
period is the 7 days ending on the pay date). `Date` gains day arithmetic. Validation: start <= end
<= pay date + 0, span <= 31 days.

**Document.** The statement facts add "Pay period", "Employer address", "Employee SSN" (`XXX-XX-1234`
or "(not set)"). A new builder `statement_for_employee` omits the note and "recorded as sent".

**Crypto, new crate `crates/crypto` (`nanny_crypto`).** Pure Rust (RustCrypto `aes-gcm`, `hmac`,
`sha2`), compiles to wasm. `Key` (32 random bytes from a `Random` port). Envelope: `NPE1` magic,
12-byte nonce, AES-256-GCM ciphertext; the associated data is the object id, so ciphertext moved
to another id fails to open. Plaintext inside is a small JSON header (logical key, name, mime)
and the bytes, so the server never sees names, dates or run ids. Object id =
first 16 bytes of HMAC-SHA256(key, logical key), hex. `RecoveryCode`: the key as Crockford
base32 in groups of 4 with a check group; parse rejects typos.
`EncryptingBlobs<B>` implements `BlobStore` by sealing and writing through `B`.

**Keys.** One owner key and one nanny key, both random. The nanny key is also stored, sealed with
the owner key, in the owner space (`keys`), so the owner's recovery code restores both. The owner
key lives in the owner's IndexedDB and on a printed recovery code; the nanny key lives in her
IndexedDB, delivered once by a link with the key in the URL fragment (shown as a QR code), which
the page reads and removes from the address bar at once. Rotating the nanny key re-encrypts her
space and invalidates the old QR.

**Nanny archive.** `NannyArchive<B>` implements `Archive`: `save_statement` writes her statement
PDF; `save_year` writes all her statement PDFs of that year and `index` (JSON: per run id: pay
date, gross, net, object id; YTD; sick leave available); `remove_statement` removes; `save_backup`
does nothing. Archives combine with a new `(A, B)` implementation of `Archive` in `nanny_app`.

**API (new crates).**
- `crates/adapters/api-server` (`nanny_api_server`): driving adapter, an Axum `Router`:
  `PUT/GET/DELETE /v1/{space}/{id}` and `GET /v1/{space}` (list ids). `space` is `owner` or
  `nanny`; `id` 32 lowercase hex. Bodies are envelopes (must start with `NPE1`), at most 5 MB.
  Who may do what: group `writer` read/write both spaces; group `reader` read `nanny` only.
  Identity comes through an `Identify` port (claims from API Gateway's JWT authorizer in Lambda,
  a test header in tests). Storage through an `ObjectStore` port with a memory adapter for tests.
- `crates/adapters/object-s3` (`nanny_object_s3`): `ObjectStore` on S3 (aws-sdk-s3).
- `crates/adapters/api-lambda` (`nanny_api_lambda`, binary `bootstrap`): wires lambda_http, the
  router, S3 and the JWT claims. Built with `cargo lambda build --release --arm64`.
- `crates/adapters/blob-api` (`nanny_blob_api`): `BlobStore` plus `get`/`list` over that HTTP API,
  with a bearer token, through an `HttpClient` port; tested natively with a fake client.

**Web.** A "Cloud copy (AWS)" section in Settings, shown only when `NANNY_API_URL`,
`NANNY_COGNITO_DOMAIN` and `NANNY_COGNITO_CLIENT_ID` are built in (like the Drive client id).
Sign-in: Cognito managed login, authorization code with PKCE, full-page redirect, tokens in
memory only. Owner: create keys, show and confirm the recovery code, show her QR link, sync now,
restore from the cloud, rotate her key. Nanny: `#/mine` lists her statements from the decrypted
index and downloads PDFs. Statement page: "Share PDF" (Web Share with a file, falling back to a
download). CSP `connect-src` adds the API origin and the Cognito domain.

**Infra, `infra/` (Pulumi TypeScript).** S3 bucket: public access blocked, TLS-only policy,
versioning, SSE-S3, noncurrent versions expire after 90 days. Lambda arm64 `provided.al2023`,
role with only `s3:GetObject/PutObject/DeleteObject/ListBucket` on that bucket, logs kept 30 days.
API Gateway HTTP API: JWT authorizer (Cognito issuer, client id audience), CORS only from
`https://brunodslilly.github.io`, throttling. Cognito user pool, Essentials tier, admin-created
users only, MFA required (authenticator app), groups `writer` and `reader`, public app client
(code + PKCE), callback the site URL, managed login domain. Users' emails come from stack config
secrets, never from files in git; `Pulumi.*.yaml` is git-ignored. State in an S3 bucket the owner
creates once; secrets provider AWS KMS. Tests: `tsc`, and a run under Pulumi mocks that checks the
bucket is private, the role is limited, and CORS names only the site.

## Acceptance
- `cargo fmt`, `clippy -D warnings`, `cargo test` for all new crates; wasm clippy for browser crates.
- Crypto: round trip; wrong key, tampered byte, swapped id all fail; recovery code round trip,
  one typo rejected.
- API: every allowed and forbidden (group, method, space) combination; bad id, bad body, too large.
- Web e2e (headless, against a local mock of the API and of Cognito's token endpoint): owner
  records a week, it appears ciphertext-only in the mock store; a second browser opens the QR link,
  signs in as reader, sees and downloads the statement; the reader cannot read `owner`.
- Repo scan finds no email, account id or key material.

## Out of scope
Deploying (owner runs preview and up), GitHub Actions deploy role, passkeys, custom domain.

## Goldfish review (1 reviewer) and resolutions
- Fixed: body cap is 4 MB (base64 to Lambda grows it about a third; Lambda's limit is 6 MB).
- Fixed: the client sends the Cognito **access token**; the authorizer checks `client_id` as the
  audience. `cognito:groups` is parsed from the shape API Gateway passes (`"[writer reader]"`) and
  from a JSON array; tests cover both. The test `Identify` is behind `cfg(test)`/a `test-support`
  feature and never in `bootstrap`.
- Fixed: PKCE verifier and `state` live in `sessionStorage` across the redirect (as Drive does);
  the return route is kept there too. The QR link's key is saved to IndexedDB before any redirect.
  The refresh token lives in `sessionStorage` (survives a reload in the same tab, not a new one).
- Fixed: cloud writes show "Not in the cloud yet (n)" and a "Sync now" button, like Drive; the blob
  adapter keeps a SHA-256 per key and skips unchanged uploads. Listing pages past 1000 keys.
- Stated: restore reads the owner `backup` object by its id, the latest version. AAD binds the
  object id; spaces differ by key. Rotating her key deletes every old `nanny` object first.
- Stated: nanny onboarding is Cognito's invitation email (temporary password), then an
  authenticator app; the `#/mine` page explains the steps.
- Open risk, told to the owner: every `*.github.io` project site of one account shares a browser
  origin, so another of the owner's Pages sites could read the keys from IndexedDB. A custom domain
  for this app removes it; until then, keep only trusted code on the other Pages sites.

## As built (Dec 20)
- Her space holds `years` (the list of years, from the backup), `index/<year>` and `mine/<run id>`
  rather than one `index`, so a year's index is rewritten only when that year changes.
- `nanny_http` now holds the `HttpClient` and `Sleep` ports; the Drive store re-exports them.
- `ApiStore` runs one flush at a time; a second call returns at once and the running flush picks
  up what was queued meanwhile.
- The Lambda builds for arm64 with `cargo lambda build --release --arm64 --output-format zip`
  (about 2.7 MB zipped). Nothing has been deployed.
- Browser test `e2e/cloud.test.mjs` (stubbed API and Cognito): set-up and recovery-code
  confirmation, ciphertext-only objects, her link and page, PDF without the note, her browser
  reading only her space, key replacement, restore in a new browser with the code.
