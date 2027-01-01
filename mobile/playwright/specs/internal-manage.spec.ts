import type { Page } from "@playwright/test";
import { expect, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import { t } from "../../../console/playwright/fixtures/i18n";
import { createReactivityWorld } from "../../../console/playwright/harness/reactivity-seed";
import { setDepartmentMembers } from "../../../console/playwright/harness/seed";

const LOAD_TIMEOUT = 30_000;

function pathnameOf(page: Page): string {
    return new URL(page.url()).pathname;
}

async function applyTheme(
    page: Page,
    projectName: string,
    prefs: (context: import("@playwright/test").BrowserContext, value: { theme: "dark" | "light" }) => Promise<void>,
): Promise<"dark" | "light"> {
    const theme = projectName === "mobile-light" ? "light" : "dark";
    await prefs(page.context(), { theme });
    return theme;
}

async function setupWorld(
    harness: { baseUrl: string; globalToken: string },
    api: import("../../../console/playwright/harness/api").ApiClient,
    identity: import("../../../console/playwright/fixtures/index").IdentityClient,
) {
    const run = readRunJson(e2eOutDir());
    if (run.bridgeUrl === undefined || run.sink === undefined) {
        throw new Error("the e2e run record has no bridge or evolution sink");
    }
    return createReactivityWorld({
        baseUrl: harness.baseUrl,
        globalToken: harness.globalToken,
        api,
        mint: (user, extra) => identity.mint(user, extra),
        bridgeUrl: run.bridgeUrl,
        sinkUrl: run.sink.url,
    });
}

test("[INT-03] new internal conversation: member picker, direct reuse and group creation", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const world = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const viewer = world.actors.b;
    const sender = world.actors.a;
    const third = world.actors.c;
    const manager = world.actors.m;
    await setDepartmentMembers(api, harness.globalToken, org.id, world.departments.d2.id, [
        third.actorId,
        manager.actorId,
    ]);
    await installAuth(page.context(), {
        sub: viewer.sub,
        name: viewer.name,
        email: viewer.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });
    const theme = await applyTheme(page, testInfo.project.name, prefs);

    const existing = await world.actions.internalCreate("a", ["b"]);
    const existingText = `INT-03 existing ${world.suffix}`;
    await world.actions.internalPost("a", existing.id, existingText);

    await openMobile(`/orgs/${org.id}/internal`);
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-new-conversation").click();
    const sheet = page.getByTestId("active-contact-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(sheet).toContainText(t("activeContact.title"));
    await expect(page.getByTestId("active-contact-picker-new-number")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });

    const senderRow = page.getByTestId(`active-contact-picker-person-${sender.actorId}`);
    const thirdRow = page.getByTestId(`active-contact-picker-person-${third.actorId}`);
    const managerRow = page.getByTestId(`active-contact-picker-person-${manager.actorId}`);
    await expect(senderRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(thirdRow).toBeVisible();
    await expect(managerRow).toBeVisible();
    await expect(page.getByTestId("active-contact-group")).toBeVisible();

    const search = page.getByTestId("active-contact-target-search-input");
    await search.fill(third.name);
    await expect(thirdRow).toBeVisible();
    await expect(senderRow).toHaveCount(0);
    await expect(managerRow).toHaveCount(0);
    await search.fill("");
    await expect(senderRow).toBeVisible();

    await page.screenshot({
        path: testInfo.outputPath(`internal-new-${theme}.png`),
    });

    await senderRow.click();
    await expect(page.getByTestId("active-contact-colleague-info")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("active-contact-colleague-info")).toContainText(
        t("activeContact.colleagueBody", { name: sender.name }),
    );
    await page.getByTestId("active-contact-primary").click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/${existing.id}`);
    await expect(page.getByTestId("internal-thread-title")).toHaveText(sender.name, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByText(existingText)).toBeVisible({ timeout: LOAD_TIMEOUT });

    await openMobile(`/orgs/${org.id}/internal`);
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-new-conversation").click();
    await expect(page.getByTestId("active-contact-sheet")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("active-contact-group").click();
    await expect
        .poll(() => `${pathnameOf(page)}${new URL(page.url()).search}`, { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal/new?type=group`);
    await expect(page.getByTestId("internal-new-group-name-input")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId("internal-new-start").click();
    await expect(page.getByTestId("internal-new-group-name-error")).toHaveText(
        t("internal.groupNameRequired"),
    );
    await expect(page.getByTestId("internal-new-members-error")).toHaveText(
        t("internal.membersRequired"),
    );
    const groupTitle = `INT-03 Group ${world.suffix}`;
    await page.getByTestId("internal-new-group-name-input").fill(groupTitle);
    await expect(page.getByTestId(`internal-new-member-${sender.actorId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await page.getByTestId(`internal-new-member-${sender.actorId}`).click();
    await page.getByTestId(`internal-new-member-${third.actorId}`).click();
    await expect(page.getByTestId("internal-new-selected-count")).toContainText("2 selected");
    await page.getByTestId("internal-new-start").click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toMatch(new RegExp(`^/orgs/${org.id}/internal/(?!new$)[^/]+$`));
    const createdId = decodeURIComponent(
        pathnameOf(page).split("/").filter(Boolean).pop() ?? "",
    );
    expect(createdId).not.toBe(existing.id);
    await expect(page.getByTestId("internal-thread-title")).toHaveText(groupTitle, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-summary")).toContainText("3 participants");
    await expect(page.getByTestId("internal-thread-mark-read")).toHaveCount(0);
    const groupHeaderBox = await page.getByTestId("internal-thread-header").boundingBox();
    expect(groupHeaderBox?.height ?? 999).toBeLessThanOrEqual(56);
    await expect
        .poll(
            async () => {
                const listed = await world.actions.internalList("b");
                const found = listed.find((item) => item.id === createdId);
                return found === undefined
                    ? null
                    : {
                          title: found.title,
                          participants: found.participants
                              .map((participant) => String(participant["actor_id"]))
                              .sort(),
                      };
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toEqual({
            title: groupTitle,
            participants: [viewer.actorId, sender.actorId, third.actorId].sort(),
        });
    await page.screenshot({
        path: testInfo.outputPath(`internal-group-${theme}.png`),
    });
});

test("[INT-04] participants sheet: lists, adds a member and leaves the group with confirmation", async ({
    page,
    harness,
    api,
    identity,
    installAuth,
    openMobile,
    prefs,
}, testInfo) => {
    const world = await setupWorld(harness, api, identity);
    const org = world.orgs.x;
    const viewer = world.actors.b;
    const sender = world.actors.a;
    const third = world.actors.c;
    const candidate = world.actors.m;
    await setDepartmentMembers(api, harness.globalToken, org.id, world.departments.d2.id, [
        third.actorId,
        candidate.actorId,
    ]);
    await installAuth(page.context(), {
        sub: viewer.sub,
        name: viewer.name,
        email: viewer.email,
        organizations: [{ org_id: org.tenant, name: org.name, roles: ["operator"] }],
    });
    const theme = await applyTheme(page, testInfo.project.name, prefs);

    const groupTitle = `INT-04 Group ${world.suffix}`;
    const group = await world.actions.internalCreate("b", ["a", "c"], { title: groupTitle });
    expect(group.participants.length).toBe(3);

    await openMobile(`/orgs/${org.id}/internal`);
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    const row = page.getByTestId(`internal-conversation-${group.id}`);
    await expect(row).toBeVisible({ timeout: LOAD_TIMEOUT });
    await row.click();
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId("internal-thread-title")).toHaveText(groupTitle, {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-thread-mark-read")).toHaveCount(0);
    await expect(page.getByTestId("internal-thread-participants")).toHaveAttribute(
        "aria-label",
        t("internal.participantsButton"),
    );
    const threadHeaderBox = await page.getByTestId("internal-thread-header").boundingBox();
    expect(threadHeaderBox?.height ?? 999).toBeLessThanOrEqual(56);

    await page.getByTestId("internal-thread-participants").click();
    const sheet = page.getByTestId("internal-participants-sheet");
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(sheet).toContainText(t("internal.participantsDrawerTitle"));
    await expect(sheet).toContainText(`${groupTitle} · 3 participants`);
    await expect(page.getByTestId(`internal-participant-${viewer.actorId}`)).toBeVisible();
    await expect(page.getByTestId(`internal-participant-you-${viewer.actorId}`)).toHaveText(
        t("internal.youTag"),
    );
    await expect(page.getByTestId(`internal-participant-${sender.actorId}`)).toBeVisible();
    await expect(page.getByTestId(`internal-participant-${third.actorId}`)).toBeVisible();
    const candidateRow = page.getByTestId(`internal-participant-candidate-${candidate.actorId}`);
    await expect(candidateRow).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(
        page.getByTestId(`internal-participants-department-name-${world.departments.d2.id}`),
    ).toHaveText(world.departments.d2.name);
    await page.screenshot({
        path: testInfo.outputPath(`internal-participants-${theme}.png`),
    });

    await page.getByTestId(`internal-participant-add-${candidate.actorId}`).click();
    await expect(page.getByTestId(`internal-participant-${candidate.actorId}`)).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(candidateRow).toHaveCount(0);
    await expect(sheet).toContainText(`${groupTitle} · 4 participants`);
    await expect
        .poll(
            async () => {
                const listed = await world.actions.internalList("b");
                const found = listed.find((item) => item.id === group.id);
                return (
                    found?.participants.some(
                        (participant) => participant["actor_id"] === candidate.actorId,
                    ) ?? false
                );
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    await page.screenshot({
        path: testInfo.outputPath(`internal-participants-added-${theme}.png`),
    });

    await page.getByTestId("internal-participants-sheet-close").click();
    await expect(sheet).toHaveCount(0);
    await expect(
        page.getByText(`${viewer.name} added ${candidate.name} to the group`),
    ).toBeVisible({ timeout: LOAD_TIMEOUT });

    await page.getByTestId("internal-thread-participants").click();
    await expect(sheet).toBeVisible({ timeout: LOAD_TIMEOUT });
    await page.getByTestId("internal-participants-leave").click();
    const leaveConfirm = page.getByTestId("internal-leave-confirm");
    await expect(leaveConfirm).toBeVisible();
    await expect(leaveConfirm).toContainText(
        t("internal.leaveConfirmTitle", { name: groupTitle }),
    );
    await expect(leaveConfirm).toContainText(t("internal.leaveConfirmBody"));
    await page.getByTestId("internal-leave-cancel").click();
    await expect(leaveConfirm).toHaveCount(0);
    await expect(page.getByTestId("internal-participants-sheet")).toBeVisible();
    await page.getByTestId("internal-participants-leave").click();
    await page.getByTestId("internal-leave-confirm-button").click();
    await expect
        .poll(() => pathnameOf(page), { timeout: LOAD_TIMEOUT })
        .toBe(`/orgs/${org.id}/internal`);
    await expect(page.getByTestId("internal-list-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(`internal-conversation-${group.id}`)).toHaveCount(0);
    await expect
        .poll(
            async () => {
                const listed = await world.actions.internalList("b");
                return listed.some((item) => item.id === group.id);
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(false);
    const others = await world.actions.internalList("a");
    expect(others.some((item) => item.id === group.id)).toBe(true);
});
