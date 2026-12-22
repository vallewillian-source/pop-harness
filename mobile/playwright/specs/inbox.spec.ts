import type { BrowserContext, Page, TestInfo } from "@playwright/test";
import { expect, test, uniquePart } from "../fixtures/app";
import type { AuthStubSeed } from "../fixtures/auth-routes";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import { setDepartmentMembers } from "../../../console/playwright/harness/seed";
import {
    createReactivityWorld,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;
const LIVE_TIMEOUT = 30_000;

type WorldFixtures = {
    harness: { baseUrl: string; globalToken: string };
    api: Parameters<typeof createReactivityWorld>[0]["api"];
    identity: { mint: Parameters<typeof createReactivityWorld>[0]["mint"] };
};

type InstallAuth = (context: BrowserContext, seed: AuthStubSeed) => Promise<unknown>;

async function makeWorld(fixtures: WorldFixtures): Promise<ReactivityWorld> {
    const run = readRunJson(e2eOutDir());
    if (run.bridgeUrl === undefined || run.sink === undefined) {
        throw new Error("the e2e run record has no bridge or evolution sink");
    }
    return createReactivityWorld({
        baseUrl: fixtures.harness.baseUrl,
        globalToken: fixtures.harness.globalToken,
        api: fixtures.api,
        mint: (user, extra) => fixtures.identity.mint(user, extra),
        bridgeUrl: run.bridgeUrl,
        sinkUrl: run.sink.url,
    });
}

async function signInOperator(
    page: Page,
    installAuth: InstallAuth,
    world: ReactivityWorld,
): Promise<void> {
    const operator = world.actors.b;
    await installAuth(page.context(), {
        sub: operator.sub,
        name: operator.name,
        email: operator.email,
        organizations: [
            {
                org_id: world.orgs.x.tenant,
                name: world.orgs.x.name,
                roles: ["operator"],
            },
        ],
    });
}

async function conversationFor(
    world: ReactivityWorld,
    contact: Parameters<ReactivityWorld["findConversation"]>[0],
    line: Parameters<ReactivityWorld["inbound"]>[0] = "w2",
): Promise<string> {
    let found: { id: string } | null = null;
    await expect
        .poll(
            async () => {
                found = await world.findConversation(contact, { line });
                return found?.id ?? "";
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    if (found === null) throw new Error("conversation was not created");
    return (found as { id: string }).id;
}

async function seedConversation(
    world: ReactivityWorld,
    line: Parameters<ReactivityWorld["inbound"]>[0],
    contact: Parameters<ReactivityWorld["inbound"]>[1],
    text: string,
): Promise<string> {
    await world.inbound(line, contact, { text });
    return conversationFor(world, contact, line);
}

async function waitAssigned(
    world: ReactivityWorld,
    conversationId: string,
    actorId: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversationId);
                return detail.assignee_id ?? "";
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(actorId);
}

async function waitClosed(world: ReactivityWorld, conversationId: string): Promise<void> {
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversationId);
                return detail.status;
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe("closed");
}

async function waitTransferred(
    world: ReactivityWorld,
    conversationId: string,
    departmentId: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const detail = await world.actions.conversation("b", conversationId);
                return detail.target_department_id ?? "";
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(departmentId);
}

async function waitForReply(
    world: ReactivityWorld,
    conversationId: string,
    marker: string,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const messages = await world.actions.messages("m", conversationId);
                return messages.map((message) => message.text ?? "").join("\n");
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toContain(`Stub reply: ${marker}`);
}


async function prepareProject(page: Page, testInfo: TestInfo): Promise<void> {
    if (testInfo.project.name !== "mobile-light") return;
    await page.addInitScript(() => {
        try {
            window.localStorage.setItem("poph-console.theme", "light");
        } catch {
            return;
        }
    });
}

async function openInbox(page: Page, openMobile: (path?: string) => Promise<void>): Promise<void> {
    await openMobile("/");
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

async function rowIds(page: Page): Promise<string[]> {
    return page
        .locator('[data-testid^="conversation-row-"]')
        .evaluateAll((elements) =>
            elements
                .map((element) =>
                    (element.getAttribute("data-testid") ?? "").replace(
                        /^conversation-row-/,
                        "",
                    ),
                )
                .filter((id) => id !== ""),
        );
}

async function expectRows(page: Page, expected: readonly string[]): Promise<void> {
    const normalized = [...expected].sort().join(",");
    await expect
        .poll(async () => (await rowIds(page)).sort().join(","), { timeout: LOAD_TIMEOUT })
        .toBe(normalized);
}

async function apiConversationIds(
    world: ReactivityWorld,
    query: Parameters<ReactivityWorld["actions"]["conversations"]>[1],
    actor: Parameters<ReactivityWorld["actions"]["conversations"]>[0] = "b",
): Promise<string[]> {
    const page = await world.actions.conversations(actor, query);
    return page.items.map((item) => item.id);
}

async function searchParam(page: Page, name: string): Promise<string | null> {
    return new URL(page.url()).searchParams.get(name);
}

async function waitLiveStatus(page: Page): Promise<void> {
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: LIVE_TIMEOUT,
    });
}

