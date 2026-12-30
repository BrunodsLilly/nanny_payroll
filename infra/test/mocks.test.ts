// Runs the program under Pulumi mocks (no AWS) and checks the promises the design makes.
import * as pulumi from "@pulumi/pulumi";
import { strict as assert } from "node:assert";
import { before, test } from "node:test";

type Made = { type: string; name: string; inputs: any };
const made: Made[] = [];

pulumi.runtime.setAllConfig(
    {
        "nanny-payroll:cognitoDomainPrefix": "nanny-payroll-test",
        "nanny-payroll:ownerEmail": "owner@example.com",
        "nanny-payroll:nannyEmail": "employee@example.com",
    },
    ["nanny-payroll:ownerEmail", "nanny-payroll:nannyEmail"],
);

pulumi.runtime.setMocks(
    {
        newResource(args) {
            made.push({ type: args.type, name: args.name, inputs: args.inputs });
            const state: any = { ...args.inputs };
            state.arn ??= `arn:aws:mock:::${args.name}`;
            if (args.type === "aws:apigatewayv2/api:Api") {
                state.apiEndpoint = "https://mock.execute-api.example";
                state.executionArn = "arn:aws:execute-api:mock";
            }
            if (args.type === "aws:lambda/function:Function") state.invokeArn = "arn:aws:lambda:mock";
            return { id: `${args.name}-id`, state };
        },
        call(args) {
            if (args.token === "aws:index/getRegion:getRegion") return { name: "us-west-2", region: "us-west-2" };
            return args.inputs;
        },
    },
    "nanny-payroll",
    "test",
);

let infra: typeof import("../index");

before(async () => {
    infra = await import("../index");
    // Let every resource registration settle.
    await new Promise((r) => setTimeout(r, 200));
});

function value<T>(o: pulumi.Output<T>): Promise<T> {
    return new Promise((resolve) => o.apply(resolve));
}

const of = (type: string) => made.filter((m) => m.type === type);
const one = (type: string) => {
    const all = of(type);
    assert.equal(all.length, 1, `exactly one ${type}`);
    return all[0].inputs;
};

test("the bucket is private, versioned, encrypted and TLS-only", () => {
    const block = one("aws:s3/bucketPublicAccessBlock:BucketPublicAccessBlock");
    for (const k of ["blockPublicAcls", "blockPublicPolicy", "ignorePublicAcls", "restrictPublicBuckets"]) {
        assert.equal(block[k], true, k);
    }
    assert.equal(one("aws:s3/bucketVersioning:BucketVersioning").versioningConfiguration.status, "Enabled");
    const sse = one("aws:s3/bucketServerSideEncryptionConfiguration:BucketServerSideEncryptionConfiguration");
    assert.equal(sse.rules[0].applyServerSideEncryptionByDefault.sseAlgorithm, "AES256");
    const life = one("aws:s3/bucketLifecycleConfiguration:BucketLifecycleConfiguration");
    assert.equal(life.rules[0].noncurrentVersionExpiration.noncurrentDays, 90);
    const policy = JSON.parse(one("aws:s3/bucketPolicy:BucketPolicy").policy);
    assert.deepEqual(policy.Statement.map((s: any) => s.Effect), ["Deny"]);
    assert.equal(policy.Statement[0].Condition.Bool["aws:SecureTransport"], "false");
});

test("the Lambda role may touch only this bucket and its own logs", () => {
    const policy = JSON.parse(one("aws:iam/rolePolicy:RolePolicy").policy);
    const actions = policy.Statement.flatMap((s: any) => s.Action).sort();
    assert.deepEqual(actions, [
        "logs:CreateLogStream",
        "logs:PutLogEvents",
        "s3:DeleteObject",
        "s3:GetObject",
        "s3:ListBucket",
        "s3:PutObject",
    ]);
    for (const s of policy.Statement) {
        assert.ok(!String(s.Resource).includes("*:*") && s.Resource !== "*", `scoped: ${s.Sid}`);
    }
    assert.equal(of("aws:iam/rolePolicyAttachment:RolePolicyAttachment").length, 0, "no managed policies");
});

test("CORS names only the site, and every route needs a Cognito token", async () => {
    const api = one("aws:apigatewayv2/api:Api");
    assert.deepEqual(api.corsConfiguration.allowOrigins, ["https://brunodslilly.github.io"]);
    const routes = of("aws:apigatewayv2/route:Route");
    assert.deepEqual(routes.map((r) => r.inputs.routeKey).sort(), [...infra.routeKeys].sort());
    for (const r of routes) assert.equal(r.inputs.authorizationType, "JWT", r.inputs.routeKey);
    const auth = one("aws:apigatewayv2/authorizer:Authorizer");
    assert.equal(auth.authorizerType, "JWT");
    assert.match(auth.jwtConfiguration.issuer, /^https:\/\/cognito-idp\.us-west-2\.amazonaws\.com\//);
    const stage = one("aws:apigatewayv2/stage:Stage");
    assert.ok(stage.defaultRouteSettings.throttlingRateLimit <= 10);
    // API Gateway refuses an access log format that has no request id.
    assert.match(stage.accessLogSettings.format, /\$context\.(requestId|extendedRequestId)/);
});

test("sign-in: admin-created users, MFA on, code flow with PKCE, no client secret", () => {
    const pool = one("aws:cognito/userPool:UserPool");
    assert.equal(pool.adminCreateUserConfig.allowAdminCreateUserOnly, true);
    assert.equal(pool.mfaConfiguration, "ON");
    const client = one("aws:cognito/userPoolClient:UserPoolClient");
    assert.equal(client.generateSecret, false);
    assert.deepEqual(client.allowedOauthFlows, ["code"]);
    assert.deepEqual(client.callbackUrls, ["https://brunodslilly.github.io/nanny_payroll/"]);
    const groups = of("aws:cognito/userGroup:UserGroup").map((g) => g.inputs.name).sort();
    assert.deepEqual(groups, ["reader", "writer"]);
    assert.equal(of("aws:cognito/user:User").length, 2);
});

test("logs are kept 30 days and outputs are what the site build needs", async () => {
    for (const g of of("aws:cloudwatch/logGroup:LogGroup")) assert.equal(g.inputs.retentionInDays, 30);
    assert.equal(await value(infra.apiUrl), "https://mock.execute-api.example");
    assert.equal(
        await value(infra.cognitoDomain),
        "https://nanny-payroll-test.auth.us-west-2.amazoncognito.com",
    );
});
