import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import type { Page, TestInfo } from "@playwright/test";
import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t, tPt } from "../../../console/playwright/fixtures/i18n";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityOrg,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;
const BADGE_TIMEOUT = 20_000;

interface WorldSetup {
    world: ReactivityWorld;
    org: ReactivityOrg;
    actor: ReactivityActorData;
    theme: "dark" | "light";
}

async function setupWorld(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
    projectName: string,
    actorKey: "a" | "b" | "m" | "z",
    orgKey: "x" | "y",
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
    const org = world.orgs[orgKey];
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
            organizations: [
                {
                    org_id: org.tenant,
                    name: org.name,
                    roles: [actor.role === "manager" ? "manager" : "operator"],
                },
            ],
        },
        run.bridgeUrl,
    );
    return { world, org, actor, theme };
}

async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
): Promise<ConversationRecord> {
    let found: ConversationRecord | null = null;
    await expect
        .poll(
            async () => {
                try {
                    const page = await world.actions.conversations("a", { limit: 200 });
                    found =
                        page.items.find(
                            (item) =>
                                item["external_peer"] === contact.phone &&
                                item["integration_id"] === world.integrations.w3.integrationId,
                        ) ?? null;
                    return found?.id ?? "";
                } catch {
                    return "";
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .not.toBe("");
    if (found === null) throw new Error("conversation was not created by the inbound message");
    return found;
}

async function openInternal(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
): Promise<void> {
    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${orgId}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("tab-internal").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${orgId}/internal$`));
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("org-events-status-label")).toHaveText(t("inbox.live"), {
        timeout: BADGE_TIMEOUT,
    });
}

async function expectTheme(page: Page, theme: "dark" | "light"): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

test("[PLM-01] inbound on the personal line appears in Interno within 3 seconds, not in Atendimentos, and only Interno counts it", async ({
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
        "a",
        "x",
    );
    const contact = world.addContact(`PLM One ${world.suffix}`);
    const text = `PLM-01 inbound ${world.suffix}`;

    await openInternal(page, openMobile, org.id);
    await expectTheme(page, theme);

    await world.inbound("w3", contact, { text });
    await expect(
        page.getByTestId("internal-list-screen").getByText(contact.name).first(),
    ).toBeVisible({ timeout: 3_000 });

    const conversation = await waitForConversation(world, contact);
    await expect(page.getByTestId(`conversation-preview-${conversation.id}`)).toContainText(text);
    await expect(page.getByTestId(`conversation-personal-${conversation.id}`)).toContainText(
        t("activeContact.personalTag"),
    );
    await expect(page.getByTestId(`conversation-unread-${conversation.id}`)).toHaveText("1");
    await expect(page.getByTestId("tab-internal-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });

    await page.getByTestId("tab-inbox").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox$`));
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-row-${conversation.id}`)).toHaveCount(0);
    await expect(page.getByTestId("tab-inbox-badge")).toHaveCount(0);
});

test("[PLM-02] tap opens the personal conversation, reply goes once through the w3 instance without the name header, and unread clears", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
    sink,
}, testInfo) => {
    const { world, org, actor } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "a",
        "x",
    );
    const contact = world.addContact(`PLM Two ${world.suffix}`);
    const text = `PLM-02 inbound ${world.suffix}`;
    await world.inbound("w3", contact, { text });
    const conversation = await waitForConversation(world, contact);
    const instance = world.integrations.w3.instance;

    await openInternal(page, openMobile, org.id);
    const row = page.getByTestId(`conversation-row-${conversation.id}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-member-${conversation.id}`)).toHaveText(
        t("internal.personalLineMeta", { name: actor.name }),
    );
    await expect(page.getByTestId(`conversation-unread-${conversation.id}`)).toHaveText("1");
    await expect(page.getByTestId("tab-internal-badge")).toHaveText("1", {
        timeout: BADGE_TIMEOUT,
    });

    await row.click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/line/${conversation.id}$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-header-name")).toHaveText(contact.name);
    await expect(page.getByTestId("conversation-personal-tag")).toContainText(
        t("activeContact.personalTag"),
    );
    await expect(page.getByText(text)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("conversation-composer-slot")).toBeVisible();
    await expect(page.getByTestId("tab-internal-badge")).toHaveCount(0, {
        timeout: BADGE_TIMEOUT,
    });

    const replyText = `PLM-02 reply ${world.suffix}`;
    const input = page.getByTestId("conversation-composer-input");
    await expect(input).toBeEnabled();
    await input.fill(replyText);
    await page.getByTestId("conversation-composer-send").click();
    await expect(page.getByText(replyText, { exact: true })).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.filter(
                    (record) =>
                        record.kind === "sendText" && (record.text ?? "").includes(replyText),
                ).length;
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(1);
    await page.waitForTimeout(500);
    const outbound = (await sink.outbound(instance)).filter(
        (record) => record.kind === "sendText" && (record.text ?? "").includes(replyText),
    );
    expect(outbound).toHaveLength(1);
    expect(outbound[0]?.text).toBe(replyText);
    expect(String(outbound[0]?.body["number"] ?? "")).toBe(contact.phone);

    await page.getByTestId("conversation-header-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-unread-${conversation.id}`)).toHaveCount(0);
    await expect(page.getByTestId("tab-internal-badge")).toHaveCount(0);
});

