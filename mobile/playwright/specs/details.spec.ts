import type { Page } from "@playwright/test";
import { details as detailsEn } from "../../src/i18n/en-US/details";
import { expect, test } from "../fixtures/app";
import { installAuthRoutes } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { minimalPdfBytes } from "../../../console/playwright/fixtures/assets";
import { t } from "../../../console/playwright/fixtures/i18n";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type MessageRecord,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;
const LIVE_TIMEOUT = 30_000;

type WorldActorKey = "a" | "b" | "m";
type WorldLineKey = "w1" | "w2" | "w3";

interface AttachmentJson {
    id: string;
    name: string | null;
    mime: string | null;
}

interface WorldSetup {
    world: ReactivityWorld;
    org: { id: string; name: string; tenant: string };
    actor: ReactivityActorData;
    theme: "dark" | "light";
}

async function setupWorld(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
    projectName: string,
    actorKey: WorldActorKey = "b",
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
    const actor = world.actors[actorKey];
    const theme = projectName === "mobile-light" ? "light" : "dark";
    await page.context().addInitScript((value) => {
        window.localStorage.setItem("poph-console.theme", value);
    }, theme);
    await installAuthRoutes(
        page.context(),
        {
            sub: actor.sub,
            name: actor.name,
            email: actor.email,
            organizations: [{ org_id: org.tenant, name: org.name, roles: [actor.role] }],
        },
        run.bridgeUrl,
    );
    return { world, org, actor, theme };
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: WorldLineKey = "w2",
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

async function pollMessages(
    world: ReactivityWorld,
    conversationId: string,
    check: (items: MessageRecord[]) => boolean,
): Promise<MessageRecord[]> {
    let items: MessageRecord[] = [];
    await expect
        .poll(
            async () => {
                try {
                    items = await world.actions.messages("m", conversationId);
                    return check(items);
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return items;
}

function attachmentsOf(message: MessageRecord): AttachmentJson[] {
    const raw = message["attachments"];
    if (!Array.isArray(raw)) return [];
    return raw.filter(
        (entry): entry is AttachmentJson =>
            typeof entry === "object" &&
            entry !== null &&
            typeof (entry as { id?: unknown }).id === "string",
    );
}

async function openDetails(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    conversationId: string,
): Promise<void> {
    await openMobile(
        `/orgs/${encodeURIComponent(orgId)}/inbox/${encodeURIComponent(conversationId)}/details`,
    );
    await expect(page.getByTestId("conversation-details-placeholder")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-owner-card")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

function formatStartedAt(locale: string, timestamp: number): string {
    const date = new Intl.DateTimeFormat(locale, {
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
    }).format(new Date(timestamp));
    const time = new Intl.DateTimeFormat(locale, {
        hour: "2-digit",
        minute: "2-digit",
    }).format(new Date(timestamp));
    return `${date} · ${time}`;
}

test("[DET-01] details card shows the owner card, controls and sections in Console order", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Owner ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-01 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-owner-title")).toHaveText(t("inbox.noAssistant"));
    await expect(page.getByTestId("details-owner-status")).toHaveText(
        t("conversation.ownerQueueStatus", { department: world.departments.d1.name }),
    );
    await expect(page.getByTestId("details-owner-tone")).toBeVisible();
    await expect(page.getByTestId("details-owner-avatar")).toHaveCount(0);
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    const ask = page.getByTestId("conversation-ask-bot");
    await expect(ask).toBeVisible();
    await expect(ask).toHaveAttribute("aria-label", `Ask ${t("assistant.headerTitle")}`);
    const askRowBox = await page.getByTestId("details-ask-bot").boundingBox();
    const askControlBox = await page.getByTestId("details-section-control").boundingBox();
    expect(askRowBox?.y ?? 0).toBeLessThan(askControlBox?.y ?? 0);
    await page.screenshot({
        path: testInfo.outputPath(`details-collapsed-${testInfo.project.name}.png`),
    });

    await expect(page.getByText(t("conversation.sectionControl"), { exact: true })).toBeVisible();
    await expect(page.getByText(t("conversation.sectionContact"), { exact: true })).toBeVisible();
    await expect(page.getByText(t("conversation.sectionContext"), { exact: true })).toBeVisible();
    await expect(
        page.getByText(t("conversation.sectionTechDelivery"), { exact: true }),
    ).toBeVisible();

    await expect(page.getByTestId("details-transfer-button")).toBeVisible();
    await expect(page.getByTestId("details-transfer-value")).toHaveText(
        world.departments.d1.name,
    );
    await expect(page.getByTestId("details-assign-button")).toBeVisible();
    await expect(page.getByTestId("details-assign-value")).toHaveText(
        t("conversation.assignNone"),
    );
    await expect(page.getByTestId("details-close-button")).toBeVisible();
    await expect(page.getByTestId("details-technical-content")).toHaveCount(0);

    const controlBox = await page.getByTestId("details-section-control").boundingBox();
    const contactBox = await page.getByTestId("details-section-contact").boundingBox();
    const contextBox = await page.getByTestId("details-section-context").boundingBox();
    const technicalBox = await page.getByTestId("details-section-technical").boundingBox();
    if (
        controlBox === null ||
        contactBox === null ||
        contextBox === null ||
        technicalBox === null
    ) {
        throw new Error("details sections have no visible box");
    }
    expect(controlBox.y).toBeLessThan(contactBox.y);
    expect(contactBox.y).toBeLessThan(contextBox.y);
    expect(contextBox.y).toBeLessThan(technicalBox.y);
});

test("[DET-01] member line details show the owner's WhatsApp notice", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, actor, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "a",
    );
    const contact = world.addContact(`DET Member ${world.suffix}`);
    await world.inbound("w3", contact, { text: `DET-01 member ${world.suffix}` });
    const conversation = await waitForConversation(world, contact, "w3");

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-owner-title")).toHaveText(actor.name, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-owner-status")).toHaveText(
        t("inbox.memberWhatsapp", { name: actor.name }),
    );
    await expect(page.getByTestId("details-owner-avatar")).toBeVisible();
});

test("[DET-02] details card transfers the department and assigns a responsible", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "m",
    );
    const contact = world.addContact(`DET Transfer ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-02 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-transfer-value")).toHaveText(
        world.departments.d1.name,
    );

    await page.getByTestId("details-transfer-button").click();
    await expect(page.getByTestId("details-transfer-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-transfer-option-none")).toBeVisible();
    await expect(
        page.getByTestId(`details-transfer-option-${world.departments.d2.id}`),
    ).toBeVisible();
    await page.getByTestId(`details-transfer-option-${world.departments.d2.id}`).click();

    await expect(page.getByTestId("details-transfer-value")).toHaveText(
        world.departments.d2.name,
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("details-owner-status")).toHaveText(
        t("conversation.ownerQueueStatus", { department: world.departments.d2.name }),
    );
    const transferred = await world.actions.conversation("m", conversation.id);
    expect(transferred.target_department_id).toBe(world.departments.d2.id);

    const assigneeLabel = world.actors.c.actorId.replace(/^user:/, "");
    await page.getByTestId("details-assign-button").click();
    await expect(page.getByTestId("details-assign-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-assign-option-none")).toBeVisible();
    await expect(
        page.getByTestId(`details-assign-option-${world.actors.c.actorId}`),
    ).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId(`details-assign-option-${world.actors.c.actorId}`).click();

    await expect(page.getByTestId("details-owner-title")).toHaveText(assigneeLabel, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-assign-value")).toHaveText(assigneeLabel);
    await expect(page.getByTestId("details-owner-status")).toHaveText(t("inbox.noAssistant"));
    const assigned = await world.actions.conversation("m", conversation.id);
    expect(assigned.assignee_id).toBe(world.actors.c.actorId);
});

test("[DET-03] details card closes with confirmation and reopens with confirmation", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Close ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-03 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    const queueStatus = t("conversation.ownerQueueStatus", {
        department: world.departments.d1.name,
    });

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-owner-title")).toHaveText(t("inbox.noAssistant"));
    await expect(page.getByTestId("details-owner-status")).toHaveText(queueStatus, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-close-button")).toBeVisible();

    await page.getByTestId("details-close-button").click();
    await expect(page.getByTestId("details-close-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(t("conversation.closeConfirmTitle"), { exact: true })).toBeVisible();
    await expect(page.getByText(t("conversation.closeConfirmBody"))).toBeVisible();
    await page.getByTestId("details-close-confirm").click();

    await expect(page.getByTestId("details-owner-status")).toHaveText(
        t("conversation.ownerClosedStatus"),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("details-transfer-button")).toHaveCount(0);
    await expect(page.getByTestId("details-assign-button")).toHaveCount(0);
    await expect(page.getByTestId("details-close-button")).toHaveCount(0);
    await expect(page.getByTestId("details-reopen-button")).toBeVisible();
    const closed = await world.actions.conversation("m", conversation.id);
    expect(closed.status).toBe("closed");

    await page.getByTestId("details-reopen-button").click();
    await expect(page.getByTestId("details-reopen-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(detailsEn["reopenConfirmBody"] ?? "")).toBeVisible();
    await page.getByTestId("details-reopen-confirm").click();

    await expect(page.getByTestId("details-owner-status")).toHaveText(queueStatus, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("details-close-button")).toBeVisible();
    await expect(page.getByTestId("details-transfer-button")).toBeVisible();
    const reopened = await world.actions.conversation("m", conversation.id);
    expect(reopened.status === "open" || reopened.status === "transferred").toBe(true);
});

test("[DET-04] details contact section shows name, peer, channel and started time", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Contact ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-04 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-contact-name")).toHaveText(contact.name);
    await expect(page.getByTestId("details-contact-peer")).toHaveText(contact.phoneFormatted);
    await expect(page.getByTestId("details-contact-channel")).toHaveText(
        `${t("inbox.channelWhatsapp")} · ${t("inbox.viaNumber", {
            phone: world.integrations.w2.numberFormatted,
        })}`,
    );
    await expect(page.getByTestId("details-contact-started")).toHaveText(
        formatStartedAt("en-US", conversation.created_at as number),
    );
});

test("[DET-05] details context lists attachments and downloads them", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Context ${world.suffix}`);
    await world.inbound("w2", contact, {
        text: `DET-05 intro ${world.suffix}`,
        id: `det05-intro-${world.suffix}`,
    });
    const conversation = await waitForConversation(world, contact);
    await world.inbound("w2", contact, {
        id: `det05-doc-${world.suffix}`,
        document: {
            mimetype: "application/pdf",
            fileName: "det-five.pdf",
            bytes: minimalPdfBytes("DET-05 document"),
        },
        text: `DET-05 document ${world.suffix}`,
    });
    const items = await pollMessages(world, conversation.id, (list) =>
        list.some((item) => attachmentsOf(item).some((entry) => entry.name === "det-five.pdf")),
    );
    const attachment = items
        .flatMap((item) => attachmentsOf(item))
        .find((entry) => entry.name === "det-five.pdf");
    if (attachment === undefined) {
        throw new Error("seeded attachment was not returned by the API");
    }

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId(`details-attachment-${attachment.id}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(`details-attachment-name-${attachment.id}`)).toHaveText(
        "det-five.pdf",
    );
    const [download] = await Promise.all([
        page.waitForEvent("download", { timeout: LOAD_TIMEOUT }),
        page.getByTestId(`details-attachment-download-${attachment.id}`).click(),
    ]);
    expect(download.suggestedFilename()).toBe("det-five.pdf");
});

test("[DET-06] details technical section stays collapsed, copies the id and shows delivery data", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    mobileBaseUrl,
}, testInfo) => {
    const { world, org, theme } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Technical ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-06 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await page
        .context()
        .grantPermissions(["clipboard-read", "clipboard-write"], {
            origin: new URL(mobileBaseUrl).origin,
        });

    await openDetails(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByTestId("details-technical-content")).toHaveCount(0);
    const toggle = page.getByTestId("details-technical-toggle");
    await expect(toggle).toHaveAttribute("aria-label", detailsEn["showTechnical"] ?? "");
    await expect(toggle).toHaveAttribute("aria-expanded", "false");

    await toggle.scrollIntoViewIfNeeded();
    await toggle.click();
    await expect(page.getByTestId("details-technical-content")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(toggle).toHaveAttribute("aria-label", detailsEn["hideTechnical"] ?? "");
    await expect(toggle).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByTestId("details-tech-conversation-id")).toHaveText(conversation.id);
    await expect(page.getByTestId("details-tech-adapter")).toHaveText("whatsapp");
    await expect(page.getByTestId("details-tech-outbox")).toHaveText("—");
    await expect(page.getByTestId("details-tech-outbox-note")).toHaveText(
        t("conversation.techOutboxUnavailable"),
    );

    const copy = page.getByTestId("details-tech-copy");
    await expect(copy).toHaveAttribute("aria-label", t("conversation.copyValue"));
    await copy.click();
    await expect(copy).toHaveAttribute("aria-label", t("conversation.copiedValue"));
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(conversation.id);

    await world.inbound("w2", contact, { text: `DET-06 live ${world.suffix}` });
    await expect
        .poll(
            async () => {
                const text =
                    (await page.getByTestId("details-tech-last-event").textContent()) ?? "";
                return /^\d+$/.test(text.trim());
            },
            { timeout: LIVE_TIMEOUT },
        )
        .toBe(true);
    await page.getByTestId("details-tech-last-event-fact").scrollIntoViewIfNeeded();
    await page.screenshot({
        path: testInfo.outputPath(`details-expanded-${testInfo.project.name}.png`),
    });
});

test("[DET-07] asks the POP Bot from the first row in details with the conversation context", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "b",
    );
    const contact = world.addContact(`DET Ask ${world.suffix}`);
    await world.inbound("w2", contact, { text: `DET-07 hello ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);
    await openDetails(page, openMobile, org.id, conversation.id);
    const ask = page.getByTestId("conversation-ask-bot");
    await expect(ask).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(ask).toHaveAttribute("aria-label", `Ask ${t("assistant.headerTitle")}`);
    await ask.click();
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/bot/[^/]+$`));
});
