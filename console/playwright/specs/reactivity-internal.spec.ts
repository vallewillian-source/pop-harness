import { expect, test, type ReactivityActorSession } from "../fixtures/reactivity";
import { t } from "../fixtures/i18n";
import type { SseRecorder } from "../harness/sse-recorder";

const LIVE_TIMEOUT = 5_000;
const SETUP_TIMEOUT = 30_000;

const PNG_1X1 = Buffer.from(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=",
    "base64",
);

async function waitForInternalList(session: ReactivityActorSession): Promise<void> {
    await expect(session.ui.listRegion()).toBeVisible({ timeout: SETUP_TIMEOUT });
    await expect(
        session.ui.listRegion().locator(".poph-inbox-live:not(.poph-inbox-live--reconnecting)"),
    ).toBeVisible({ timeout: SETUP_TIMEOUT });
}

async function waitForEmptyList(session: ReactivityActorSession): Promise<void> {
    await waitForInternalList(session);
    await expect(
        session.ui.listRegion().getByRole("heading", { name: t("internal.emptyTitle") }),
    ).toBeVisible({ timeout: SETUP_TIMEOUT });
}

async function waitForThread(session: ReactivityActorSession, title: string): Promise<void> {
    await waitForInternalList(session);
    await expect(session.ui.internalThread()).toBeVisible({ timeout: SETUP_TIMEOUT });
    await expect(session.ui.internalThread().getByRole("heading", { name: title })).toBeVisible({
        timeout: SETUP_TIMEOUT,
    });
}

function eventsFor(recorder: SseRecorder, conversationId: string): string {
    const own = recorder.events
        .filter((event) => event.conversation_id === conversationId)
        .map((event) => `${event.seq}:${event.kind}`);
    const recent = recorder.events
        .slice(-8)
        .map((event) => `${event.seq}:${event.kind}:${event.conversation_id ?? "-"}`);
    return `conversation=[${own.join(",") || "none"}] recent=[${recent.join(",") || "none"}]`;
}

async function captureFailure(check: () => Promise<void>): Promise<string | null> {
    try {
        await check();
        return null;
    } catch (error) {
        return error instanceof Error ? error.message : String(error);
    }
}

