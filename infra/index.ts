// AWS for the nanny payroll cloud copy.
//
// Browser --loads the page from--> CloudFront --> private S3 bucket of the built site
//   (its own web origin: no other site shares the browser storage that holds the keys).
// Browser --access token--> API Gateway HTTP API (JWT authorizer, Cognito)
//   --> Rust Lambda (crates/adapters/api-lambda) --> private S3 bucket of NPE1 envelopes.
// GitHub Actions on master --OIDC, no stored keys--> a role that may only upload the site.
//
// The keys never reach AWS: the bucket holds only ciphertext under HMAC ids. Users' emails come
// from stack config secrets (never from files in git). See README.md for the one-time setup.

import * as aws from "@pulumi/aws";
import * as pulumi from "@pulumi/pulumi";

const config = new pulumi.Config();
// The repository whose master branch may upload the site, as GitHub names it in the OIDC token's
// sub claim: owner and repository, each with its permanent id, so a later repository reusing the
// name doesn't match.
const githubRepo = config.get("githubRepo") ?? "BrunodsLilly@92108779/nanny_payroll@1432666275";
// Globally unique prefix for the Cognito sign-in domain, e.g. "nanny-payroll-<random>".
const domainPrefix = config.require("cognitoDomainPrefix");
const ownerEmail = config.requireSecret("ownerEmail");
const nannyEmail = config.getSecret("nannyEmail");
// Built by `cargo lambda build --release --arm64 --output-format zip -p nanny_api_lambda`.
const lambdaZip = config.get("lambdaZip") ?? "../target/lambda/bootstrap/bootstrap.zip";

const region = aws.getRegionOutput().region;
const tags = { app: "nanny-payroll" };

// ---------- Storage: one private bucket, ciphertext only ----------

export const bucket = new aws.s3.Bucket("data", { forceDestroy: false, tags });

new aws.s3.BucketOwnershipControls("data", {
    bucket: bucket.id,
    rule: { objectOwnership: "BucketOwnerEnforced" },
});

new aws.s3.BucketPublicAccessBlock("data", {
    bucket: bucket.id,
    blockPublicAcls: true,
    blockPublicPolicy: true,
    ignorePublicAcls: true,
    restrictPublicBuckets: true,
});

new aws.s3.BucketVersioning("data", {
    bucket: bucket.id,
    versioningConfiguration: { status: "Enabled" },
});

new aws.s3.BucketServerSideEncryptionConfiguration("data", {
    bucket: bucket.id,
    rules: [{ applyServerSideEncryptionByDefault: { sseAlgorithm: "AES256" } }],
});

new aws.s3.BucketLifecycleConfiguration("data", {
    bucket: bucket.id,
    rules: [
        {
            id: "old-versions",
            status: "Enabled",
            filter: {},
            noncurrentVersionExpiration: { noncurrentDays: 90 },
            abortIncompleteMultipartUpload: { daysAfterInitiation: 1 },
        },
    ],
});

new aws.s3.BucketPolicy("data-tls-only", {
    bucket: bucket.id,
    policy: pulumi.jsonStringify({
        Version: "2012-10-17",
        Statement: [
            {
                Sid: "TlsOnly",
                Effect: "Deny",
                Principal: "*",
                Action: "s3:*",
                Resource: [bucket.arn, pulumi.interpolate`${bucket.arn}/*`],
                Condition: { Bool: { "aws:SecureTransport": "false" } },
            },
        ],
    }),
});

// ---------- The site: private bucket behind CloudFront, on its own origin ----------

export const siteBucket = new aws.s3.Bucket("site", { forceDestroy: true, tags });

new aws.s3.BucketOwnershipControls("site", {
    bucket: siteBucket.id,
    rule: { objectOwnership: "BucketOwnerEnforced" },
});

new aws.s3.BucketPublicAccessBlock("site", {
    bucket: siteBucket.id,
    blockPublicAcls: true,
    blockPublicPolicy: true,
    ignorePublicAcls: true,
    restrictPublicBuckets: true,
});

new aws.s3.BucketServerSideEncryptionConfiguration("site", {
    bucket: siteBucket.id,
    rules: [{ applyServerSideEncryptionByDefault: { sseAlgorithm: "AES256" } }],
});

const oac = new aws.cloudfront.OriginAccessControl("site", {
    originAccessControlOriginType: "s3",
    signingBehavior: "always",
    signingProtocol: "sigv4",
    description: "CloudFront reads the nanny payroll site bucket",
});

