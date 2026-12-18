import { randomUUID } from "node:crypto";
import type { Locator, Page, TestInfo } from "@playwright/test";
import { expect, test, type E2eFixtures, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    addSnippet,
    createAgent,
    createCategory,
    createDepartment,
    createIntegration,
    createKnowledgeGroup,
    createOrgToken,
    createProduct,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { AgentPage, type AgentTabId } from "../pages/agent";
import { ConversationFlowPage, InboxFlowPage, TestTabFlowPage } from "../pages/inbox-flow";
import { InternalChatPage } from "../pages/internal-chat";
import { ShellPage } from "../pages/shell";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface PageErrors {
    consoleErrors: string[];
    pageErrors: string[];
}

function watchErrors(page: Page): PageErrors {
    const errors: PageErrors = { consoleErrors: [], pageErrors: [] };
    page.on("console", (message) => {
        if (message.type() !== "error") {
            return;
        }
        const text = message.text();
        const url = message.location().url;
        if (url.includes("/manifests/") && text.includes("status of 404")) {
            return;
        }
        errors.consoleErrors.push(`${text} @ ${url}`);
    });
    page.on("pageerror", (error) => {
        errors.pageErrors.push(error.message);
    });
    return errors;
}

function expectedTheme(projectName: string): "dark" | "light" {
    return projectName.includes("dark") ? "dark" : "light";
}

function isMobileProject(projectName: string): boolean {
    return projectName.startsWith("mobile");
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
    await expect
        .poll(() => page.evaluate(() => document.documentElement.style.colorScheme), {
            timeout: 15_000,
        })
        .toBe(theme);
}

async function expectNoHorizontalOverflow(page: Page, screen: string): Promise<void> {
    await expect
        .poll(
            () =>
                page.evaluate(
                    () => document.documentElement.scrollWidth <= window.innerWidth,
                ),
            { timeout: 15_000, message: `horizontal overflow on ${screen}` },
        )
        .toBe(true);
}

async function expectClean(errors: PageErrors, screen: string): Promise<void> {
    expect(errors.pageErrors, `pageerror on ${screen}`).toEqual([]);
    expect(errors.consoleErrors, `console.error on ${screen}`).toEqual([]);
}

async function attachScreenshot(page: Page, testInfo: TestInfo, screen: string): Promise<void> {
    const body = await page.screenshot();
    await testInfo.attach(`${testInfo.project.name}/${screen}.png`, {
        body,
        contentType: "image/png",
    });
}

async function sweepScreen(
    page: Page,
    testInfo: TestInfo,
    errors: PageErrors,
    screen: string,
    ready: Locator,
): Promise<void> {
    await expect(ready).toBeVisible({ timeout: 30_000 });
    await expectTheme(page, expectedTheme(testInfo.project.name));
    await expectNoHorizontalOverflow(page, screen);
    await expectClean(errors, screen);
    await attachScreenshot(page, testInfo, screen);
}

interface SeededCompleteOrg {
    departmentId: string;
    departmentName: string;
    agent: JsonRecord;
    agentName: string;
    categoryName: string;
    productName: string;
    groupName: string;
}

const ENABLED_TOOLS = ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"];

function enabledToolsBody(agentName: string): Record<string, unknown> {
    return {
        structured: {
            identity: { name: agentName, role: "", company: "", company_description: "" },
            principles: [],
            scope: { does: "", does_not: "", handoff: { department_id: "", reasons: [] } },
            flow_steps: [],
            tone: {
                language: "en",
                style: "professional",
                emoji_policy: "moderate",
                format: "simple_lists",
                extra_restrictions: "",
            },
            tools: ENABLED_TOOLS.map((name) => ({ name, enabled: true, when_to_use: "" })),
            extra_instructions: "",
        },
    };
}

async function seedCompleteOrg(org: E2eOrg): Promise<SeededCompleteOrg> {
    const suffix = uniquePart();
    const departmentName = `Matrix Dept ${suffix}`;
    const department = await createDepartment(org.api, org.token, org.id, {
        name: departmentName,
    });
    const agentName = `Matrix Agent ${suffix}`;
    const agent = await createAgent(org.api, org.token, org.id, {
        name: agentName,
        slug: `e2e-matrix-${suffix}`,
        departmentId: department.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        enabledToolsBody(agentName),
    );
    const categoryName = `Matrix Category ${suffix}`;
    const category = await createCategory(org.api, org.token, org.id, {
        name: categoryName,
        description: `Matrix category ${suffix}`,
    });
    const productName = `Matrix Product ${suffix}`;
    await createProduct(org.api, org.token, org.id, {
        name: productName,
        categoryId: category.id,
        description: `Matrix product ${suffix}`,
        priceCents: 4250,
    });
    const groupName = `Matrix Group ${suffix}`;
    const group = await createKnowledgeGroup(org.api, org.token, org.id, { name: groupName });
    await addSnippet(org.api, org.token, org.id, group.id, {
        title: `Matrix snippet ${suffix}`,
        content: `Matrix answer ${suffix} is available at nine in the morning.`,
    });
    await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: `e2e-matrix-${suffix}` },
    });
    return {
        departmentId: department.id,
        departmentName,
        agent,
        agentName,
        categoryName,
        productName,
        groupName,
    };
}