test("[INB-01] scope tabs match the Console list for the same seed and keep the scope parameter", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const org = world.orgs.x;
    const suffix = world.suffix;
    await signInOperator(page, installAuth, world);

    const queueContact = world.addContact(`Queue Contact ${uniquePart()}`);
    const queueMarker = `inb01 queue ${suffix}`;
    const queueId = await seedConversation(world, "w2", queueContact, queueMarker);

    const mineContact = world.addContact(`Mine Contact ${uniquePart()}`);
    const mineMarker = `inb01 mine ${suffix}`;
    const mineId = await seedConversation(world, "w2", mineContact, mineMarker);
    await world.actions.assume("b", mineId);
    await waitAssigned(world, mineId, world.actors.b.actorId);

    const aiContact = world.addContact(`AI Contact ${uniquePart()}`);
    const aiMarker = `inb01 ai ${suffix}`;
    const aiId = await seedConversation(world, "w1", aiContact, aiMarker);
    await waitForReply(world, aiId, aiMarker);

    const closedContact = world.addContact(`Closed Contact ${uniquePart()}`);
    const closedId = await seedConversation(world, "w2", closedContact, `inb01 closed ${suffix}`);
    await world.actions.assume("b", closedId);
    await waitAssigned(world, closedId, world.actors.b.actorId);
    await world.actions.close("b", closedId);
    await waitClosed(world, closedId);

    await openInbox(page, openMobile);
    await waitLiveStatus(page);
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`));
    await expect(page.getByTestId("inbox-title")).toHaveText(t("inbox.pageTitle"));
    await expect(page.getByTestId("inbox-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("connection-bar")).toHaveCount(0);
    await expect(page.getByTestId("inbox-search-input")).toHaveAttribute(
        "aria-label",
        t("inbox.searchLabel"),
    );
    await expect(page.getByText(t("inbox.searchLabel"), { exact: true })).toHaveCount(0);
    const titleBox = await page.getByTestId("inbox-title").boundingBox();
    const searchBox = await page.getByTestId("inbox-search").boundingBox();
    const departmentBox = await page.getByTestId("inbox-department-button").boundingBox();
    const filterBox = await page.getByTestId("inbox-filter-button").boundingBox();
    const scopeTabsBox = await page.getByTestId("inbox-scope-tabs").boundingBox();
    if (
        titleBox === null ||
        searchBox === null ||
        departmentBox === null ||
        filterBox === null ||
        scopeTabsBox === null
    ) {
        throw new Error("inbox header controls are not laid out");
    }
    expect(searchBox.y).toBeGreaterThan(titleBox.y);
    expect(departmentBox.y).toBeGreaterThan(searchBox.y);
    expect(filterBox.y).toBeGreaterThan(searchBox.y);
    expect(scopeTabsBox.y).toBeGreaterThan(departmentBox.y);
    expect(searchBox.height).toBe(44);

    const tabs = await page
        .getByTestId("inbox-scope-tabs")
        .locator('[role="tab"]')
        .evaluateAll((elements) =>
            elements.map((element) => element.getAttribute("aria-label") ?? ""),
        );
    expect(tabs).toEqual([
        t("inbox.presetQueueShort"),
        t("inbox.scopeMine"),
        t("inbox.presetAllShort"),
        t("inbox.presetAiShort"),
        t("inbox.presetClosedShort"),
    ]);

    await expect(page.getByTestId("inbox-group-queue")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-group-mine")).toBeVisible();
    await expect(page.getByTestId("inbox-group-active")).toBeVisible();
    await expect(page.getByTestId("inbox-closed-today")).toContainText(
        t("inbox.closedToday", { count: 1 }),
    );
    await expect(page.getByTestId(`conversation-row-${queueId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-row-${mineId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-row-${aiId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-row-${closedId}`)).toHaveCount(0);
    await expect(page.getByTestId("scope-tab-all-count")).toHaveText("4");
    await expect(page.getByTestId("scope-tab-queue-count")).toHaveText("1");
    await expect(page.getByTestId("scope-tab-mine-count")).toHaveText("1");
    await expect(page.getByTestId("scope-tab-ai-count")).toHaveText("1");
    await expect(page.getByTestId("scope-tab-closed-count")).toHaveText("1");

    const allApi = await world.actions.conversations("b", {});
    await expectRows(
        page,
        allApi.items.filter((item) => item.status !== "closed").map((item) => item.id),
    );

    await page.getByTestId("scope-tab-queue").click();
    await expect.poll(() => searchParam(page, "scope")).toBe("queue");
    await expect(page.getByTestId("scope-tab-queue")).toHaveAttribute("aria-selected", "true");
    await expectRows(page, await apiConversationIds(world, { queue: true }));

    await page.getByTestId("scope-tab-mine").click();
    await expect.poll(() => searchParam(page, "scope")).toBe("mine");
    await expectRows(page, await apiConversationIds(world, { assignee: "me" }));

    await page.getByTestId("scope-tab-ai").click();
    await expect.poll(() => searchParam(page, "scope")).toBe("ai");
    await expectRows(page, await apiConversationIds(world, { status: "open", unassigned: true }));

    await page.getByTestId("scope-tab-closed").click();
    await expect.poll(() => searchParam(page, "scope")).toBe("closed");
    await expectRows(page, await apiConversationIds(world, { status: "closed" }));

    await page.getByTestId("scope-tab-ai").click();
    await expect.poll(() => searchParam(page, "scope")).toBe("ai");
    await page.reload();
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("scope-tab-ai")).toHaveAttribute("aria-selected", "true");
    await expectRows(page, await apiConversationIds(world, { status: "open", unassigned: true }));

    await page.getByTestId("scope-tab-all").click();
    await expect.poll(() => searchParam(page, "scope")).toBeNull();
    await expect(page.getByTestId("inbox-group-queue")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await waitLiveStatus(page);
    await page.screenshot({
        path: testInfo.outputPath(`inbox-list-${testInfo.project.name}.png`),
    });
});

test("[INB-02] department sheet shows seals and counters and switches the department filter", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const org = world.orgs.x;
    await setDepartmentMembers(api, harness.globalToken, org.id, world.departments.d2.id, [
        world.actors.c.actorId,
        world.actors.b.actorId,
    ]);
    await signInOperator(page, installAuth, world);

    const contactD1 = world.addContact(`Department One ${uniquePart()}`);
    const markerD1 = `inb02 d1 ${world.suffix}`;
    const convD1 = await seedConversation(world, "w2", contactD1, markerD1);

    const contactD2 = world.addContact(`Department Two ${uniquePart()}`);
    const markerD2 = `inb02 d2 ${world.suffix}`;
    const convD2 = await seedConversation(world, "w2", contactD2, markerD2);
    await world.actions.transfer("m", convD2, "d2");
    await waitTransferred(world, convD2, world.departments.d2.id);

    const countsResponse = await api.request<{
        departments: Array<{
            department_id: string;
            open: number;
            unread: number;
            waiting: number;
            activity: boolean;
        }>;
    }>(
        "GET",
        `/admin/v1/orgs/${encodeURIComponent(org.id)}/conversations/department-counts`,
        world.tokenFor("b"),
    );
    const expectedCounter = (departmentId: string): string => {
        const count = countsResponse.departments.find(
            (item) => item.department_id === departmentId,
        );
        if (count === undefined) return "";
        if (count.waiting > 0) return String(count.waiting);
        if (count.unread > 0) return String(count.unread);
        if (count.open > 0) return String(count.open);
        return "";
    };

    await openInbox(page, openMobile);
    await waitLiveStatus(page);
    await expectRows(page, [convD1, convD2]);

    await page.getByTestId("inbox-department-button").click();
    const sheet = page.getByTestId("inbox-department-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("department-option-all")).toContainText(
        t("inbox.allDepartments"),
    );
    await expect(page.getByTestId(`department-option-${world.departments.d1.id}`)).toContainText(
        world.departments.d1.name,
    );
    await expect(page.getByTestId(`department-option-${world.departments.d2.id}`)).toContainText(
        world.departments.d2.name,
    );
    await expect(page.getByTestId(`department-seal-${world.departments.d1.id}`)).toBeVisible();
    await expect(page.getByTestId(`department-seal-${world.departments.d2.id}`)).toBeVisible();
    const expectedD1 = expectedCounter(world.departments.d1.id);
    const expectedD2 = expectedCounter(world.departments.d2.id);
    if (expectedD1 !== "") {
        await expect(page.getByTestId(`department-count-${world.departments.d1.id}`)).toHaveText(
            expectedD1,
        );
    }
    if (expectedD2 !== "") {
        await expect(page.getByTestId(`department-count-${world.departments.d2.id}`)).toHaveText(
            expectedD2,
        );
    }
    await page.waitForTimeout(400);
    await page.screenshot({
        path: testInfo.outputPath(`inbox-department-sheet-${testInfo.project.name}.png`),
    });

    await page.getByTestId(`department-option-${world.departments.d1.id}`).click();
    await expect(sheet).toHaveCount(0);
    await expect.poll(() => searchParam(page, "department")).toBe(world.departments.d1.id);
    await expect(page.getByTestId("inbox-title")).toHaveText(world.departments.d1.name);
    await expect(page.getByTestId("inbox-department-button")).toContainText(
        world.departments.d1.name,
    );
    await expectRows(
        page,
        await apiConversationIds(world, { department: world.departments.d1.id }),
    );
    await expect(page.getByTestId(`conversation-row-${convD1}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-row-${convD2}`)).toHaveCount(0);

    await page.reload();
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-title")).toHaveText(world.departments.d1.name);
    await expect.poll(() => searchParam(page, "department")).toBe(world.departments.d1.id);
    await expectRows(
        page,
        await apiConversationIds(world, { department: world.departments.d1.id }),
    );

    await page.getByTestId("inbox-department-button").click();
    await page.getByTestId(`department-option-${world.departments.d2.id}`).click();
    await expect.poll(() => searchParam(page, "department")).toBe(world.departments.d2.id);
    await expect(page.getByTestId("inbox-title")).toHaveText(world.departments.d2.name);
    await expectRows(
        page,
        await apiConversationIds(world, { department: world.departments.d2.id }),
    );
    await expect(page.getByTestId(`conversation-row-${convD2}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-row-${convD1}`)).toHaveCount(0);

    await page.getByTestId("inbox-back-all-departments").click();
    await expect.poll(() => searchParam(page, "department")).toBeNull();
    await expect(page.getByTestId("inbox-title")).toHaveText(t("inbox.pageTitle"));
    await expectRows(page, [convD1, convD2]);
});

test("[INB-03] search and filters narrow the list and expose removable chips", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const suffix = world.suffix;
    await signInOperator(page, installAuth, world);

    const alphaContact = world.addContact(`Searchable Alpha ${suffix}`);
    const alphaMarker = `inb03 alpha ${suffix}`;
    const alphaId = await seedConversation(world, "w2", alphaContact, alphaMarker);

    const betaContact = world.addContact(`Searchable Beta ${suffix}`);
    const betaMarker = `inb03 beta ${suffix}`;
    const betaId = await seedConversation(world, "w2", betaContact, betaMarker);

    const gammaContact = world.addContact(`Gamma Queue ${suffix}`);
    const gammaMarker = `inb03 gamma ${suffix}`;
    const gammaId = await seedConversation(world, "w2", gammaContact, gammaMarker);
    const gammaLast = await world.actions.latestMessage("b", gammaId);
    await world.actions.read("b", gammaId, gammaLast?.id ?? null);

    await world.actions.assume("b", betaId);
    await waitAssigned(world, betaId, world.actors.b.actorId);
    await world.actions.close("b", betaId);
    await waitClosed(world, betaId);

    await expect
        .poll(
            async () => {
                const unread = await world.actions.conversations("b", { unread: true });
                return unread.items.map((item) => item.id).join(",");
            },
            { timeout: LIVE_TIMEOUT },
        )
        .not.toContain(gammaId);

    await openInbox(page, openMobile);
    await waitLiveStatus(page);
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-search-input").fill(`Searchable Alpha ${suffix}`);
    await expectRows(page, [alphaId]);
    await expect(page.getByTestId(`conversation-row-${gammaId}`)).toHaveCount(0);
    await expect(page.getByTestId(`conversation-row-${alphaId}`)).toContainText(alphaMarker);

    const missingQuery = `missing ${suffix}`;
    await page.getByTestId("inbox-search-input").fill(missingQuery);
    await expect(page.getByTestId("inbox-no-results")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-no-results")).toContainText(
        t("inbox.emptyFilteredSearch", { query: missingQuery }),
    );
    await page.getByTestId("inbox-no-results-action").click();
    await expect(page.getByTestId("inbox-search-input")).toHaveValue("");
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-filter-button").click();
    await expect(page.getByTestId("inbox-filter-sheet")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.waitForTimeout(400);
    await page.screenshot({
        path: testInfo.outputPath(`inbox-filter-sheet-${testInfo.project.name}.png`),
    });
    await page.getByTestId("filter-channel-site").click();
    await page.getByTestId("inbox-filter-apply").click();
    await expect(page.getByTestId("inbox-no-results")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-filter-chip-channel")).toContainText(
        t("inbox.filterChannel"),
    );
    await page.getByTestId("inbox-filter-chip-channel").click();
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-filter-button").click();
    await page.getByTestId("filter-status-closed").click();
    await page.getByTestId("inbox-filter-apply").click();
    await expectRows(page, [betaId]);
    await expect(page.getByTestId("inbox-filter-chip-status")).toContainText(
        t("inbox.filterStatusClosed"),
    );
    await page.getByTestId("inbox-clear-filters").click();
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-filter-button").click();
    await page.getByTestId("filter-status-transferred").click();
    await page.getByTestId("inbox-filter-apply").click();
    await expectRows(page, await apiConversationIds(world, { status: "transferred" }));
    await page.getByTestId("inbox-clear-filters").click();
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-filter-button").click();
    await page.getByTestId("filter-unread-toggle").click();
    await page.getByTestId("inbox-filter-apply").click();
    const unreadApi = await world.actions.conversations("b", { unread: true });
    await expectRows(
        page,
        unreadApi.items.filter((item) => item.status !== "closed").map((item) => item.id),
    );
    await expect(page.getByTestId(`conversation-row-${gammaId}`)).toHaveCount(0);
    await expect(page.getByTestId("inbox-filter-chip-unread")).toBeVisible();
    await page.getByTestId("inbox-filter-chip-unread").click();
    await expectRows(page, [alphaId, gammaId]);

    await page.getByTestId("inbox-filter-button").click();
    await page.getByTestId("filter-channel-site").click();
    await page.getByTestId("inbox-filter-clear").click();
    await page.getByTestId("inbox-filter-apply").click();
    await expect(page.getByTestId("inbox-filter-chip-channel")).toHaveCount(0);
    await expectRows(page, [alphaId, gammaId]);
});

test("[INB-04] conversation row shows avatar, name, preview, time, owner chip, unread, waiting and via number", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const suffix = world.suffix;
    await signInOperator(page, installAuth, world);

    const contact = world.addContact("Row Client");
    const queueMarker = `inb04 queue ${suffix}`;
    const queueId = await seedConversation(world, "w2", contact, queueMarker);

    const aiContact = world.addContact(`Row AI Contact ${uniquePart()}`);
    const aiMarker = `inb04 ai ${suffix}`;
    const aiId = await seedConversation(world, "w1", aiContact, aiMarker);
    await waitForReply(world, aiId, aiMarker);
    const agentName = world.integrations.w1.agentName ?? "";

    await openInbox(page, openMobile);
    await waitLiveStatus(page);

    const queueRow = page.getByTestId(`conversation-row-${queueId}`);
    await expect(queueRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-name-${queueId}`)).toHaveText(contact.name);
    await expect(page.getByTestId(`conversation-preview-${queueId}`)).toContainText(queueMarker);
    await expect(page.getByTestId(`conversation-avatar-${queueId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-avatar-${queueId}`)).toContainText("RC");
    await expect(page.getByTestId(`conversation-owner-${queueId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-owner-${queueId}`)).toContainText(/waiting/i);
    await expect(page.getByTestId(`conversation-waiting-${queueId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-waiting-${queueId}`)).toContainText("1 min");
    await expect(page.getByTestId(`conversation-unread-${queueId}`)).toHaveText("1");
    await expect(page.getByTestId(`conversation-via-${queueId}`)).toContainText(
        world.integrations.w2.numberFormatted,
    );
    await expect(page.getByTestId(`conversation-department-${queueId}`)).toContainText(
        world.departments.d1.name,
    );
    await expect(page.getByTestId(`conversation-channel-${queueId}`)).toHaveText(
        t("inbox.channelWhatsapp"),
    );

    const aiRow = page.getByTestId(`conversation-row-${aiId}`);
    await expect(aiRow).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(page.getByTestId(`conversation-name-${aiId}`)).toHaveText(aiContact.name);
    await expect(page.getByTestId(`conversation-preview-${aiId}`)).toContainText(
        `Stub reply: ${aiMarker}`,
    );
    if (agentName !== "") {
        await expect(page.getByTestId(`conversation-owner-${aiId}`)).toContainText(
            new RegExp(agentName, "i"),
        );
    }
    await expect(page.getByTestId(`conversation-owner-badge-${aiId}`)).toBeVisible();
    await expect(page.getByTestId(`conversation-time-${aiId}`)).toBeVisible();
});