test("[PLM-03] the old inbox link redirects to the internal line route, Details keeps Interno active and returns to the conversation", async ({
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
        "a",
        "x",
    );
    const contact = world.addContact(`PLM Three ${world.suffix}`);
    const text = `PLM-03 inbound ${world.suffix}`;
    await world.inbound("w3", contact, { text });
    const conversation = await waitForConversation(world, contact);

    await openMobile(
        `/orgs/${encodeURIComponent(org.id)}/inbox/${encodeURIComponent(conversation.id)}`,
    );
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/line/${conversation.id}`);
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByText(text)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("shell-tabbar")).toHaveCount(0);

    await page.getByTestId("conversation-details-link").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/line/${conversation.id}/details$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-details-placeholder")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("org-header")).toHaveCount(0);
    await expect(page.getByTestId("shell-tabbar")).toHaveCount(0);

    await page.getByTestId("conversation-details-placeholder-back").click();
    await expect(page).toHaveURL(
        new RegExp(`/orgs/${org.id}/internal/line/${conversation.id}$`),
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId("conversation-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });

    await page.getByTestId("conversation-header-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
    await expect(page.getByTestId("shell-tabbar")).toBeVisible();
    await expect(page.getByTestId("tab-internal")).toHaveAttribute("aria-selected", "true");
});

test("[PLM-04a] another operator does not see the personal conversation and is denied on the link", async ({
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
        "x",
    );
    const contact = world.addContact(`PLM Four ${world.suffix}`);
    const text = `PLM-04a inbound ${world.suffix}`;
    await world.inbound("w3", contact, { text });
    const conversation = await waitForConversation(world, contact);

    await openInternal(page, openMobile, org.id);
    await expect(page.getByTestId(`conversation-row-${conversation.id}`)).toHaveCount(0);
    await expect(
        page.getByTestId("internal-list-screen").getByText(contact.name),
    ).toHaveCount(0);

    await openMobile(
        `/orgs/${encodeURIComponent(org.id)}/internal/line/${encodeURIComponent(conversation.id)}`,
    );
    await expect(page.getByTestId("conversation-screen-error")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(text)).toHaveCount(0);
});

test("[PLM-04b] a manager does not see another member personal conversation in the list", async ({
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
        "m",
        "x",
    );
    const contact = world.addContact(`PLM Four B ${world.suffix}`);
    await world.inbound("w3", contact, { text: `PLM-04b inbound ${world.suffix}` });
    const conversation = await waitForConversation(world, contact);

    await openInternal(page, openMobile, org.id);
    await expect(page.getByTestId(`conversation-row-${conversation.id}`)).toHaveCount(0);
    await expect(
        page.getByTestId("internal-list-screen").getByText(contact.name),
    ).toHaveCount(0);
});

test("[PLM-04c] another organization does not see the personal conversation", async ({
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
        "z",
        "y",
    );
    const contact = world.addContact(`PLM Four C ${world.suffix}`);
    const text = `PLM-04c inbound ${world.suffix}`;
    await world.inbound("w3", contact, { text });
    const conversation = await waitForConversation(world, contact);

    await openInternal(page, openMobile, org.id);
    await expect(page.getByTestId(`conversation-row-${conversation.id}`)).toHaveCount(0);
    await expect(
        page.getByTestId("internal-list-screen").getByText(contact.name),
    ).toHaveCount(0);

    await openMobile(
        `/orgs/${encodeURIComponent(org.id)}/internal/line/${encodeURIComponent(conversation.id)}`,
    );
    await expect(page.getByTestId("conversation-screen-error")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(text)).toHaveCount(0);
});

test("[PLM-05] a phone message moves the row up with the device preview and does not duplicate it", async ({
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
        "a",
        "x",
    );
    const first = world.addContact(`PLM Five First ${world.suffix}`);
    const second = world.addContact(`PLM Five Second ${world.suffix}`);
    await world.inbound("w3", first, { text: `PLM-05 first ${world.suffix}` });
    const firstConversation = await waitForConversation(world, first);
    await page.waitForTimeout(100);
    await world.inbound("w3", second, { text: `PLM-05 second ${world.suffix}` });
    const secondConversation = await waitForConversation(world, second);

    await openInternal(page, openMobile, org.id);
    const firstRow = page.getByTestId(`conversation-row-${firstConversation.id}`);
    const secondRow = page.getByTestId(`conversation-row-${secondConversation.id}`);
    await expect(firstRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(secondRow).toBeVisible({ timeout: LOAD_TIMEOUT });

    const phoneText = `PLM-05 phone ${world.suffix}`;
    await world.inbound("w3", first, { fromMe: true, text: phoneText });
    const preview = page.getByTestId(`conversation-preview-${firstConversation.id}`);
    await expect(preview).toContainText(t("conversation.authorDevice"), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(preview).toContainText(phoneText, { timeout: LOAD_TIMEOUT });
    await expect(firstRow).toHaveCount(1);

    const firstBox = await firstRow.boundingBox();
    const secondBox = await secondRow.boundingBox();
    expect(firstBox).not.toBeNull();
    expect(secondBox).not.toBeNull();
    expect(firstBox?.y ?? 0).toBeLessThan(secondBox?.y ?? 0);
});

test("[PLM-06] mixed list tabs, counts and search by name and digits; opening a team conversation still works", async ({
    page,
    harness,
    api,
    identity,
    openMobile,
}, testInfo) => {
    const { world, org, actor } = await setupWorld(
        page,
        harness,
        api,
        identity,
        testInfo.project.name,
        "a",
        "x",
    );
    const directText = `PLM-06 direct ${world.suffix}`;
    const direct = await world.actions.internalCreate("b", ["a"]);
    await world.actions.internalPost("b", direct.id, directText);
    const groupTitle = `PLM-06 Group ${world.suffix}`;
    const group = await world.actions.internalCreate("b", ["a", "c"], { title: groupTitle });
    await world.actions.internalPost("b", group.id, `PLM-06 group ${world.suffix}`);

    const contact = world.addContact(`PLM Six ${world.suffix}`);
    await world.inbound("w3", contact, { text: `PLM-06 personal ${world.suffix}` });
    const personal = await waitForConversation(world, contact);

    await openInternal(page, openMobile, org.id);
    const directRow = page.getByTestId(`internal-conversation-${direct.id}`);
    const groupRow = page.getByTestId(`internal-conversation-${group.id}`);
    const personalRow = page.getByTestId(`conversation-row-${personal.id}`);
    await expect(directRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(groupRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(personalRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`conversation-member-${personal.id}`)).toHaveText(
        t("internal.personalLineMeta", { name: actor.name }),
    );
    await expect(page.getByTestId(`conversation-personal-${personal.id}`)).toContainText(
        t("activeContact.personalTag"),
    );
    await expect(page.getByTestId(`conversation-personal-${direct.id}`)).toHaveCount(0);
    await expect(page.getByTestId(`conversation-personal-${group.id}`)).toHaveCount(0);

    const tabs = page.getByTestId("internal-list-tabs");
    await expect(tabs.getByTestId("tab-all")).toHaveText(`${t("internal.tabAll")} · 3`);
    await expect(tabs.getByTestId("tab-unread")).toHaveText(`${t("internal.tabUnread")} · 3`);
    await expect(tabs.getByTestId("tab-direct")).toHaveText(`${t("internal.tabDirect")} · 1`);
    await expect(tabs.getByTestId("tab-group")).toHaveText(`${t("internal.tabGroups")} · 1`);

    await tabs.getByTestId("tab-direct").click();
    await expect(directRow).toBeVisible();
    await expect(groupRow).toHaveCount(0);
    await expect(personalRow).toHaveCount(0);

    await tabs.getByTestId("tab-group").click();
    await expect(groupRow).toBeVisible();
    await expect(directRow).toHaveCount(0);
    await expect(personalRow).toHaveCount(0);

    await tabs.getByTestId("tab-unread").click();
    await expect(directRow).toBeVisible();
    await expect(groupRow).toBeVisible();
    await expect(personalRow).toBeVisible();

    await tabs.getByTestId("tab-all").click();
    await expect(personalRow).toBeVisible();

    const search = page.getByTestId("internal-search-input");
    await search.fill("PLM Six");
    await expect(personalRow).toBeVisible();
    await expect(directRow).toHaveCount(0);
    await expect(groupRow).toHaveCount(0);

    await search.fill(contact.phone.slice(-4));
    await expect(personalRow).toBeVisible();
    await expect(directRow).toHaveCount(0);
    await expect(groupRow).toHaveCount(0);

    await search.fill("");
    await expect(directRow).toBeVisible();
    await directRow.click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal/${direct.id}$`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(directText)).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("internal-thread-back").click();
    await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
});