// The page's own CSP (a meta tag, built by scripts/build-site.sh) limits scripts and connections;
// headers add what a meta tag can't: no framing, HTTPS only.
const headers = new aws.cloudfront.ResponseHeadersPolicy("site", {
    securityHeadersConfig: {
        strictTransportSecurity: {
            accessControlMaxAgeSec: 31536000,
            includeSubdomains: true,
            preload: false,
            override: true,
        },
        contentTypeOptions: { override: true },
        frameOptions: { frameOption: "DENY", override: true },
        referrerPolicy: { referrerPolicy: "no-referrer", override: true },
        contentSecurityPolicy: {
            contentSecurityPolicy: "frame-ancestors 'none'; object-src 'none'; base-uri 'none'",
            override: true,
        },
    },
});

// AWS managed cache policy "CachingOptimized". Deploys invalidate everything; files are uploaded
// with Cache-Control: no-cache so browsers revalidate.
const cachingOptimized = "658327ea-f89d-4fab-a63d-7e88639e58f6";

export const distribution = new aws.cloudfront.Distribution("site", {
    enabled: true,
    comment: "nanny payroll site",
    defaultRootObject: "index.html",
    priceClass: "PriceClass_100",
    httpVersion: "http2and3",
    isIpv6Enabled: true,
    origins: [
        {
            originId: "site",
            domainName: siteBucket.bucketRegionalDomainName,
            originAccessControlId: oac.id,
        },
    ],
    defaultCacheBehavior: {
        targetOriginId: "site",
        viewerProtocolPolicy: "redirect-to-https",
        allowedMethods: ["GET", "HEAD"],
        cachedMethods: ["GET", "HEAD"],
        compress: true,
        cachePolicyId: cachingOptimized,
        responseHeadersPolicyId: headers.id,
    },
    restrictions: { geoRestriction: { restrictionType: "none" } },
    viewerCertificate: { cloudfrontDefaultCertificate: true },
    tags,
});

new aws.s3.BucketPolicy("site", {
    bucket: siteBucket.id,
    policy: pulumi.jsonStringify({
        Version: "2012-10-17",
        Statement: [
            {
                Sid: "CloudFrontReads",
                Effect: "Allow",
                Principal: { Service: "cloudfront.amazonaws.com" },
                Action: "s3:GetObject",
                Resource: pulumi.interpolate`${siteBucket.arn}/*`,
                Condition: { StringEquals: { "AWS:SourceArn": distribution.arn } },
            },
            {
                Sid: "TlsOnly",
                Effect: "Deny",
                Principal: "*",
                Action: "s3:*",
                Resource: [siteBucket.arn, pulumi.interpolate`${siteBucket.arn}/*`],
                Condition: { Bool: { "aws:SecureTransport": "false" } },
            },
        ],
    }),
});

// Override only to put the site somewhere else (for example a custom domain in front).
const siteOrigin: pulumi.Input<string> =
    config.get("siteOrigin") ?? pulumi.interpolate`https://${distribution.domainName}`;
const siteUrl: pulumi.Input<string> = config.get("siteUrl") ?? pulumi.interpolate`${siteOrigin}/`;

// GitHub Actions signs in with OIDC: only master of this repository, only to upload the site.
const github = new aws.iam.OpenIdConnectProvider("github", {
    url: "https://token.actions.githubusercontent.com",
    clientIdLists: ["sts.amazonaws.com"],
    tags,
});

const deployRole = new aws.iam.Role("site-deploy", {
    assumeRolePolicy: pulumi.jsonStringify({
        Version: "2012-10-17",
        Statement: [
            {
                Effect: "Allow",
                Principal: { Federated: github.arn },
                Action: "sts:AssumeRoleWithWebIdentity",
                Condition: {
                    StringEquals: {
                        "token.actions.githubusercontent.com:aud": "sts.amazonaws.com",
                        "token.actions.githubusercontent.com:sub": `repo:${githubRepo}:ref:refs/heads/master`,
                    },
                },
            },
        ],
    }),
    maxSessionDuration: 3600,
    tags,
});

new aws.iam.RolePolicy("site-deploy", {
    role: deployRole.id,
    policy: pulumi.jsonStringify({
        Version: "2012-10-17",
        Statement: [
            {
                Sid: "Files",
                Effect: "Allow",
                Action: ["s3:PutObject", "s3:DeleteObject"],
                Resource: pulumi.interpolate`${siteBucket.arn}/*`,
            },
            {
                Sid: "List",
                Effect: "Allow",
                Action: ["s3:ListBucket"],
                Resource: siteBucket.arn,
            },
            {
                Sid: "Invalidate",
                Effect: "Allow",
                Action: ["cloudfront:CreateInvalidation"],
                Resource: distribution.arn,
            },
        ],
    }),
});

