# infra: the encrypted cloud copy on AWS

Pulumi (TypeScript) for: a private S3 bucket of ciphertext, the Rust Lambda
(`crates/adapters/api-lambda`), an HTTP API with a Cognito JWT authorizer, and the Cognito user
pool (admin-created users, groups `writer` and `reader`; password and authenticator app, or an
emailed code and Face ID for the employee once `senderEmail` is set).

AWS never holds a key: the browser seals every file (AES-256-GCM) and stores it under an HMAC id.
The design and its review are in `docs/designs/2026-12-20-aws-encrypted-sync.md`.

Nothing here runs by itself. You run every command below on your own machine, signed in with your
own SSO profile. Nothing in this folder holds an account id, an email or a key; your emails go in
as stack secrets, and `Pulumi.*.yaml` is git-ignored.

## Once: tools and sign-in

Every tool comes from the repository's Nix dev shell (`flake.nix`): awscli, Pulumi with its
Node.js plugin, cargo-lambda with zig, Node 22 and the pinned Rust (with the aarch64 target).
Install nothing with brew or by hand.

This is written for an account made with the new AWS sign-up (AWS Builder ID, projects). It
needs no "advanced features" (activating them can't be undone and removes the spend limit), no
IAM Identity Center setup and no access keys: `aws login` signs the CLI in through your browser.
Such an account lives in the Region AWS assigned it, US East (Ohio) `us-east-2` for a US address,
and can't create resources elsewhere, so everything below uses that Region.

```sh
cd nanny_payroll
nix develop                               # every command below runs inside this shell
aws login --profile nanny-login --region us-east-2   # browser opens: sign in, pick your project
aws sts get-caller-identity --profile nanny-login    # works: the CLI is signed in
```

`aws login` sessions last up to 12 hours; run it again when commands say the token expired. Run
Pulumi inside `nix develop`, since the second profile calls the shell's `aws`.
Pulumi reads credentials through a second profile that asks the CLI for them, so add this once
to `~/.aws/config` (it holds no secret):

```ini
[profile nanny]
credential_process = aws configure export-credentials --profile nanny-login --format process
region = us-east-2
```

```sh
export AWS_PROFILE=nanny AWS_REGION=us-east-2
aws sts get-caller-identity               # works through the second profile too
```

## Once: where Pulumi keeps its state

State goes in an S3 bucket of yours and stack secrets are encrypted with a KMS key of yours, so no
third party holds either. Pick a bucket name nobody else has (for example with a random suffix):

```sh
STATE=nanny-payroll-pulumi-state-$(openssl rand -hex 4)
aws s3api create-bucket --bucket "$STATE" --create-bucket-configuration LocationConstraint=us-east-2
aws s3api put-public-access-block --bucket "$STATE" --public-access-block-configuration \
  BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
aws s3api put-bucket-versioning --bucket "$STATE" --versioning-configuration Status=Enabled
KEY=$(aws kms create-key --description "nanny payroll pulumi secrets" --query KeyMetadata.KeyId --output text)
aws kms create-alias --alias-name alias/nanny-payroll-pulumi --target-key-id "$KEY"

pulumi login "s3://$STATE?region=us-east-2&awssdk=v2"
cd infra && npm ci
pulumi stack init prod --secrets-provider="awskms://alias/nanny-payroll-pulumi?region=us-east-2"
```

## Once: settings

```sh
pulumi config set cognitoDomainPrefix nanny-payroll-$(openssl rand -hex 3)
pulumi config set --secret ownerEmail      # it asks for the value; nothing lands in shell history
pulumi config set --secret nannyEmail      # optional until she is ready
```

The site is served by this stack's CloudFront distribution, on its own `*.cloudfront.net`
address, so no other site shares its browser storage. `siteOrigin` and `siteUrl` default to that
address; set them only if a custom domain goes in front. `githubRepo` (default
`BrunodsLilly@92108779/nanny_payroll@1432666275`) is the repository whose `master` may upload the
site, written as GitHub's OIDC token names it: owner and repository with their permanent ids.

## Each deploy

```sh
# from the repo root: the Lambda, for arm64
cargo lambda build --release --arm64 --output-format zip -p nanny_api_lambda
cd infra
npm test             # type check and the mock run (no AWS)
pulumi preview       # read it: what will be created, changed, deleted
pulumi up            # only after the preview looks right
pulumi stack output apiUrl   # and each name below, one at a time: the full output holds the account number
```

Then, once, give GitHub what the site build and upload need (Settings, Secrets and variables,
Actions). From the mini with `gh`:

```sh
gh variable set NANNY_API_URL           --body "$(pulumi stack output apiUrl)"
gh variable set NANNY_COGNITO_DOMAIN    --body "$(pulumi stack output cognitoDomain)"
gh variable set NANNY_COGNITO_CLIENT_ID --body "$(pulumi stack output cognitoClientId)"
gh variable set NANNY_SITE_BUCKET       --body "$(pulumi stack output siteBucketName)"
gh variable set NANNY_SITE_DISTRIBUTION --body "$(pulumi stack output distributionId)"
gh variable set NANNY_SITE_URL          --body "$(pulumi stack output siteAddress)"
gh variable set NANNY_AWS_REGION        --body us-east-2
pulumi stack output --show-secrets deployRoleArn | gh secret set AWS_SITE_DEPLOY_ROLE
```

The role is a secret because its name holds the account number. The next push to `master`
uploads the site to the bucket, and the old GitHub Pages address turns into a notice that the
site moved (it keeps working, without the cloud copy, so a backup can still be downloaded there).

If Google Drive is on, add the new address to the Google OAuth client: its origin under
Authorized JavaScript origins, and the address with its trailing slash under Authorized redirect
URIs.

Moving from the old address: browser data stays with the address it was saved on. On the old
page, download a backup (Backup page); on the new one, import it. Cloud keys made on the old page
come back with the recovery code.

Cognito emails each user a temporary password. At first sign-in they set a password and add an
authenticator app.

## Before inviting the employee: codes instead of a password

With `senderEmail` set she types her email, gets a code, and can then add Face ID or a
fingerprint. In this order:

1. Sign in yourself first, with your password and your authenticator app added. This setting makes
   the authenticator app optional for accounts that have none; an account that has one still needs
   it, and can't use a code instead.
2. `pulumi config set --secret senderEmail` (an address of yours; codes come from it), then
   `pulumi preview` and `pulumi up`. AWS emails that address a link: open it. Codes don't arrive
   until you do.
3. When she agrees, `pulumi config set --secret nannyEmail`, `pulumi preview`, `pulumi up`. AWS
   emails her one link to confirm her address (SES in its sandbox sends only to confirmed
   addresses). Tell her it is coming. Cognito itself sends her no invitation.
4. Sign in on your browser, print her card (Settings, "Her card"), and sit with her for the first
   sign-in: scan, type the email, type the code, say yes to Face ID.

A code is only as private as her mailbox, so the card matters too: without the key in it, a
signed-in browser still can't read anything.

## Costs and undo

At this size: S3, CloudFront, Lambda and API Gateway stay within cents a month (CloudFront's
always-free allowance covers 1 TB and 10 million requests a month); Cognito Essentials is free
for the first 10,000 monthly users. The user pool has deletion protection; to remove everything,
set `deletionProtection` to `INACTIVE`, `pulumi up`, then `pulumi destroy`. The data bucket keeps
earlier versions of each file for 90 days.
