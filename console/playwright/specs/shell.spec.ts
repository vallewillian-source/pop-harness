import { randomUUID } from "node:crypto";
import type { Browser, BrowserContext, Page } from "@playwright/test";
import { expect, test, userForRole, type E2eFixtures, type E2eOrg, type IdentityClient } from "../fixtures";
import { t, tPt, type Tx } from "../fixtures/i18n";
import type { ApiClient } from "../harness/api";
import {
    createAgent,
    createDepartment,
    createIntegration,
    createOrg,
    type JsonRecord,
} from "../harness/seed";
import type { E2eOrgMembership } from "../stubs/identity";
import { AgentPage } from "../pages/agent";
import { ShellPage } from "../pages/shell";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

async function storageValue(page: Page, key: string): Promise<string | null> {
    return page.evaluate((name: string) => window.localStorage.getItem(name), key);
}

async function seedAgent(org: E2eOrg): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Shell Dept ${suffix}`,
    });
    return createAgent(org.api, org.token, org.id, {
        name: `Shell Agent ${suffix}`,
        slug: `e2e-shell-agent-${suffix}`,
        departmentId: department.id,
    });
}

interface HumanSwitchState {
    expired: boolean;
    activeTenant: string;
    switchRequests: string[];
}

interface SecondOrg {
    id: string;
    name: string;
    tenant: string;
}

async function loginHumanTwoOrgs(
    browser: Browser,
    identity: IdentityClient,
    api: ApiClient,
    prefs: E2eFixtures["prefs"],
    first: E2eOrg,
    second: SecondOrg,
): Promise<{ context: BrowserContext; page: Page; state: HumanSwitchState }> {
    const user = userForRole("owner", first.tenant, { name: "E2E Switcher" });
    const memberships: E2eOrgMembership[] = [
        { tenant: first.tenant, name: first.name, roles: ["owner"] },
        { tenant: second.tenant, name: second.name, roles: ["owner"] },
    ];
    const state: HumanSwitchState = {
        expired: false,
        activeTenant: first.tenant,
        switchRequests: [],
    };
    const rolesFor = (tenant: string): string[] => {
        const found = memberships.find((item) => item.tenant === tenant);
        return found ? [...found.roles] : ["owner"];
    };
    const mintFor = async (tenant: string): Promise<string> =>
        identity.mint(user, { org_id: tenant, roles: rolesFor(tenant) });
    const humanAuth = async () => ({
        access_token: await mintFor(state.activeTenant),
        token_type: "Bearer",
        expires_in: 3600,
        user: {
            id: user.sub,
            email: user.email,
            display_name: user.name,
            organizations: memberships.map((item) => ({
                org_id: item.tenant,
                name: item.name,
                roles: [...item.roles],
            })),
        },
    });
    const context = await browser.newContext();
    await context.route(/\/v1\/auth\/refresh(?:\?.*)?$/, async (route) => {
        if (state.expired) {
            await route.fulfill({
                status: 401,
                contentType: "application/json",
                body: JSON.stringify({ code: "session_expired", message: "session expired" }),
            });
            return;
        }
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify(await humanAuth()),
        });
    });
    await context.route(/\/v1\/auth\/logout(?:\?.*)?$/, async (route) => {
        state.expired = true;
        await route.fulfill({ status: 204, body: "" });
    });
    await context.route(/\/v1\/auth\/switch-org(?:\?.*)?$/, async (route) => {
        if (state.expired) {
            await route.fulfill({
                status: 401,
                contentType: "application/json",
                body: JSON.stringify({ code: "session_expired", message: "session expired" }),
            });
            return;
        }
        let requested = "";
        try {
            const body = route.request().postDataJSON() as { org_id?: unknown; tenant?: unknown };
            requested =
                typeof body?.org_id === "string"
                    ? body.org_id
                    : typeof body?.tenant === "string"
                      ? body.tenant
                      : "";
        } catch {
            requested = "";
        }
        if (requested !== "") {
            state.activeTenant = requested;
            state.switchRequests.push(requested);
        }
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                access_token: await mintFor(state.activeTenant),
                token_type: "Bearer",
                expires_in: 3600,
            }),
        });
    });
    await context.route(/\/v1\/auth\/reauthenticate(?:\?.*)?$/, async (route) => {
        const now = Math.floor(Date.now() / 1000);
        const token = await identity.mint(user, {
            org_id: state.activeTenant,
            roles: rolesFor(state.activeTenant),
            auth_time: now,
        });
        await route.fulfill({
            status: 200,
            contentType: "application/json",
            body: JSON.stringify({
                reauth_token: token,
                auth_time: new Date(now * 1000).toISOString(),
                expires_at: new Date((now + 3600) * 1000).toISOString(),
                user: { id: user.sub, display_name: user.name, email: user.email },
                organizations: memberships.map((item) => ({
                    id: item.tenant,
                    name: item.name,
                    roles: [...item.roles],
                })),
            }),
        });
    });
    await prefs(context, { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await api.request("GET", `/admin/v1/orgs/${first.id}/members`, await mintFor(first.tenant));
    await api.request("GET", `/admin/v1/orgs/${second.id}/members`, await mintFor(second.tenant));
    const page = await context.newPage();
    return { context, page, state };
}

test("[SHELL-01] rail links navigate to every section @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id, "inicio");
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    const cases: Array<{ key: Tx; path: string }> = [
        { key: "shell.navAssistants", path: "/agents" },
        { key: "shell.navKnowledge", path: "/knowledge" },
        { key: "shell.navChannels", path: "/channels" },
        { key: "shell.navCatalog", path: "/products" },
        { key: "shell.navCompany", path: "/empresa" },
        { key: "shell.navInbox", path: "/inbox" },
        { key: "shell.navInternal", path: "/inbox/internal" },
        { key: "shell.navHome", path: "/inicio" },
    ];
    for (const item of cases) {
        const link = shell.navLink(item.key);
        await expect(link).toBeVisible({ timeout: 15_000 });
        await link.click();
        await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(item.path);
        await expect(link).toHaveAttribute("aria-current", "page", { timeout: 15_000 });
    }
});

test("[SHELL-02] rail collapse and expand persist across reload", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    await prefs(page.context(), { mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id, "inicio");
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(
            async () =>
                (await shell.railToggleButton(true).count()) +
                (await shell.railToggleButton(false).count()),
            { timeout: 15_000 },
        )
        .toBe(1);
    if ((await shell.railToggleButton(false).count()) === 1) {
        await shell.railToggleButton(false).click();
        await expect
            .poll(() => storageValue(page, "poph-console.rail"), { timeout: 15_000 })
            .toBe("expanded");
    }
    await expect(shell.railToggleButton(true)).toBeVisible({ timeout: 15_000 });
    await shell.railToggleButton(true).click();
    await expect
        .poll(() => storageValue(page, "poph-console.rail"), { timeout: 15_000 })
        .toBe("collapsed");
    await expect(shell.railToggleButton(false)).toBeVisible({ timeout: 15_000 });
    await expect(shell.railToggleButton(true)).toBeHidden({ timeout: 15_000 });
    await page.reload();
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect(shell.railToggleButton(false)).toBeVisible({ timeout: 15_000 });
    await shell.railToggleButton(false).click();
    await expect
        .poll(() => storageValue(page, "poph-console.rail"), { timeout: 15_000 })
        .toBe("expanded");
    await expect(shell.railToggleButton(true)).toBeVisible({ timeout: 15_000 });
});

test("[SHELL-03] theme switches to light and persists", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id, "inicio");
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe("dark");
    await shell.openAccountMenu();
    const item = shell.menuItem(t("shell.accountThemeSwitch", { theme: t("shell.themeLight") }));
    await expect(item).toBeVisible({ timeout: 15_000 });
    await item.click();
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe("light");
    await expect
        .poll(() => page.evaluate(() => document.documentElement.style.colorScheme), {
            timeout: 15_000,
        })
        .toBe("light");
    await expect
        .poll(() => storageValue(page, "poph-console.theme"), { timeout: 15_000 })
        .toBe("light");
});

test("[SHELL-03] language switches en-US to pt-BR and back", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id, "inicio");
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect(shell.navLink("shell.navHome")).toBeVisible({ timeout: 15_000 });
    await shell.openAccountMenu();
    const toPt = shell.menuItem(
        t("shell.accountLanguageSwitch", { language: t("common.languagePortuguese") }),
    );
    await expect(toPt).toBeVisible({ timeout: 15_000 });
    await toPt.click();
    await expect
        .poll(() => page.evaluate(() => document.documentElement.lang), { timeout: 15_000 })
        .toBe("pt-BR");
    await expect
        .poll(() => storageValue(page, "poph-console.locale"), { timeout: 15_000 })
        .toBe("pt-BR");
    await expect(page.getByRole("link", { name: tPt("shell.navHome"), exact: true })).toBeVisible({
        timeout: 15_000,
    });
    await expect
        .poll(async () => page.getByRole("link", { name: t("shell.navHome"), exact: true }).count(), {
            timeout: 15_000,
        })
        .toBe(0);
    await page
        .getByRole("button", { name: new RegExp(escapeRegExp(tPt("shell.accountMenuLabel"))) })
        .click();
    const toEn = page
        .getByRole("menu", { name: tPt("shell.accountMenuLabel") })
        .getByRole("menuitem", {
            name: tPt("shell.accountLanguageSwitch", { language: tPt("common.languageEnglish") }),
        });
    await expect(toEn).toBeVisible({ timeout: 15_000 });
    await toEn.click();
    await expect
        .poll(() => page.evaluate(() => document.documentElement.lang), { timeout: 15_000 })
        .toBe("en-US");
    await expect
        .poll(() => storageValue(page, "poph-console.locale"), { timeout: 15_000 })
        .toBe("en-US");
    await expect(shell.navLink("shell.navHome")).toBeVisible({ timeout: 15_000 });
});

test("[SHELL-03] advanced mode reveals diagnostics, channels index and advanced tab", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    const agent = await seedAgent(org);
    await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: `e2e-shell-${uniquePart()}` },
    });
    await prefs(page.context(), { rail: "expanded", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    const agentPage = new AgentPage(page, harness.baseUrl);
    await agentPage.goto(org.id, agent.id, "speech");
    await expect(page.getByLabel(t("agentSpeech.nameLabel"))).toBeVisible({ timeout: 30_000 });
    await expect
        .poll(async () => shell.navLink("shell.navDiagnostics").count(), { timeout: 15_000 })
        .toBe(0);
    await expect.poll(async () => agentPage.tabLink("advanced").count(), { timeout: 15_000 }).toBe(0);
    await shell.openAccountMenu();
    const turnOn = shell.menuItem(t("shell.accountModeOff"));
    await expect(turnOn).toBeVisible({ timeout: 15_000 });
    await turnOn.click();
    await expect
        .poll(() => storageValue(page, "poph-console.mode"), { timeout: 15_000 })
        .toBe("advanced");
    const diagnostics = shell.navLink("shell.navDiagnostics");
    await expect(diagnostics).toBeVisible({ timeout: 15_000 });
    await diagnostics.click();
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/diagnostico");
    await expect(page.getByRole("heading", { name: t("diagnostics.pageTitle") })).toBeVisible({
        timeout: 30_000,
    });
    await shell.gotoOrg(org.id, "channels");
    await expect(
        page.getByRole("button", { name: t("channels.columnIntegration"), exact: true }),
    ).toBeVisible({ timeout: 30_000 });
    await agentPage.goto(org.id, agent.id, "speech");
    await expect(agentPage.tabLink("advanced")).toBeVisible({ timeout: 30_000 });
    await agentPage.openTab("advanced");
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/avancado");
    await expect(page.getByText(t("agentAdvancedTab.bannerTitle"), { exact: true })).toBeVisible({
        timeout: 30_000,
    });
    await shell.gotoOrg(org.id, "inicio");
    await shell.openAccountMenu();
    const turnOff = shell.menuItem(t("shell.accountModeOn"));
    await expect(turnOff).toBeVisible({ timeout: 15_000 });
    await turnOff.click();
    await expect
        .poll(() => storageValue(page, "poph-console.mode"), { timeout: 15_000 })
        .toBe("essential");
    await expect
        .poll(async () => shell.navLink("shell.navDiagnostics").count(), { timeout: 15_000 })
        .toBe(0);
});

test("[SHELL-04] global token switches organization from the rail @smoke", async ({
    page,
    harness,
    org,
    api,
    tokenLogin,
    prefs,
}) => {
    const suffix = uniquePart();
    const created = await createOrg(api, harness.globalToken, {
        name: `Shell Org B ${suffix}`,
        slug: `e2e-shell-${suffix}-b`,
        externalTenantId: `e2e-shell-${suffix}-b`,
    });
    const otherName = created.name ?? `Shell Org B ${suffix}`;
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id, "inicio");
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    const switcher = shell.orgSwitcherButton(org.name);
    await expect(switcher).toBeVisible({ timeout: 15_000 });
    await switcher.click();
    const item = page
        .getByRole("menu", { name: t("navigation.organizationSwitcher", { name: org.name }) })
        .getByRole("menuitem", { name: otherName });
    await expect(item).toBeVisible({ timeout: 15_000 });
    await item.click();
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${created.id}/inicio`);
    await expect(shell.orgSwitcherButton(otherName)).toBeVisible({ timeout: 15_000 });
});