// ---------- Who: Cognito, admin-created users only ----------
//
// Without `senderEmail`: everyone signs in with a password and an authenticator app.
// With it (needed before the employee is invited): she types her email and gets a code, then can
// add Face ID or a fingerprint; no password. Cognito sends codes only through SES, from an address
// that is yours. Codes and required MFA can't be on together, so MFA becomes optional; an account
// that has an authenticator app still can't get in without it, so the owner must have added
// theirs before this is turned on (README.md).

const senderEmail = config.getSecret("senderEmail");
const signInDomain = pulumi.interpolate`${domainPrefix}.auth.${region}.amazoncognito.com`;

// Each address confirms itself through a link AWS emails it. While SES is in its sandbox, which is
// enough here, it sends only to confirmed addresses, so hers is one too.
const sender = senderEmail && new aws.ses.EmailIdentity("sender", { email: senderEmail });
if (senderEmail && nannyEmail) {
    new aws.ses.EmailIdentity("nanny", { email: nannyEmail });
}

export const userPool = new aws.cognito.UserPool("users", {
    userPoolTier: "ESSENTIALS",
    deletionProtection: "ACTIVE",
    usernameAttributes: ["email"],
    autoVerifiedAttributes: ["email"],
    adminCreateUserConfig: { allowAdminCreateUserOnly: true },
    mfaConfiguration: senderEmail ? "OPTIONAL" : "ON",
    ...(sender && {
        signInPolicy: { allowedFirstAuthFactors: ["PASSWORD", "EMAIL_OTP", "WEB_AUTHN"] },
        webAuthnConfiguration: { relyingPartyId: signInDomain, userVerification: "required" },
        emailConfiguration: {
            emailSendingAccount: "DEVELOPER",
            sourceArn: sender.arn,
            fromEmailAddress: sender.email,
        },
    }),
    softwareTokenMfaConfiguration: { enabled: true },
    passwordPolicy: {
        minimumLength: 12,
        requireLowercase: true,
        requireUppercase: true,
        requireNumbers: true,
        requireSymbols: false,
        temporaryPasswordValidityDays: 7,
    },
    accountRecoverySetting: {
        recoveryMechanisms: [{ name: "verified_email", priority: 1 }],
    },
    tags,
});

export const client = new aws.cognito.UserPoolClient("site", {
    userPoolId: userPool.id,
    generateSecret: false,
    allowedOauthFlowsUserPoolClient: true,
    allowedOauthFlows: ["code"],
    allowedOauthScopes: ["openid", "email"],
    supportedIdentityProviders: ["COGNITO"],
    callbackUrls: [siteUrl],
    logoutUrls: [siteUrl],
    explicitAuthFlows: senderEmail
        ? ["ALLOW_USER_AUTH", "ALLOW_REFRESH_TOKEN_AUTH"]
        : ["ALLOW_REFRESH_TOKEN_AUTH"],
    preventUserExistenceErrors: "ENABLED",
    enableTokenRevocation: true,
    accessTokenValidity: 60,
    idTokenValidity: 60,
    refreshTokenValidity: 30,
    tokenValidityUnits: { accessToken: "minutes", idToken: "minutes", refreshToken: "days" },
});

new aws.cognito.UserPoolDomain("signin", {
    domain: domainPrefix,
    userPoolId: userPool.id,
    // Codes and passkeys are only on the newer sign-in page, which needs a style to show at all.
    managedLoginVersion: senderEmail ? 2 : 1,
});
if (senderEmail) {
    new aws.cognito.ManagedLoginBranding("signin", {
        userPoolId: userPool.id,
        clientId: client.id,
        useCognitoProvidedValues: true,
    });
}

const writer = new aws.cognito.UserGroup("writer", {
    name: "writer",
    userPoolId: userPool.id,
    description: "The employer: reads and writes both spaces.",
});
const reader = new aws.cognito.UserGroup("reader", {
    name: "reader",
    userPoolId: userPool.id,
    description: "The employee: reads her own space only.",
});

function member(
    name: string,
    email: pulumi.Output<string>,
    group: aws.cognito.UserGroup,
    invite: Partial<aws.cognito.UserArgs>,
) {
    const user = new aws.cognito.User(name, {
        userPoolId: userPool.id,
        username: email,
        attributes: { email, email_verified: "true" },
        ...invite,
    });
    new aws.cognito.UserInGroup(name, {
        userPoolId: userPool.id,
        username: user.username,
        groupName: group.name,
    });
}
const emailPassword = { desiredDeliveryMediums: ["EMAIL"] };
member("owner", ownerEmail, writer, emailPassword);
if (nannyEmail) {
    // With codes she needs no password, so Cognito sends her nothing: her card is the invitation.
    member("nanny", nannyEmail, reader, senderEmail ? { messageAction: "SUPPRESS" } : emailPassword);
}

// ---------- Compute: the Rust Lambda, allowed only this bucket ----------

