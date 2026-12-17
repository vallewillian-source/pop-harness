import { randomUUID } from "node:crypto";
import { expect, test } from "../fixtures";
import { t } from "../fixtures/i18n";
import { createOrg, createOrgToken } from "../harness/seed";
import { TokenLoginPage } from "../pages/auth";
import { ShellPage } from "../pages/shell";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

test("[AUTH-01] global token signs in on the token screen @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id);
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${org.id}/`);
});

test("[AUTH-02] org token signs in scoped to its org", async ({ page, harness, org, tokenLogin }) => {
    const created = await createOrgToken(org.api, org.token, org.id, { label: `auth02-${uniquePart()}` });
    await tokenLogin(page, created.value);
    const shell = new ShellPage(page, harness.baseUrl);
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${org.id}`);
});

test("[AUTH-03] invalid and revoked tokens are rejected", async ({ page, harness, org, api }) => {
    const login = new TokenLoginPage(page, harness.baseUrl);
    await login.goto();
    await login.submit(`poph_invalid_${uniquePart()}`);
    await login.expectInvalidTokenVisible();
    await expect.poll(() => page.url(), { timeout: 10_000 }).toContain("/login/token");

    const created = await createOrgToken(org.api, org.token, org.id, { label: `auth03-${uniquePart()}` });
    await api.request(
        "DELETE",
        `/admin/v1/orgs/${org.id}/tokens/${created.token.id}`,
        org.token,
    );
    await expect(
        api.request("GET", "/admin/v1/orgs?limit=200", created.value),
    ).rejects.toMatchObject({ status: 401 });

    await login.goto();
    await login.submit(created.value);
    await login.expectInvalidTokenVisible();
    await expect.poll(() => page.url(), { timeout: 10_000 }).toContain("/login/token");
});

test("[AUTH-04] logged-out deep link returns through login to the last org", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    await page.addInitScript((orgId: string) => {
        window.localStorage.setItem("poph-console.lastOrgId", orgId);
    }, org.id);
    await page.goto(`${harness.baseUrl}/orgs/${org.id}/inbox`);
    const login = new TokenLoginPage(page, harness.baseUrl);
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/login");
    await expect(login.title()).toBeVisible({ timeout: 30_000 });
    await tokenLogin(page, harness.globalToken);
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${org.id}`);
});

test("[AUTH-05] sign out from the account menu", async ({ harness, org, loginAs }) => {
    const context = await loginAs("owner", { name: "Auth Signout Owner" });
    const humanPage = await context.newPage();
    const shell = new ShellPage(humanPage, harness.baseUrl);
    await shell.gotoOrg(org.id);
    await expect(shell.accountButtonFor("Auth Signout Owner")).toBeVisible({ timeout: 30_000 });
    await shell.openAccountMenu();
    await shell.menuItem(t("shell.accountSignOut")).click();
    await expect.poll(() => humanPage.url(), { timeout: 30_000 }).toContain("/login");
    const login = new TokenLoginPage(humanPage, harness.baseUrl);
    await expect(login.title()).toBeVisible({ timeout: 30_000 });
});

test("[AUTH-05] expired session shows the expired notice", async ({ harness, org, loginAs, identity }) => {
    const context = await loginAs("owner", { name: "Auth Expiry Owner" });
    const humanPage = await context.newPage();
    const shell = new ShellPage(humanPage, harness.baseUrl);
    await shell.gotoOrg(org.id);
    await expect(shell.accountButtonFor("Auth Expiry Owner")).toBeVisible({ timeout: 30_000 });
    identity.expire(context);
    await humanPage.reload();
    await expect.poll(() => humanPage.url(), { timeout: 30_000 }).toContain("/login");
    const login = new TokenLoginPage(humanPage, harness.baseUrl);
    await expect(login.expiredNotice()).toBeVisible({ timeout: 30_000 });
});

test("[AUTH-07] another org URL returns to the active org", async ({
    harness,
    org,
    api,
    loginAs,
}) => {
    const suffix = uniquePart();
    const other = await createOrg(api, harness.globalToken, {
        name: `Auth Other Org ${suffix}`,
        slug: `auth07-other-${suffix}`,
        externalTenantId: `auth07-other-${suffix}`,
    });
    const context = await loginAs("owner", { name: "Auth Org Owner" });
    const humanPage = await context.newPage();
    await humanPage.goto(`${harness.baseUrl}/orgs/${other.id}/inicio`);
    await expect.poll(() => humanPage.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
});