test("[INB-05] paginates with the inbox page limit and inserts a live inbound conversation", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const suffix = world.suffix;
    await signInOperator(page, installAuth, world);

    const contacts = Array.from({ length: 42 }, (_, index) =>
        world.addContact(`Page Contact ${index} ${suffix}`),
    );
    for (const [index, contact] of contacts.entries()) {
        await world.inbound("w2", contact, {
            text: `page marker ${index} ${suffix}`,
        });
    }
    await expect
        .poll(async () => (await apiConversationIds(world, {})).length, {
            timeout: LOAD_TIMEOUT,
        })
        .toBe(42);

    await openInbox(page, openMobile);
    await waitLiveStatus(page);
    await expect(page.getByTestId("inbox-load-more")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect.poll(async () => (await rowIds(page)).length, { timeout: LOAD_TIMEOUT }).toBe(40);
    await expect(page.getByTestId("inbox-load-more")).toContainText(t("inbox.loadMore"));
    await page
        .locator('[data-testid^="conversation-row-"]')
        .last()
        .scrollIntoViewIfNeeded();
    await page.mouse.wheel(0, 20000);
    await expect.poll(async () => (await rowIds(page)).length, { timeout: LOAD_TIMEOUT }).toBe(42);
    await expect(page.getByTestId("inbox-load-more")).toHaveCount(0);
    await expect(page.getByTestId("scope-tab-all-count")).toHaveText("42");

    const liveContact = world.addContact(`Live Insert ${uniquePart()}`);
    const liveMarker = `inb05 live ${suffix}`;
    await world.inbound("w2", liveContact, { text: liveMarker });
    const liveId = await conversationFor(world, liveContact, "w2");
    await expect(page.getByTestId(`conversation-row-${liveId}`)).toBeVisible({
        timeout: LIVE_TIMEOUT,
    });
    await expect(page.getByTestId(`conversation-preview-${liveId}`)).toContainText(liveMarker);
    await expect(page.getByTestId("scope-tab-all-count")).toHaveText("43", {
        timeout: LIVE_TIMEOUT,
    });
});