interface SeededConversation {
    agentName: string;
    operatorSub: string;
    operatorName: string;
    marker: string;
}

async function seedConversation(
    page: Page,
    baseUrl: string,
    org: E2eOrg,
    tokenLogin: (page: Page, token: string) => Promise<void>,
): Promise<SeededConversation> {
    const suffix = uniquePart();
    const operatorSub = `usr_mtx_${suffix}`;
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Matrix Flow ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [`user:${operatorSub}`]);
    const handoffDepartment = await createDepartment(org.api, org.token, org.id, {
        name: `Matrix Flow People ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, handoffDepartment.id, [
        `user:${operatorSub}`,
    ]);
    const agentName = `Matrix Flow Agent ${suffix}`;
    const agent = await createAgent(org.api, org.token, org.id, {
        name: agentName,
        slug: `e2e-matrix-flow-${suffix}`,
        departmentId: department.id,
        handoffDepartmentId: handoffDepartment.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        enabledToolsBody(agentName),
    );
    const created = await createOrgToken(org.api, org.token, org.id, { label: `mtx-${suffix}` });
    await tokenLogin(page, created.value);
    const testTab = new TestTabFlowPage(page, baseUrl);
    await testTab.goto(org.id, agent.id);
    const createdPromise = page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().includes("/test-chat") &&
            response.status() === 201,
        { timeout: 30_000 },
    );
    await testTab.newConversation();
    await (await createdPromise).json();
    const marker = `matrix sweep ${suffix}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);
    return {
        agentName,
        operatorSub,
        operatorName: `Matrix Operator ${suffix}`,
        marker,
    };
}

async function openOperatorPage(
    loginAs: E2eFixtures["loginAs"],
    prefs: E2eFixtures["prefs"],
    seeded: SeededConversation,
    testInfo: TestInfo,
): Promise<Page> {
    const context = await loginAs("operator", {
        sub: seeded.operatorSub,
        name: seeded.operatorName,
    });
    await prefs(context, {
        rail: "expanded",
        mode: "essential",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    const page = await context.newPage();
    await page.setViewportSize(
        isMobileProject(testInfo.project.name) ? { width: 390, height: 844 } : { width: 1440, height: 900 },
    );
    return page;
}

test("[SHELL-06] main screens sweep without overflow, errors or theme drift @matrix", async (
    { page, harness, org, tokenLogin, prefs },
    testInfo,
) => {
    const seeded = await seedCompleteOrg(org);
    await prefs(page.context(), {
        rail: "expanded",
        mode: "advanced",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    await tokenLogin(page, org.token);
    const errors = watchErrors(page);
    const shell = new ShellPage(page, harness.baseUrl);

    await shell.gotoOrg(org.id, "inicio");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "home",
        page.getByRole("heading", { name: t("home.pageTitle") }),
    );

    await shell.gotoOrg(org.id, "agents");
    await sweepScreen(page, testInfo, errors, "assistants", page.getByText(seeded.agentName).first());

    await shell.gotoOrg(org.id, "knowledge");
    await sweepScreen(page, testInfo, errors, "knowledge", page.getByText(seeded.groupName).first());

    await shell.gotoOrg(org.id, "products");
    await sweepScreen(page, testInfo, errors, "catalog-products", page.getByText(seeded.productName).first());

    await shell.gotoOrg(org.id, "products/categories");
    await sweepScreen(page, testInfo, errors, "catalog-categories", page.getByText(seeded.categoryName).first());

    await shell.gotoOrg(org.id, "departamentos");
    await sweepScreen(page, testInfo, errors, "departments", page.getByText(seeded.departmentName).first());

    await shell.gotoOrg(org.id, "channels");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "channels",
        page.getByRole("button", { name: t("channels.columnIntegration"), exact: true }),
    );

    await shell.gotoOrg(org.id, "empresa/dados");
    await sweepScreen(page, testInfo, errors, "company-data", page.getByLabel(t("company.name")));

    await shell.gotoOrg(org.id, "empresa/ia");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "company-ai",
        page.getByText(t("company.aiModelsInUse")),
    );

    await shell.gotoOrg(org.id, "empresa/acesso");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "company-access",
        page.getByText(t("company.accessBody")),
    );

    await shell.gotoOrg(org.id, "empresa/backup");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "company-backup",
        page.getByRole("heading", { name: t("orgs.backupExportHeading") }),
    );

    await shell.gotoOrg(org.id, "ajuda");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "help",
        page.getByRole("heading", { name: t("helpCenter.topicsTitle") }),
    );

    await shell.gotoOrg(org.id, "diagnostico");
    await sweepScreen(
        page,
        testInfo,
        errors,
        "diagnostics",
        page.getByRole("heading", { name: t("diagnostics.pageTitle") }),
    );
});