const logs = new aws.cloudwatch.LogGroup("api", {
    name: "/aws/lambda/nanny-payroll-api",
    retentionInDays: 30,
    tags,
});

const role = new aws.iam.Role("api", {
    assumeRolePolicy: aws.iam.assumeRolePolicyForPrincipal({ Service: "lambda.amazonaws.com" }),
    tags,
});

new aws.iam.RolePolicy("api", {
    role: role.id,
    policy: pulumi.jsonStringify({
        Version: "2012-10-17",
        Statement: [
            {
                Sid: "Objects",
                Effect: "Allow",
                Action: ["s3:GetObject", "s3:PutObject", "s3:DeleteObject"],
                Resource: pulumi.interpolate`${bucket.arn}/*`,
            },
            {
                Sid: "List",
                Effect: "Allow",
                Action: ["s3:ListBucket"],
                Resource: bucket.arn,
            },
            {
                Sid: "Logs",
                Effect: "Allow",
                Action: ["logs:CreateLogStream", "logs:PutLogEvents"],
                Resource: pulumi.interpolate`${logs.arn}:*`,
            },
        ],
    }),
});

export const fn = new aws.lambda.Function("api", {
    name: "nanny-payroll-api",
    runtime: "provided.al2023",
    architectures: ["arm64"],
    handler: "bootstrap",
    code: new pulumi.asset.FileArchive(lambdaZip),
    role: role.arn,
    memorySize: 256,
    timeout: 10,
    environment: { variables: { BUCKET: bucket.id } },
    loggingConfig: { logFormat: "Text", logGroup: logs.name },
    tags,
});

// ---------- Front door: HTTP API with the JWT authorizer ----------

export const api = new aws.apigatewayv2.Api("api", {
    protocolType: "HTTP",
    corsConfiguration: {
        allowOrigins: [siteOrigin],
        allowMethods: ["GET", "PUT", "DELETE"],
        allowHeaders: ["authorization", "content-type"],
        maxAge: 3600,
    },
    tags,
});

const authorizer = new aws.apigatewayv2.Authorizer("cognito", {
    apiId: api.id,
    authorizerType: "JWT",
    identitySources: ["$request.header.Authorization"],
    jwtConfiguration: {
        // Access tokens carry client_id, which the authorizer accepts as the audience.
        audiences: [client.id],
        issuer: pulumi.interpolate`https://cognito-idp.${region}.amazonaws.com/${userPool.id}`,
    },
});

const integration = new aws.apigatewayv2.Integration("api", {
    apiId: api.id,
    integrationType: "AWS_PROXY",
    integrationUri: fn.invokeArn,
    payloadFormatVersion: "2.0",
});

export const routeKeys = [
    "GET /v1/{space}",
    "GET /v1/{space}/{id}",
    "PUT /v1/{space}/{id}",
    "DELETE /v1/{space}/{id}",
];
routeKeys.forEach(
    (routeKey, i) =>
        new aws.apigatewayv2.Route(`route-${i}`, {
            apiId: api.id,
            routeKey,
            authorizationType: "JWT",
            authorizerId: authorizer.id,
            target: pulumi.interpolate`integrations/${integration.id}`,
        }),
);

const accessLogs = new aws.cloudwatch.LogGroup("api-access", {
    retentionInDays: 30,
    tags,
});

new aws.apigatewayv2.Stage("default", {
    apiId: api.id,
    name: "$default",
    autoDeploy: true,
    defaultRouteSettings: { throttlingBurstLimit: 20, throttlingRateLimit: 10 },
    accessLogSettings: {
        destinationArn: accessLogs.arn,
        // No IPs or user agents: when, what route, the result. AWS refuses a format without a request id.
        format: JSON.stringify({
            requestId: "$context.requestId",
            time: "$context.requestTime",
            route: "$context.routeKey",
            status: "$context.status",
            error: "$context.authorizer.error",
        }),
    },
    tags,
});

new aws.lambda.Permission("api", {
    action: "lambda:InvokeFunction",
    function: fn.name,
    principal: "apigateway.amazonaws.com",
    sourceArn: pulumi.interpolate`${api.executionArn}/*/*`,
});

// ---------- What the site build needs (none of it secret) ----------

export const apiUrl = api.apiEndpoint;
export const cognitoDomain = pulumi.interpolate`https://${signInDomain}`;
export const cognitoClientId = client.id;
export const bucketName = bucket.id;
// The site deploy (repository variables and one secret; see README.md).
export const siteAddress = siteUrl;
export const siteBucketName = siteBucket.id;
export const distributionId = distribution.id;
// Holds the account number: store it as a repository secret, never a variable or a log line.
export const deployRoleArn = pulumi.secret(deployRole.arn);
