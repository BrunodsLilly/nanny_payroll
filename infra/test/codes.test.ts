// The program with `senderEmail` set: the employee signs in with an emailed code or a passkey.
import * as pulumi from "@pulumi/pulumi";
import { strict as assert } from "node:assert";
import { before, test } from "node:test";

const made: { type: string; name: string; inputs: any }[] = [];

pulumi.runtime.setAllConfig(
    {
        "nanny-payroll:cognitoDomainPrefix": "nanny-payroll-test",
        "nanny-payroll:ownerEmail": "owner@example.com",
        "nanny-payroll:nannyEmail": "employee@example.com",
        "nanny-payroll:senderEmail": "sender@example.com",
    },
    ["nanny-payroll:ownerEmail", "nanny-payroll:nannyEmail", "nanny-payroll:senderEmail"],
);
pulumi.runtime.setMocks(
    {
        newResource(args) {
            made.push({ type: args.type, name: args.name, inputs: args.inputs });
            return { id: `${args.name}-id`, state: { arn: `arn:aws:mock:::${args.name}`, ...args.inputs } };
        },
        call: (args) => (args.token.startsWith("aws:index/getRegion") ? { region: "us-west-2" } : args.inputs),
    },
    "nanny-payroll",
    "test",
);

before(async () => {
    await import("../index");
    await new Promise((r) => setTimeout(r, 200));
});

const get = (type: string, name: string) => {
    const found = made.filter((m) => m.type === type && m.name === name);
    assert.equal(found.length, 1, `${type} ${name}`);
    return found[0].inputs;
};
// Mocks hand secrets over in a wrapper.
const plain = (v: any) => (v && typeof v === "object" && "value" in v ? v.value : v);

test("codes and passkeys on the new sign-in page, still only for accounts the owner made", () => {
    const pool = get("aws:cognito/userPool:UserPool", "users");
    assert.equal(pool.adminCreateUserConfig.allowAdminCreateUserOnly, true);
    assert.equal(pool.mfaConfiguration, "OPTIONAL");
    assert.deepEqual(pool.softwareTokenMfaConfiguration, { enabled: true });
    assert.deepEqual(pool.signInPolicy.allowedFirstAuthFactors, ["PASSWORD", "EMAIL_OTP", "WEB_AUTHN"]);
    assert.deepEqual(pool.webAuthnConfiguration, {
        relyingPartyId: "nanny-payroll-test.auth.us-west-2.amazoncognito.com",
        userVerification: "required",
    });
    assert.equal(plain(pool.emailConfiguration).emailSendingAccount, "DEVELOPER");
    const client = get("aws:cognito/userPoolClient:UserPoolClient", "site");
    assert.deepEqual(client.explicitAuthFlows, ["ALLOW_USER_AUTH", "ALLOW_REFRESH_TOKEN_AUTH"]);
    assert.equal(get("aws:cognito/userPoolDomain:UserPoolDomain", "signin").managedLoginVersion, 2);
    assert.equal(get("aws:cognito/managedLoginBranding:ManagedLoginBranding", "signin").useCognitoProvidedValues, true);
});

test("the employee's account is a reader and Cognito emails her no invitation", () => {
    const her = get("aws:cognito/user:User", "nanny");
    assert.equal(her.messageAction, "SUPPRESS");
    assert.equal(her.desiredDeliveryMediums, undefined);
    assert.equal(get("aws:cognito/userInGroup:UserInGroup", "nanny").groupName, "reader");
    assert.equal(get("aws:cognito/userInGroup:UserInGroup", "owner").groupName, "writer");
});