test("[SHELL-06] assistant tabs sweep without overflow, errors or theme drift @matrix", async (
    { page, harness, org, tokenLogin, prefs },
    testInfo,
) => {
    const seeded = await seedCompleteOrg(org);
    await prefs(page.context(), {
        rail: "expanded",
        mode: "advanced",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    await tokenLogin(page, org.token);
    const errors = watchErrors(page);
    const agentPage = new AgentPage(page, harness.baseUrl);
    const cases: Array<{ tab: AgentTabId; screen: string; ready: () => Locator }> = [
        {
            tab: "speech",
            screen: "assistant-speech",
            ready: () => page.getByLabel(t("agentSpeech.nameLabel")),
        },
        {
            tab: "knowledge",
            screen: "assistant-knowledge",
            ready: () => page.getByText(t("agentKnowledgeTab.emptyDetailTitle")).first(),
        },
        {
            tab: "service",
            screen: "assistant-service",
            ready: () => page.getByRole("heading", { name: t("agentServiceTab.title") }),
        },
        {
            tab: "files",
            screen: "assistant-files",
            ready: () => page.getByText(t("agentFilesTab.emptyTitle")),
        },
        {
            tab: "test",
            screen: "assistant-test",
            ready: () => new TestTabFlowPage(page, harness.baseUrl).conversationList(),
        },
        {
            tab: "advanced",
            screen: "assistant-advanced",
            ready: () => page.getByText(t("agentAdvancedTab.bannerTitle"), { exact: true }),
        },
    ];
    for (const item of cases) {
        await agentPage.goto(org.id, seeded.agent.id, item.tab);
        await sweepScreen(page, testInfo, errors, item.screen, item.ready());
        await expect(agentPage.tabLink(item.tab)).toHaveAttribute("aria-selected", "true", {
            timeout: 15_000,
        });
    }
});

test("[SHELL-06] conversations list, open conversation and right panel sweep @matrix", async (
    { page, harness, org, loginAs, tokenLogin, prefs },
    testInfo,
) => {
    const seeded = await seedConversation(page, harness.baseUrl, org, tokenLogin);
    const operatorPage = await openOperatorPage(loginAs, prefs, seeded, testInfo);
    const errors = watchErrors(operatorPage);
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);

    await inbox.goto(org.id);
    await sweepScreen(operatorPage, testInfo, errors, "inbox-list", inbox.listRegion());
    await inbox.openByPreview(`Stub reply: ${seeded.marker}`);
    await sweepScreen(operatorPage, testInfo, errors, "conversation-open", conversation.historyRegion());
    if (isMobileProject(testInfo.project.name)) {
        const panelVisible = await conversation
            .rightPanelRegion()
            .isVisible()
            .catch(() => false);
        if (!panelVisible) {
            await operatorPage
                .getByRole("button", { name: t("conversation.moreActions") })
                .click();
            await operatorPage
                .getByRole("menuitem", { name: t("conversation.toggleRightPanel") })
                .click();
        }
    }
    await sweepScreen(
        operatorPage,
        testInfo,
        errors,
        "conversation-panel",
        conversation.rightPanelRegion(),
    );
    await expect(conversation.panelHeading("conversation.sectionControl")).toBeVisible({
        timeout: 15_000,
    });
    await expect(conversation.panelHeading("conversation.sectionContact")).toBeVisible({
        timeout: 15_000,
    });
    await expectClean(errors, "conversation-panel");
});

test("[SHELL-06] internal chats list sweep without overflow, errors or theme drift @matrix", async (
    { page, harness, org, tokenLogin, prefs },
    testInfo,
) => {
    await prefs(page.context(), {
        rail: "expanded",
        mode: "essential",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    await tokenLogin(page, org.token);
    const errors = watchErrors(page);
    const internal = new InternalChatPage(page, harness.baseUrl);
    await internal.gotoList(org.id);
    await sweepScreen(page, testInfo, errors, "internal-chats", internal.searchInput());
});

test("[SHELL-06] mobile inbox flow at 390 stays operable @matrix", async (
    { page, harness, org, loginAs, tokenLogin, prefs },
    testInfo,
) => {
    const seeded = await seedConversation(page, harness.baseUrl, org, tokenLogin);
    const operatorPage = await openOperatorPage(loginAs, prefs, seeded, testInfo);
    const errors = watchErrors(operatorPage);
    const mobile = isMobileProject(testInfo.project.name);
    const inbox = new InboxFlowPage(operatorPage, harness.baseUrl);
    const conversation = new ConversationFlowPage(operatorPage, harness.baseUrl);
    const shell = new ShellPage(operatorPage, harness.baseUrl);

    await inbox.goto(org.id);
    await sweepScreen(operatorPage, testInfo, errors, "mobile-inbox-list", inbox.listRegion());

    if (mobile) {
        await expect(
            operatorPage.getByRole("button", { name: t("inbox.openNavigation") }),
        ).toBeVisible({ timeout: 15_000 });
        await attachScreenshot(operatorPage, testInfo, "mobile-inbox-bar");
    }

    await inbox.openByPreview(`Stub reply: ${seeded.marker}`);
    await sweepScreen(
        operatorPage,
        testInfo,
        errors,
        "mobile-conversation-open",
        conversation.historyRegion(),
    );

    if (mobile) {
        await operatorPage
            .getByRole("link", { name: t("conversation.backToInbox") })
            .click();
    } else {
        await shell.navLink("shell.navInbox").click();
    }
    await expect.poll(() => operatorPage.url(), { timeout: 15_000 }).toContain("/inbox");
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await expectNoHorizontalOverflow(operatorPage, "mobile-inbox-back");
    await expectClean(errors, "mobile-inbox-back");

    if (mobile) {
        await operatorPage
            .getByRole("button", { name: t("inbox.openNavigation") })
            .click();
        await expect(
            operatorPage.getByRole("menuitem", { name: t("shell.navHome") }).first(),
        ).toBeVisible({ timeout: 15_000 });
        await operatorPage
            .getByRole("menuitem", { name: t("shell.navHome") })
            .first()
            .click();
    } else {
        await shell.navLink("shell.navHome").click();
    }
    await expect
        .poll(() => operatorPage.url(), { timeout: 15_000 })
        .toContain("/inicio");
    await expect(
        operatorPage.getByRole("heading", { name: t("home.pageTitle") }),
    ).toBeVisible({ timeout: 30_000 });
    await expectNoHorizontalOverflow(operatorPage, "mobile-inbox-drawer-home");
    await expectClean(errors, "mobile-inbox-drawer-home");

    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    await operatorPage.getByRole("button", { name: t("inbox.filters") }).click();
    if (mobile) {
        const drawerTitle = operatorPage.getByRole("heading", { name: t("inbox.filtersTitle") });
        await expect(drawerTitle).toBeVisible({ timeout: 15_000 });
        await sweepScreen(operatorPage, testInfo, errors, "mobile-inbox-filters", drawerTitle);
        await operatorPage.getByRole("button", { name: t("inbox.applyFilters") }).click();
        await expect(drawerTitle).toBeHidden({ timeout: 15_000 });
    } else {
        const panel = operatorPage.getByRole("dialog", { name: t("inbox.filters") });
        await expect(panel).toBeVisible({ timeout: 15_000 });
        await expect(panel.getByLabel(t("inbox.filterChannel"))).toBeVisible({ timeout: 15_000 });
        await operatorPage.keyboard.press("Escape");
        await expect(panel).toBeHidden({ timeout: 15_000 });
    }
    await expectClean(errors, "mobile-inbox-filters");
});