test("[IN-01] A creates a direct internal conversation and B's internal list shows it live @reactivity", async ({
    actors,
}) => {
    await actors.b.gotoInternal();
    await waitForEmptyList(actors.b);
    const created = await actors.a.api.internalCreate(["b"]);
    await expect(actors.b.ui.internalRow(actors.a.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(actors.b.ui.internalRowName(actors.a.name)).toHaveText(actors.a.name, {
        timeout: LIVE_TIMEOUT,
    });
    expect(created.id).not.toBe("");
});

test("[IN-02] A posts an internal message and B's list and open view update live @reactivity", async ({
    world,
    actors,
}) => {
    const target = await actors.a.api.internalCreate(["b"]);
    const other = await actors.c.api.internalCreate(["b"]);
    const listContext = await actors.b.newContext();
    await listContext.gotoInternal(other.id);
    await waitForThread(listContext, actors.c.name);
    await expect(listContext.ui.internalRow(actors.a.name)).toBeVisible({ timeout: SETUP_TIMEOUT });
    await actors.b.gotoInternal(target.id);
    await waitForThread(actors.b, actors.a.name);
    const text = `IN-02 message ${world.suffix}`;
    await actors.a.api.internalPost(target.id, text);
    await expect(listContext.ui.internalRowPreview(actors.a.name)).toContainText(text, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(listContext.ui.internalRowUnread(actors.a.name)).toHaveText("1", {
        timeout: LIVE_TIMEOUT,
    });
    await expect(actors.b.ui.internalMessageItem(text)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(actors.b.ui.internalMessageItem(text)).toHaveCount(1, { timeout: LIVE_TIMEOUT });
});

test("[IN-03] A posts an internal file and B's open view shows the file bubble live @reactivity", async ({
    world,
    actors,
}) => {
    const target = await actors.a.api.internalCreate(["b"]);
    await actors.b.gotoInternal(target.id);
    await waitForThread(actors.b, actors.a.name);
    await actors.a.gotoInternal(target.id);
    await waitForThread(actors.a, actors.b.name);
    const fileName = `in03-${world.suffix}.png`;
    await actors.a.ui.composerFileInput().setInputFiles({
        name: fileName,
        mimeType: "image/png",
        buffer: PNG_1X1,
    });
    await actors.a.ui.composerSendButton().click();
    await expect(
        actors.b.ui.internalThread().locator(".poph-conv-msg__file-name", { hasText: fileName }),
    ).toBeVisible({ timeout: LIVE_TIMEOUT });
});

test(
    "[IN-04] B reads an internal conversation and B's other list clears unread while A stays unchanged @reactivity",
    { annotation: { type: "issue", description: "new" } },
    async ({ world, actors }) => {
        test.fail();
        const target = await actors.a.api.internalCreate(["b"]);
        const text = `IN-04 message ${world.suffix}`;
        const message = await actors.a.api.internalPost(target.id, text);
        const bList = await actors.b.newContext();
        await bList.gotoInternal();
        await waitForInternalList(bList);
        await expect(bList.ui.internalRow(actors.a.name)).toBeVisible({ timeout: SETUP_TIMEOUT });
        await expect(bList.ui.internalRowUnread(actors.a.name)).toHaveText("1", {
            timeout: SETUP_TIMEOUT,
        });
        await actors.a.gotoInternal();
        await waitForInternalList(actors.a);
        await expect(actors.a.ui.internalRow(actors.b.name)).toBeVisible({ timeout: SETUP_TIMEOUT });
        await expect(actors.a.ui.internalRowPreview(actors.b.name)).toContainText(text, {
            timeout: SETUP_TIMEOUT,
        });
        await expect(actors.a.ui.internalRowUnread(actors.b.name)).toHaveCount(0);
        const aRecorder = await actors.a.createRecorder();
        const bRecorder = await actors.b.createRecorder();
        const refresh = actors.a.page
            .waitForResponse(
                (response) =>
                    response.request().method() === "GET" &&
                    response.url().includes("/internal-conversations?"),
                { timeout: LIVE_TIMEOUT },
            )
            .catch(() => null);
        await actors.b.api.internalRead(target.id, message.id);
        const [unreadFailure, refreshResponse] = await Promise.all([
            captureFailure(() =>
                expect(bList.ui.internalRowUnread(actors.a.name)).toHaveCount(0, {
                    timeout: LIVE_TIMEOUT,
                }),
            ),
            refresh,
        ]);
        const evidence = `B recorder ${eventsFor(bRecorder, target.id)}; A recorder ${eventsFor(aRecorder, target.id)}; A refresh=${refreshResponse === null ? "none" : String(refreshResponse.status())}`;
        test.info().annotations.push({ type: "recorder", description: evidence });
        if (unreadFailure !== null) {
            throw new Error(
                `B's other list expected to clear unread live:\n${unreadFailure}\n${evidence}`,
            );
        }
        await expect(bList.ui.internalRow(actors.a.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
        await expect(actors.a.ui.internalRow(actors.b.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
        await expect(actors.a.ui.internalRowPreview(actors.b.name)).toContainText(text, {
            timeout: LIVE_TIMEOUT,
        });
        await expect(actors.a.ui.internalRowUnread(actors.b.name)).toHaveCount(0, {
            timeout: LIVE_TIMEOUT,
        });
    },
);

test("[IN-05] A creates an internal group and both B and C see it live @reactivity", async ({
    world,
    actors,
}) => {
    await actors.b.gotoInternal();
    await waitForEmptyList(actors.b);
    await actors.c.gotoInternal();
    await waitForEmptyList(actors.c);
    const title = `IN-05 Group ${world.suffix}`;
    await actors.a.api.internalCreate(["b", "c"], { title });
    await expect(actors.b.ui.internalRow(title)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(actors.b.ui.internalRowName(title)).toHaveText(title, { timeout: LIVE_TIMEOUT });
    await expect(actors.c.ui.internalRow(title)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(actors.c.ui.internalRowName(title)).toHaveText(title, { timeout: LIVE_TIMEOUT });
});

test("[IN-06] A adds M to the internal group and M's list and B's view update live @reactivity", async ({
    world,
    actors,
}) => {
    const title = `IN-06 Group ${world.suffix}`;
    const group = await actors.a.api.internalCreate(["b", "c"], { title });
    await actors.m.gotoInternal();
    await waitForEmptyList(actors.m);
    await actors.b.gotoInternal(group.id);
    await waitForThread(actors.b, title);
    await actors.a.api.internalAdd(group.id, ["m"]);
    const line = t("internal.systemAddedParticipant", {
        actor: actors.a.name,
        member: actors.m.name,
    });
    await expect(actors.b.ui.internalSystemLine(line)).toBeVisible({ timeout: LIVE_TIMEOUT });
    await expect(actors.m.ui.internalRow(title)).toBeVisible({ timeout: LIVE_TIMEOUT });
});

test(
    "[IN-07] A removes C from the internal group and C loses the conversation live while B sees the system line @reactivity",
    { annotation: { type: "issue", description: "H3" } },
    async ({ world, actors }) => {
        test.fail();
        const title = `IN-07 Group ${world.suffix}`;
        const group = await actors.a.api.internalCreate(["b", "c"], { title });
        const cRecorder = await actors.c.createRecorder();
        const bRecorder = await actors.b.createRecorder();
        await actors.c.gotoInternal(group.id);
        await waitForThread(actors.c, title);
        await expect(actors.c.ui.internalRow(title)).toBeVisible({ timeout: SETUP_TIMEOUT });
        await actors.b.gotoInternal(group.id);
        await waitForThread(actors.b, title);
        await actors.a.api.internalRemove(group.id, "c");
        const line = t("internal.systemRemovedParticipant", {
            actor: actors.a.name,
            member: actors.c.name,
        });
        await expect(actors.b.ui.internalSystemLine(line)).toBeVisible({ timeout: LIVE_TIMEOUT });
        const [listFailure, viewFailure] = await Promise.all([
            captureFailure(() =>
                expect(actors.c.ui.internalRow(title)).toHaveCount(0, { timeout: LIVE_TIMEOUT }),
            ),
            captureFailure(() =>
                expect(actors.c.ui.internalUnavailable()).toBeVisible({ timeout: LIVE_TIMEOUT }),
            ),
        ]);
        const evidence = `C recorder ${eventsFor(cRecorder, group.id)}; B recorder ${eventsFor(bRecorder, group.id)}`;
        test.info().annotations.push({ type: "recorder", description: evidence });
        if (listFailure !== null || viewFailure !== null) {
            throw new Error(
                `C expected to lose the group live:\nlist: ${listFailure ?? "ok"}\nview: ${viewFailure ?? "ok"}\n${evidence}`,
            );
        }
    },
);

test(
    "[IN-08] B leaves the internal group and B's other list drops it live while A sees the system line @reactivity",
    { annotation: { type: "issue", description: "H3" } },
    async ({ world, actors }) => {
        test.fail();
        const title = `IN-08 Group ${world.suffix}`;
        const group = await actors.a.api.internalCreate(["b", "c"], { title });
        const aRecorder = await actors.a.createRecorder();
        const bRecorder = await actors.b.createRecorder();
        await actors.a.gotoInternal(group.id);
        await waitForThread(actors.a, title);
        const bList = await actors.b.newContext();
        await bList.gotoInternal();
        await waitForInternalList(bList);
        await expect(bList.ui.internalRow(title)).toBeVisible({ timeout: SETUP_TIMEOUT });
        await actors.b.api.internalLeave(group.id);
        const line = t("internal.systemLeftGroup", { member: actors.b.name });
        await expect(actors.a.ui.internalSystemLine(line)).toBeVisible({ timeout: LIVE_TIMEOUT });
        const listFailure = await captureFailure(() =>
            expect(bList.ui.internalRow(title)).toHaveCount(0, { timeout: LIVE_TIMEOUT }),
        );
        const evidence = `B recorder ${eventsFor(bRecorder, group.id)}; A recorder ${eventsFor(aRecorder, group.id)}`;
        test.info().annotations.push({ type: "recorder", description: evidence });
        if (listFailure !== null) {
            throw new Error(
                `B expected to lose the group live in the other tab:\nlist: ${listFailure}\n${evidence}`,
            );
        }
    },
);

test("[IN-09] Internal group messages stay invisible to C in the event stream and the list @reactivity", async ({
    world,
    actors,
}) => {
    const title = `IN-09 Group ${world.suffix}`;
    const cRecorder = await actors.c.createRecorder();
    await actors.c.gotoInternal();
    await waitForEmptyList(actors.c);
    const group = await actors.a.api.internalCreate(["b", "m"], { title });
    const first = await actors.a.api.internalPost(group.id, `IN-09 first ${world.suffix}`);
    const second = await actors.a.api.internalPost(group.id, `IN-09 second ${world.suffix}`);
    await cRecorder.noEvent((event) => event.conversation_id === group.id, 1_500);
    await expect(actors.c.ui.internalRow(title)).toHaveCount(0);
    await expect(actors.c.ui.internalRows()).toHaveCount(0);
    expect(first.id).not.toBe("");
    expect(second.id).not.toBe("");
});

test("[IN-10] Internal message to A leaves A's external counters and external list unchanged @reactivity", async ({
    world,
    actors,
}) => {
    const contact = world.contact("c1");
    await world.inbound("w2", contact, { text: `IN-10 external ${world.suffix}` });
    const aRecorder = await actors.a.createRecorder();
    await actors.a.gotoInbox();
    await expect(actors.a.ui.listRegion()).toBeVisible({ timeout: SETUP_TIMEOUT });
    await expect(actors.a.ui.row(contact.name)).toBeVisible({ timeout: SETUP_TIMEOUT });
    await expect(actors.a.ui.rows()).toHaveCount(1, { timeout: SETUP_TIMEOUT });
    const shellInbox = actors.a.ui.shellInboxCount();
    await expect(shellInbox).toBeVisible({ timeout: SETUP_TIMEOUT });
    const baselineInbox = ((await shellInbox.textContent()) ?? "").trim();
    const department = world.departments.d1.name;
    const shellDepartment = actors.a.ui.shellDepartmentCount(department);
    await expect(shellDepartment).toBeVisible({ timeout: SETUP_TIMEOUT });
    const baselineDepartment = ((await shellDepartment.textContent()) ?? "").trim();
    const internal = await actors.b.api.internalCreate(["a"]);
    const message = await actors.b.api.internalPost(internal.id, `IN-10 internal ${world.suffix}`);
    await aRecorder.waitFor(
        "message.created",
        (event) => event.conversation_id === internal.id && event.payload.channel === "internal",
        LIVE_TIMEOUT,
    );
    await actors.a.page.waitForTimeout(1_200);
    await expect(actors.a.ui.shellInboxCount()).toHaveText(baselineInbox, { timeout: LIVE_TIMEOUT });
    await expect(actors.a.ui.shellDepartmentCount(department)).toHaveText(baselineDepartment, {
        timeout: LIVE_TIMEOUT,
    });
    await expect(actors.a.ui.rows()).toHaveCount(1, { timeout: LIVE_TIMEOUT });
    await expect(actors.a.ui.row(contact.name)).toBeVisible({ timeout: LIVE_TIMEOUT });
    expect(message.id).not.toBe("");
});