test("[SHELL-04] human session switches organization through switch-org @human", async ({
    browser,
    harness,
    org,
    api,
    identity,
    prefs,
}) => {
    const suffix = uniquePart();
    const created = await createOrg(api, harness.globalToken, {
        name: `Shell Human B ${suffix}`,
        slug: `e2e-shell-human-${suffix}`,
        externalTenantId: `e2e-shell-human-${suffix}`,
    });
    const second: SecondOrg = {
        id: created.id,
        name: created.name ?? `Shell Human B ${suffix}`,
        tenant: created.external_tenant_id ?? `e2e-shell-human-${suffix}`,
    };
    const { context, page, state } = await loginHumanTwoOrgs(
        browser,
        identity,
        api,
        prefs,
        org,
        second,
    );
    try {
        const shell = new ShellPage(page, harness.baseUrl);
        await shell.gotoOrg(org.id);
        await expect(shell.accountButtonFor("E2E Switcher")).toBeVisible({ timeout: 30_000 });
        const switcher = shell.orgSwitcherButton(org.name);
        await expect(switcher).toBeVisible({ timeout: 15_000 });
        await switcher.click();
        const item = page
            .getByRole("menu", {
                name: t("navigation.organizationSwitcher", { name: org.name }),
            })
            .getByRole("menuitem", { name: second.name });
        await expect(item).toBeVisible({ timeout: 15_000 });
        await item.click();
        await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${second.id}/inicio`);
        await expect.poll(() => state.switchRequests.join(","), { timeout: 15_000 }).toBe(second.tenant);
        await expect(shell.orgSwitcherButton(second.name)).toBeVisible({ timeout: 15_000 });
        await expect
            .poll(() => page.evaluate(() => window.sessionStorage.getItem("poph-console.activeTenant")), {
                timeout: 15_000,
            })
            .toBe(second.tenant);
    } finally {
        await context.close().catch(() => undefined);
    }
});

test("[SHELL-05] unsaved edits guard navigation with cancel, discard and save-and-leave", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    const agent = await seedAgent(org);
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    const agentPage = new AgentPage(page, harness.baseUrl);
    const nameField = page.getByLabel(t("agentSpeech.nameLabel"));
    const saveButton = page.getByRole("button", { name: t("agentHeader.saveSubmit") });
    const guardTitle = page.getByRole("heading", { name: t("shell.unsavedTitle"), exact: true });
    const homeLink = shell.navLink("shell.navHome");
    await agentPage.goto(org.id, agent.id, "speech");
    await expect(nameField).toBeVisible({ timeout: 30_000 });
    await nameField.fill(`Shell Guard ${uniquePart()}`);
    await expect(saveButton).toBeEnabled({ timeout: 15_000 });
    await homeLink.click();
    await expect(guardTitle).toBeVisible({ timeout: 15_000 });
    await expect(page.getByText(t("shell.unsavedBody"))).toBeVisible({ timeout: 15_000 });
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/instructions");
    await page.getByRole("button", { name: t("common.cancel") }).click();
    await expect(guardTitle).toBeHidden({ timeout: 15_000 });
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/instructions");
    await homeLink.click();
    await expect(guardTitle).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: t("shell.unsavedDiscard") }).click();
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/inicio");
    await expect(guardTitle).toBeHidden({ timeout: 15_000 });
    await agentPage.goto(org.id, agent.id, "speech");
    await expect(nameField).toBeVisible({ timeout: 30_000 });
    const savedName = `Shell Guard Saved ${uniquePart()}`;
    await nameField.fill(savedName);
    await expect(saveButton).toBeEnabled({ timeout: 15_000 });
    await homeLink.click();
    await expect(guardTitle).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: t("shell.unsavedSaveAndLeave") }).click();
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/inicio");
    await agentPage.goto(org.id, agent.id, "speech");
    await expect(nameField).toBeVisible({ timeout: 30_000 });
    await expect(nameField).toHaveValue(savedName, { timeout: 15_000 });
});

test("[SHELL-07] help renders at the ajuda route and links to company data", async ({
    page,
    harness,
    org,
    tokenLogin,
    prefs,
}) => {
    await prefs(page.context(), { rail: "expanded", mode: "essential", theme: "dark", locale: "en-US" });
    await tokenLogin(page, harness.globalToken);
    await page.goto(`${harness.baseUrl}/orgs/${encodeURIComponent(org.id)}/ajuda`);
    await expect(page.getByRole("heading", { name: t("shell.navHelp") })).toBeVisible({
        timeout: 30_000,
    });
    await expect(page.getByText(t("helpCenter.introBody"))).toBeVisible({ timeout: 15_000 });
    await expect(page.getByRole("heading", { name: t("helpCenter.topicsTitle") })).toBeVisible({
        timeout: 15_000,
    });
    await expect(
        page.getByRole("heading", { name: t("helpCenter.glossaryCompanyTerm"), exact: true }),
    ).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: t("company.tabData") }).click();
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${org.id}/empresa/dados`);
});
