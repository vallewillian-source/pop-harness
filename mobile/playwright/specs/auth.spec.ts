import { createOrg } from "../../../console/playwright/harness/seed";
import { t } from "../../../console/playwright/fixtures/i18n";
import {
    authUserForOrganizations,
    expect,
    test,
    twoOrganizationUser,
    uniquePart,
    type AuthStubOrganization,
} from "../fixtures/app";

function singleOrg(orgId: string, orgName: string): AuthStubOrganization[] {
    return [{ org_id: orgId, name: orgName, roles: ["owner"] }];
}

async function signInWith(
    page: import("@playwright/test").Page,
    email: string,
    password: string,
): Promise<void> {
    await expect(page.getByTestId("login-email-input")).toBeVisible({ timeout: 30_000 });
    await page.getByTestId("login-email-input").fill(email);
    await page.getByTestId("login-password-input").fill(password);
    await page.getByTestId("login-submit").click();
}

test("[AUTH-02] signs in with e-mail and password and lands on the organization", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name), {
            email: "login@e2e.invalid",
            password: "e2e-login-password",
        }),
    );
    auth.expire();
    await openMobile("/login");
    await expect(page.getByTestId("login-email-input")).toBeVisible({ timeout: 30_000 });
    await expect(page.getByTestId("auth-logo")).toContainText(/\S/);
    expect(await page.getByText(t("login.planEyebrow")).count()).toBe(0);

    await signInWith(page, "login@e2e.invalid", "wrong-password");
    await expect(page.getByTestId("login-password-error")).toHaveText(
        t("login.invalidCredentials"),
    );
    await expect(page.getByTestId("login-password-toggle")).toHaveAttribute(
        "aria-label",
        t("login.showPassword"),
    );
    await page.getByTestId("login-password-toggle").click();
    await expect(page.getByTestId("login-password-toggle")).toHaveAttribute(
        "aria-label",
        t("login.hidePassword"),
    );
    await page.getByTestId("login-password-input").fill("e2e-login-password");
    await page.getByTestId("login-submit").click();

    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);
    expect(auth.calls()).toContain("POST /v1/auth/login");
    expect(auth.calls()).not.toContain("POST /v1/auth/signup");
});

test("[AUTH-03] asks for the verification code on the MFA challenge", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name), {
            email: "mfa@e2e.invalid",
            password: "e2e-mfa-password",
            mfaRequired: true,
            totpCode: "654321",
        }),
    );
    auth.expire();
    await openMobile("/login");
    await signInWith(page, "mfa@e2e.invalid", "e2e-mfa-password");

    await expect(page.getByTestId("login-totp-input")).toBeVisible({ timeout: 15_000 });
    await expect(page.getByTestId("login-alert-text")).toHaveText(t("login.totpRequired"));

    await page.getByTestId("login-totp-input").fill("000000");
    await page.getByTestId("login-submit").click();
    await expect(page.getByTestId("login-totp-error")).toHaveText(t("login.totpInvalid"));

    await page.getByTestId("login-totp-input").fill("654321");
    await page.getByTestId("login-submit").click();
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);
    expect(
        auth.calls().filter((call) => call === "POST /v1/auth/login").length,
    ).toBeGreaterThanOrEqual(3);
});

test("[AUTH-04] creates an account and signs in without a plan picker", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name), {
            email: "signup@e2e.invalid",
            name: "E2E Signup Owner",
        }),
    );
    auth.expire();
    const signupBodies: unknown[] = [];
    page.on("request", (request) => {
        if (request.method() === "POST" && request.url().includes("/v1/auth/signup")) {
            try {
                signupBodies.push(request.postDataJSON());
            } catch {
                return;
            }
        }
    });
    await openMobile("/signup");
    await expect(page.getByTestId("signup-submit")).toBeVisible({ timeout: 30_000 });
    expect(await page.getByText(t("login.planEyebrow")).count()).toBe(0);

    await page.getByTestId("signup-submit").click();
    await expect(page.getByTestId("signup-org-error")).toHaveText(t("login.orgRequired"));
    await expect(page.getByTestId("signup-terms-error")).toHaveText(t("login.termsRequired"));
    expect(auth.calls()).not.toContain("POST /v1/auth/signup");

    await page.getByTestId("signup-org-input").fill("E2E Mobile Company");
    await page.getByTestId("signup-name-input").fill("E2E Signup Owner");
    await page.getByTestId("signup-email-input").fill("signup@e2e.invalid");
    await page.getByTestId("signup-password-input").fill("e2e-signup-password");
    await page.getByTestId("signup-confirm-input").fill("e2e-signup-password");
    await page.getByTestId("signup-terms").click();
    await page.getByTestId("signup-submit").click();

    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);
    expect(signupBodies).toHaveLength(1);
    expect(signupBodies[0]).toEqual({
        organization_name: "E2E Mobile Company",
        display_name: "E2E Signup Owner",
        email: "signup@e2e.invalid",
        password: "e2e-signup-password",
        accept_terms: true,
    });
    expect(auth.calls()).toContain("POST /v1/auth/signup");
});

test("[AUTH-05] requests a password reset link", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name)),
    );
    auth.expire();
    await openMobile("/password/forgot");
    await expect(page.getByTestId("forgot-submit")).toBeVisible({ timeout: 30_000 });

    await page.getByTestId("forgot-email-input").fill("reset@e2e.invalid");
    await page.getByTestId("forgot-submit").click();
    await expect(page.getByTestId("auth-head-title")).toHaveText(t("login.forgotSentTitle"), {
        timeout: 15_000,
    });
    await expect(page.getByTestId("auth-head-subtitle")).toContainText("reset@e2e.invalid");
    expect(auth.calls()).toContain("POST /v1/auth/password/forgot");
});

