// AWS for the nanny payroll cloud copy.
//
// Browser (GitHub Pages) --access token--> API Gateway HTTP API (JWT authorizer, Cognito)
//   --> Rust Lambda (crates/adapters/api-lambda) --> private S3 bucket of NPE1 envelopes.
//
// The keys never reach AWS: the bucket holds only ciphertext under HMAC ids. Users' emails come
// from stack config secrets (never from files in git). See README.md for the one-time setup.

import * as aws from "@pulumi/aws";
import * as pulumi from "@pulumi/pulumi";

const config = new pulumi.Config();
const siteOrigin = config.get("siteOrigin") ?? "https://brunodslilly.github.io";
const siteUrl = config.get("siteUrl") ?? `${siteOrigin}/nanny_payroll/`;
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

// ---------- Who: Cognito, admin-created users only, MFA required ----------

export const userPool = new aws.cognito.UserPool("users", {
    userPoolTier: "ESSENTIALS",
    deletionProtection: "ACTIVE",
    usernameAttributes: ["email"],
    autoVerifiedAttributes: ["email"],
    adminCreateUserConfig: { allowAdminCreateUserOnly: true },
    mfaConfiguration: "ON",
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
    explicitAuthFlows: ["ALLOW_REFRESH_TOKEN_AUTH"],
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
    managedLoginVersion: 1,
});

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

function member(name: string, email: pulumi.Output<string>, group: aws.cognito.UserGroup) {
    const user = new aws.cognito.User(name, {
        userPoolId: userPool.id,
        username: email,
        attributes: { email, email_verified: "true" },
        desiredDeliveryMediums: ["EMAIL"],
    });
    new aws.cognito.UserInGroup(name, {
        userPoolId: userPool.id,
        username: user.username,
        groupName: group.name,
    });
}
member("owner", ownerEmail, writer);
if (nannyEmail) {
    member("nanny", nannyEmail, reader);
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
export const cognitoDomain = pulumi.interpolate`https://${domainPrefix}.auth.${region}.amazoncognito.com`;
export const cognitoClientId = client.id;
export const bucketName = bucket.id;
