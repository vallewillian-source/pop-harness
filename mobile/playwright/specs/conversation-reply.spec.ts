import type { Page } from "@playwright/test";
import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;

interface WorldSetup {
    world: ReactivityWorld;
    org: { id: string; name: string; tenant: string };
    operator: ReactivityActorData;
    theme: "dark" | "light";
}

async function setupWorld(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
    projectName: string,
): Promise<WorldSetup> {
    const run = readRunJson(e2eOutDir());
    if (typeof run.bridgeUrl !== "string" || run.sink === undefined) {
        throw new Error("the e2e run record has no bridge or evolution sink");
    }
    const world = await createReactivityWorld({
        baseUrl: harness.baseUrl,
        globalToken: harness.globalToken,
        api,
        mint: (user, extra) => identity.mint(user, extra),
        bridgeUrl: run.bridgeUrl,
        sinkUrl: run.sink.url,
    });
    const org = world.orgs.x;
    const operator = world.actors.b;
    const theme = projectName === "mobile-light" ? "light" : "dark";
    await page.context().addInitScript((value) => {
        window.localStorage.setItem("poph-console.theme", value);
    }, theme);
    await installAuthRoutes(
        page.context(),
        {
            sub: operator.sub,
            name: operator.name,
            email: operator.email,
            organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
        },
        run.bridgeUrl,
    );
    return { world, org, operator, theme };
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: "w1" | "w2",
): Promise<ConversationRecord> {
    let found: ConversationRecord | null = null;
    await expect
        .poll(
            async () => {
                try {
                    found = await world.findConversation(contact, { line });
                    return found?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    if (found === null) throw new Error("conversation was not created");
    return found;
}

async function openConversation(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    conversationId: string,
): Promise<void> {
    await openMobile(
        `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}`,
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-header-name")).toBeVisible();
    await expect(page.getByTestId("conversation-composer-slot")).toBeVisible();
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

test("[CNV-06] composer sends text through the channel and the Evolution stub receives exactly one message", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, operator, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Reply ${world.suffix}`);
    const inboundText = `CNV-06 inbound ${world.suffix}`;
    await world.inbound("w2", contact, { text: inboundText, id: `cnv06-in-${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w2");
    const instance = world.integrations.w2.instance;

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(inboundText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-control-strip")).toBeVisible();
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("inbox.noAssistant"),
    );
    const stripBox = await page.getByTestId("conversation-control-strip").boundingBox();
    expect(stripBox?.height).toBeLessThanOrEqual(39);
    expect(stripBox?.height).toBe(36);
    const barBox = await page.getByTestId("conversation-composer").boundingBox();
    expect(barBox?.height).toBeLessThanOrEqual(56);
    expect(barBox?.height).toBe(56);
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripQueuedBadge"),
    );
    await expect(page.getByTestId("conversation-control-sheet-title")).toHaveText(
        t("inbox.noAssistant"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });

    const replyText = `CNV-06 reply ${world.suffix}`;
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill(replyText);
    await expect(page.getByTestId("conversation-composer-context")).toHaveText(
        t("conversation.composerHumanHint", { name: operator.name }),
    );
    await expect(page.getByTestId("conversation-composer-send")).toHaveAttribute(
        "aria-label",
        t("conversation.send"),
    );
    await page.getByTestId("conversation-composer-send").click();

    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect
        .poll(
            async () => {
                const items = await world.actions.messages("b", conversation.id);
                return items.filter((item) => item.text === replyText).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(1);
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.filter(
                    (record) =>
                        record.kind === "sendText" &&
                        (record.text ?? "").includes(replyText),
                ).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(1);
    await page.waitForTimeout(500);
    const outbound = await sink.outbound(instance);
    expect(
        outbound.filter(
            (record) => record.kind === "sendText" && (record.text ?? "").includes(replyText),
        ),
    ).toHaveLength(1);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return detail.assignee_id;
        })
        .toBe(operator.actorId);
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripHumanBadge"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-composer-input")).toHaveValue("");
    expect(
        await page.locator('[data-testid^="conversation-composer-optimistic-"]').count(),
    ).toBe(0);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-06-composer-${testInfo.project.name}.png`),
    });
});

test("[CNV-07] control strip takes over the conversation, enables the composer and hands back to the AI", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, operator, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
    );
    const contact = world.addContact(`CNV Ownership ${world.suffix}`);
    const inboundText = `CNV-07 inbound ${world.suffix}`;
    await world.inbound("w1", contact, { text: inboundText, id: `cnv07-in-${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w1");
    const agentName = world.integrations.w1.agentName ?? "";

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripAiTitle", { agent: agentName }),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripAiBadge"),
    );
    await expect(page.getByTestId("conversation-control-body")).toHaveText(
        t("conversation.stripAiBody"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(
        page.getByTestId("conversation-composer-send"),
    ).toHaveAttribute("aria-label", t("conversation.sendAndTakeover"));

    await page.getByTestId("conversation-control-takeover").click();
    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripHumanTitle"),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripHumanBadge"),
    );
    await expect(page.getByTestId("conversation-control-body")).toHaveText(
        t("conversation.stripHumanBody", { agent: agentName }),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill(`CNV-07 draft ${world.suffix}`);
    await expect(input).toHaveValue(`CNV-07 draft ${world.suffix}`);
    await expect(page.getByText(t("conversation.composerHumanHint", { name: operator.name }))).toBeVisible();
    await expect(page.getByTestId("conversation-composer-send")).toHaveAttribute(
        "aria-label",
        t("conversation.send"),
    );
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return detail.assignee_id;
        })
        .toBe(operator.actorId);
    await page.screenshot({
        path: testInfo.outputPath(`cnv-07-takeover-${testInfo.project.name}.png`),
    });

    await input.fill("");
    await page.getByTestId("conversation-control-handback").click();
    await expect(page.getByTestId("conversation-handback-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(t("conversation.handbackConfirmTitle"))).toBeVisible();
    await expect(page.getByText(t("conversation.handbackConfirmBody"))).toBeVisible();
    await page.getByTestId("conversation-handback-confirm").click();

    await expect(page.getByTestId("conversation-control-title")).toHaveText(
        t("conversation.stripAiTitle", { agent: agentName }),
        { timeout: LOAD_TIMEOUT },
    );
    await page.getByTestId("conversation-control-open").click();
    await expect(page.getByTestId("conversation-control-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-control-badge")).toHaveText(
        t("conversation.stripAiBadge"),
    );
    await page.getByTestId("conversation-control-sheet-close").click();
    await expect(page.getByTestId("conversation-control-sheet")).toHaveCount(0, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("conversation-handback-sheet")).toHaveCount(0);
    await expect
        .poll(async () => {
            const detail = await world.actions.conversation("b", conversation.id);
            return {
                assignee: detail.assignee_id,
                status: detail.status,
                agent_id: detail["agent_id"] ?? null,
            };
        })
        .toEqual({
            assignee: null,
            status: "open",
            agent_id: world.integrations.w1.agentId,
        });
    await page.screenshot({
        path: testInfo.outputPath(`cnv-07-handback-${testInfo.project.name}.png`),
    });
});