async function capture(
    page: Page,
    testInfo: TestInfo,
    name: string,
): Promise<void> {
    const dir = process.env.WPM04_CAPTURE_DIR ?? "";
    const file =
        dir === ""
            ? testInfo.outputPath(name)
            : join(dir, `${testInfo.project.name}-${name}`);
    if (dir !== "") {
        mkdirSync(dirname(file), { recursive: true });
    }
    const body = await page.screenshot({ path: file });
    await testInfo.attach(name, { body, contentType: "image/png" });
}

test("[PLM-07] captures of the mixed list and the personal conversation in pt-BR and en-US at 390x844 and 320x640", async ({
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
        "a",
        "x",
    );
    const direct = await world.actions.internalCreate("b", ["a"]);
    await world.actions.internalPost("b", direct.id, `PLM-07 direct ${world.suffix}`);
    const groupTitle = `PLM-07 Group ${world.suffix}`;
    const group = await world.actions.internalCreate("b", ["a", "c"], { title: groupTitle });
    await world.actions.internalPost("b", group.id, `PLM-07 group ${world.suffix}`);

    const contact = world.addContact(`PLM Seven ${world.suffix}`);
    const text = `PLM-07 personal ${world.suffix}`;
    await world.inbound("w3", contact, { text });
    const personal = await waitForConversation(world, contact);

    const viewports = [
        { width: 390, height: 844 },
        { width: 320, height: 640 },
    ] as const;

    await openMobile("/");
    for (const locale of ["pt-BR", "en-US"] as const) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.evaluate((value) => {
            window.localStorage.setItem("poph-console.locale", value);
        }, locale);
        await openMobile("/");
        await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/inbox`), {
            timeout: LOAD_TIMEOUT,
        });
        await page.getByTestId("tab-internal").click();
        await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
        await expect(page.getByTestId("internal-list-screen")).toBeVisible({
            timeout: LOAD_TIMEOUT,
        });
        await expect(page.getByTestId("org-events-status-label")).toHaveText(
            locale === "pt-BR" ? tPt("inbox.live") : t("inbox.live"),
            { timeout: BADGE_TIMEOUT },
        );
        const personalRow = page.getByTestId(`conversation-row-${personal.id}`);
        await expect(personalRow).toBeVisible({ timeout: LOAD_TIMEOUT });

        for (const viewport of viewports) {
            const size = `${viewport.width}x${viewport.height}`;
            await page.setViewportSize(viewport);
            await expect(personalRow).toBeVisible({ timeout: LOAD_TIMEOUT });
            await capture(page, testInfo, `plm-07-${locale}-${size}-list.png`);

            await personalRow.click();
            await expect(page.getByTestId("conversation-screen")).toBeVisible({
                timeout: LOAD_TIMEOUT,
            });
            await expect(page.getByText(text)).toBeVisible({ timeout: LOAD_TIMEOUT });
            await capture(page, testInfo, `plm-07-${locale}-${size}-conversation.png`);

            await page.getByTestId("conversation-header-back").click();
            await expect(page).toHaveURL(new RegExp(`/orgs/${org.id}/internal$`));
            await expect(personalRow).toBeVisible({ timeout: LOAD_TIMEOUT });
        }
    }
});