test("[INB-05] shows per-scope empty states and the error state with retry", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const org = world.orgs.x;
    await signInOperator(page, installAuth, world);
    let failConversations = true;
    await page.route(
        new RegExp(`/admin/v1/orgs/${org.id}/conversations\\?`),
        async (route) => {
            if (!failConversations) {
                await route.continue();
                return;
            }
            await route.fulfill({
                status: 500,
                contentType: "application/json",
                body: JSON.stringify({ code: "internal", message: "failed" }),
            });
        },
    );
    await openInbox(page, openMobile);
    await expect(page.getByTestId("inbox-error")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-error")).toContainText(t("inbox.errorTitle"));
    await waitLiveStatus(page);
    await page.screenshot({
        path: testInfo.outputPath(`inbox-error-${testInfo.project.name}.png`),
    });

    failConversations = false;
    await page.getByTestId("inbox-error-retry").click();
    await expect(page.getByTestId("inbox-empty")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.welcomeTitle"));
    await waitLiveStatus(page);
    await page.screenshot({
        path: testInfo.outputPath(`inbox-empty-${testInfo.project.name}.png`),
    });

    await page.getByTestId("scope-tab-queue").click();
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.emptyQueueTitle"), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("scope-tab-mine").click();
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.emptyTitle"));
    await page.getByTestId("scope-tab-ai").click();
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.emptyAiTitle"));
    await page.getByTestId("scope-tab-closed").click();
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.emptyClosedTitle"));
    await page.getByTestId("inbox-empty-action").click();
    await expect(page.getByTestId("inbox-empty")).toContainText(t("inbox.welcomeTitle"));
});

test("[INB-06] conversation routes hide the main header and tabs", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
}, testInfo) => {
    await prepareProject(page, testInfo);
    const world = await makeWorld({ harness, api, identity });
    const org = world.orgs.x;
    const suffix = world.suffix;
    await signInOperator(page, installAuth, world);
    const contact = world.addContact(`Full Screen ${uniquePart()}`);
    const marker = `inb06 ${suffix}`;
    const conversationId = await seedConversation(world, "w2", contact, marker);

    await openInbox(page, openMobile);
    await waitLiveStatus(page);
    const row = page.getByTestId(`conversation-row-${conversationId}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("org-header")).toBeVisible();
    await expect(page.getByTestId("shell-tabbar")).toBeVisible();
    await row.click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/inbox/${conversationId}`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-header-name")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("shell-tabbar")).toHaveCount(0);
    await expect(page.getByTestId("org-events-status-label")).toHaveCount(0);
    await expect(page.getByTestId("conversation-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("inbox-feed-banner")).toHaveCount(0);
    await expect(page.getByTestId("connection-bar-frame")).toHaveCount(1);
    expect(
        await page
            .getByTestId("connection-bar-frame")
            .evaluate((element) => getComputedStyle(element).height),
    ).toBe("0px");
    await page.screenshot({
        path: testInfo.outputPath(`inbox-conversation-full-screen-${testInfo.project.name}.png`),
    });

    await page.getByTestId("conversation-details-link").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/inbox/${conversationId}/details$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("shell-tabbar")).toHaveCount(0);
});