test("[AUTH-05] resets the password with the token from the link", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name)),
    );
    auth.expire();
    const resetBodies: unknown[] = [];
    page.on("request", (request) => {
        if (request.method() === "POST" && request.url().includes("/v1/auth/password/reset")) {
            try {
                resetBodies.push(request.postDataJSON());
            } catch {
                return;
            }
        }
    });

    await openMobile("/password/reset");
    await expect(page.getByTestId("reset-missing-text")).toHaveText(t("login.resetMissing"), {
        timeout: 30_000,
    });

    await openMobile("/password/reset?token=e2e-reset-token");
    await expect(page.getByTestId("reset-submit")).toBeVisible({ timeout: 30_000 });
    await page.getByTestId("reset-password-input").fill("e2e-new-password");
    await page.getByTestId("reset-confirm-input").fill("e2e-other-password");
    await page.getByTestId("reset-submit").click();
    await expect(page.getByTestId("reset-confirm-error")).toHaveText(t("login.confirmMismatch"));

    await page.getByTestId("reset-confirm-input").fill("e2e-new-password");
    await page.getByTestId("reset-submit").click();
    await expect(page.getByTestId("auth-head-title")).toHaveText(t("login.resetDoneTitle"), {
        timeout: 15_000,
    });
    expect(resetBodies).toHaveLength(1);
    expect(resetBodies[0]).toEqual({
        token: "e2e-reset-token",
        new_password: "e2e-new-password",
    });
    expect(auth.calls()).toContain("POST /v1/auth/password/reset");
});

test("[AUTH-06] restores the session on boot and shows the expiry notice", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name), {
            email: "restore@e2e.invalid",
            password: "e2e-restore-password",
        }),
    );
    auth.expire();
    await openMobile("/login");
    await signInWith(page, "restore@e2e.invalid", "e2e-restore-password");
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);

    auth.restore();
    await openMobile("/");
    await expect(page.getByTestId("login-submit")).toHaveCount(0);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);
    await expect
        .poll(() => auth.calls().filter((call) => call === "POST /v1/auth/refresh").length, {
            timeout: 15_000,
        })
        .toBeGreaterThanOrEqual(2);
    expect(
        auth.calls().filter((call) => call === "POST /v1/auth/login").length,
    ).toBe(1);

    auth.expire();
    await openMobile("/");
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/login");
    await expect(page.getByTestId("login-expired-text")).toHaveText(t("login.expiredBody"), {
        timeout: 30_000,
    });
    expect(
        auth.calls().filter((call) => call === "POST /v1/auth/login").length,
    ).toBe(1);
});

test("[AUTH-07] switches the active organization on restore for a two-org user", async ({
    page,
    harness,
    org,
    api,
    openMobile,
    installAuth,
}) => {
    const suffix = uniquePart();
    const tenantB = `e2e-mobile-b-${suffix}`;
    const created = await createOrg(api, harness.globalToken, {
        name: `E2E Mobile Org B ${suffix}`,
        slug: tenantB,
        externalTenantId: tenantB,
    });
    const first: AuthStubOrganization = { org_id: org.tenant, name: org.name, roles: ["owner"] };
    const second: AuthStubOrganization = {
        org_id: tenantB,
        name: created.name ?? `E2E Mobile Org B ${suffix}`,
        roles: ["owner"],
    };
    const auth = await installAuth(
        page.context(),
        twoOrganizationUser(first, second, {
            email: "two-orgs@e2e.invalid",
            password: "e2e-two-orgs-password",
        }),
    );
    auth.expire();
    await openMobile("/login");
    await signInWith(page, "two-orgs@e2e.invalid", "e2e-two-orgs-password");
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);

    await page.evaluate((tenant) => {
        sessionStorage.setItem("poph-console.activeTenant", tenant);
    }, tenantB);
    await page.evaluate((orgId) => {
        localStorage.setItem("poph-console.lastOrgId", orgId);
    }, created.id);
    auth.restore();
    await openMobile("/");

    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${created.id}/inbox`);
    await expect
        .poll(() => auth.calls().includes("POST /v1/auth/switch-org"), { timeout: 15_000 })
        .toBe(true);
    expect(auth.activeOrgId()).toBe(tenantB);
    const stored = await page.evaluate(() => sessionStorage.getItem("poph-console.sessao"));
    expect(stored ?? "").toContain(created.id);
});

test("[AUTH-08] logout state clears the session and returns to sign-in", async ({
    page,
    org,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(
        page.context(),
        authUserForOrganizations(singleOrg(org.tenant, org.name), {
            email: "logout@e2e.invalid",
            password: "e2e-logout-password",
        }),
    );
    auth.expire();
    await openMobile("/login");
    await signInWith(page, "logout@e2e.invalid", "e2e-logout-password");
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inbox`);
    await expect
        .poll(() => page.evaluate(() => sessionStorage.getItem("poph-console.sessao") ?? ""))
        .not.toBe("");

    auth.expire();
    await openMobile("/");
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/login");
    await expect(page.getByTestId("login-submit")).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(() => page.evaluate(() => sessionStorage.getItem("poph-console.sessao")))
        .toBeNull();
    await expect(page.getByTestId("login-expired-text")).toHaveText(t("login.expiredBody"), {
        timeout: 30_000,
    });
});
