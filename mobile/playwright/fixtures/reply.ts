import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page, TestInfo } from "@playwright/test";
import { expect, installAuthRoutes } from "./app";
import { e2eOutDir, readRunJson, type RuntimeRun } from "../../../console/playwright/fixtures/bridge";
import type { IdentityClient, SinkClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ActorKey,
    type ConversationRecord,
    type InboundResult,
    type LineKey,
    type MessageRecord,
    type OrgKey,
    type ReactivityActorData,
    type ReactivityContact,
    type ReactivityOrg,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

export const LOAD_TIMEOUT = 30_000;
export const LIVE_TIMEOUT = 30_000;
export const BADGE_TIMEOUT = 20_000;
export const OUTBOUND_TIMEOUT = 60_000;
export const THUMB_BASE64 = "/9j/4AAQSkZJRgAB";
export const LONG_QUOTED_TEXT =
    "Good afternoon! I set aside the three options you asked about: the blue 1.2 litre coffee maker, the black one with a grinder and the compact one for two cups. They all carry a one year warranty and delivery in the same city is free above 250.";

const ASSETS_DIR = join(
    dirname(fileURLToPath(import.meta.url)),
    "..",
    "..",
    "..",
    "console",
    "playwright",
    "assets",
);

export function assetBytes(name: string): Buffer {
    return readFileSync(join(ASSETS_DIR, name));
}

export type Theme = "dark" | "light";

export type ReplyWorldSetup = {
    world: ReactivityWorld;
    run: RuntimeRun;
    org: ReactivityOrg;
    actor: ReactivityActorData;
    theme: Theme;
};

export function projectTheme(projectName: string): Theme {
    return projectName === "mobile-light" ? "light" : "dark";
}

export async function setupReplyWorld(
    page: Page,
    harness: { baseUrl: string; globalToken: string },
    api: ApiClient,
    identity: IdentityClient,
    projectName: string,
    options: { actorKey?: ActorKey; orgKey?: OrgKey; theme?: Theme } = {},
): Promise<ReplyWorldSetup> {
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
    const org = world.orgs[options.orgKey ?? "x"];
    const actor = world.actors[options.actorKey ?? "b"];
    const theme = options.theme ?? projectTheme(projectName);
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
    return { world, run, org, actor, theme };
}

export async function waitForConversation(
    world: ReactivityWorld,
    contact: ReactivityContact,
    line: LineKey = "w2",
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
    if (found === null) {
        throw new Error("conversation was not created");
    }
    return found;
}

export async function expectTheme(page: Page, theme: Theme): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(theme);
}

export async function openConversation(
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

export async function openInbox(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
): Promise<void> {
    await openMobile("/");
    await expect(page).toHaveURL(new RegExp(`/orgs/${orgId}/inbox`), {
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("inbox-screen")).toBeVisible({ timeout: LOAD_TIMEOUT });
}

export async function openInternalThreadLink(
    page: Page,
    openMobile: (path?: string) => Promise<void>,
    orgId: string,
    conversationId: string,
): Promise<void> {
    await openMobile(
        `/orgs/${encodeURIComponent(orgId)}/internal/${encodeURIComponent(conversationId)}`,
    );
    await expect(page.getByTestId("internal-thread-screen")).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId("internal-composer")).toBeVisible();
}

export async function pollMessages(
    world: ReactivityWorld,
    conversationId: string,
    predicate: (items: MessageRecord[]) => boolean,
    actor: ActorKey = "b",
): Promise<MessageRecord[]> {
    let found: MessageRecord[] = [];
    await expect
        .poll(
            async () => {
                try {
                    found = await world.actions.messages(actor, conversationId);
                } catch {
                    return false;
                }
                return predicate(found);
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return found;
}

export async function waitForMessageByText(
    world: ReactivityWorld,
    conversationId: string,
    text: string,
    actor: ActorKey = "b",
): Promise<MessageRecord> {
    const items = await pollMessages(
        world,
        conversationId,
        (list) => list.some((item) => item.text === text),
        actor,
    );
    const found = items.find((item) => item.text === text);
    if (found === undefined) {
        throw new Error(`message not found: ${text}`);
    }
    return found;
}

export async function waitForOutboundText(
    sink: SinkClient,
    instance: string,
    marker: string,
): Promise<Record<string, unknown>> {
    let found: Record<string, unknown> | undefined;
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                found = records.find(
                    (record) => record.kind === "sendText" && (record.text ?? "").includes(marker),
                ) as unknown as Record<string, unknown> | undefined;
                return found !== undefined;
            },
            { timeout: OUTBOUND_TIMEOUT },
        )
        .toBe(true);
    return found as Record<string, unknown>;
}

export async function waitForOutboundMedia(
    sink: SinkClient,
    instance: string,
    fileName: string,
): Promise<Record<string, unknown>> {
    let found: Record<string, unknown> | undefined;
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                found = records.find(
                    (record) => record.kind === "sendMedia" && record.fileName === fileName,
                ) as unknown as Record<string, unknown> | undefined;
                return found !== undefined;
            },
            { timeout: OUTBOUND_TIMEOUT },
        )
        .toBe(true);
    return found as Record<string, unknown>;
}

export function quotedOf(record: Record<string, unknown>): Record<string, unknown> | null {
    if (record["quoted"] !== undefined && record["quoted"] !== null) {
        return record["quoted"] as Record<string, unknown>;
    }
    const body = record["body"];
    if (body !== null && typeof body === "object" && !Array.isArray(body)) {
        const nested = (body as Record<string, unknown>)["quoted"];
        if (nested !== null && typeof nested === "object" && !Array.isArray(nested)) {
            return nested as Record<string, unknown>;
        }
    }
    const fields = record["formFields"];
    if (fields !== null && typeof fields === "object" && !Array.isArray(fields)) {
        const root: Record<string, unknown> = {};
        for (const [name, value] of Object.entries(fields as Record<string, string>)) {
            const segments = name.match(/[^[\]]+/g);
            if (segments === null || segments[0] !== "quoted" || segments.length < 2) {
                continue;
            }
            let cursor = root;
            for (let index = 1; index < segments.length - 1; index += 1) {
                const key = segments[index] ?? "";
                const next = cursor[key];
                if (next === null || typeof next !== "object" || Array.isArray(next)) {
                    cursor[key] = {};
                }
                cursor = cursor[key] as Record<string, unknown>;
            }
            cursor[segments[segments.length - 1] ?? ""] = value;
        }
        if (Object.keys(root).length > 0) {
            return root;
        }
    }
    return null;
}

export async function expectValidQuoted(
    sink: SinkClient,
    instance: string,
    record: Record<string, unknown>,
    expected: { id: string; remoteJid: string; participant?: string },
): Promise<void> {
    await expect
        .poll(() => quotedOf(record), { timeout: 15_000 })
        .not.toBeNull();
    const quoted = quotedOf(record) as Record<string, unknown>;
    const key = quoted["key"] as Record<string, unknown> | undefined;
    expect(key?.["id"]).toBe(expected.id);
    expect(key?.["remoteJid"]).toBe(expected.remoteJid);
    if (expected.participant !== undefined) {
        expect(key?.["participant"]).toBe(expected.participant);
    }
    const message = quoted["message"];
    expect(message !== null && typeof message === "object" && !Array.isArray(message)).toBe(true);
    expect(Object.keys(message as Record<string, unknown>).length).toBeGreaterThan(0);
    expect("fromMe" in quoted).toBe(false);
    expect("fromMe" in (key ?? {})).toBe(false);
    const records = await sink.outbound(instance);
    expect(records.length).toBeGreaterThan(0);
}

export type QuotePayload = {
    stanzaId: string;
    participant?: string;
    participantAlt?: string;
    remoteJid?: string;
    remoteJidAlt?: string;
    fromMe?: boolean;
    quotedMessage?: Record<string, unknown>;
};

export type ReplyWebhookOptions = {
    sink: SinkClient;
    instance: string;
    id: string;
    jid: string;
    pushName?: string;
    fromMe?: boolean;
    text: string;
    quote: QuotePayload;
    timestampSeconds?: number;
};

export async function deliverReplyWebhook(options: ReplyWebhookOptions): Promise<void> {
    const capture = await options.sink.webhook(options.instance);
    if (capture.url === "") {
        throw new Error(`no webhook captured for instance ${options.instance}`);
    }
    const contextInfo: Record<string, unknown> = {
        stanzaId: options.quote.stanzaId,
    };
    if (options.quote.participant !== undefined) {
        contextInfo["participant"] = options.quote.participant;
    }
    if (options.quote.participantAlt !== undefined) {
        contextInfo["participantAlt"] = options.quote.participantAlt;
    }
    if (options.quote.remoteJid !== undefined) {
        contextInfo["remoteJid"] = options.quote.remoteJid;
    }
    if (options.quote.remoteJidAlt !== undefined) {
        contextInfo["remoteJidAlt"] = options.quote.remoteJidAlt;
    }
    if (options.quote.fromMe !== undefined) {
        contextInfo["fromMe"] = options.quote.fromMe;
    }
    if (options.quote.quotedMessage !== undefined) {
        contextInfo["quotedMessage"] = options.quote.quotedMessage;
    }
    const data: Record<string, unknown> = {
        key: {
            id: options.id,
            remoteJid: options.jid,
            fromMe: options.fromMe ?? false,
        },
        messageType: "conversation",
        message: { conversation: options.text },
        messageTimestamp: options.timestampSeconds ?? Math.floor(Date.now() / 1000),
        contextInfo,
    };
    if (options.pushName !== undefined) {
        data["pushName"] = options.pushName;
    }
    const response = await fetch(capture.url, {
        method: "POST",
        headers: { "content-type": "application/json", ...capture.headers },
        body: JSON.stringify({ event: "messages.upsert", instance: options.instance, data }),
        signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) {
        throw new Error(`reply webhook answered ${response.status}`);
    }
}

export async function inboundReply(
    world: ReactivityWorld,
    sink: SinkClient,
    line: LineKey,
    contact: ReactivityContact,
    options: {
        id: string;
        text: string;
        quote: QuotePayload;
        fromMe?: boolean;
        pushName?: string;
    },
): Promise<InboundResult> {
    const integration = world.integrations[line];
    const jid = contact.jid;
    await deliverReplyWebhook({
        sink,
        instance: integration.instance,
        id: options.id,
        jid,
        pushName: options.pushName ?? contact.name,
        fromMe: options.fromMe,
        text: options.text,
        quote: options.quote,
    });
    return { id: options.id, jid, line, contact: contact.key };
}

export async function uploadInternalFileDirect(input: {
    baseUrl: string;
    token: string;
    orgId: string;
    conversationId: string;
    bytes: Buffer;
    name: string;
    mime: string;
    caption?: string;
    replyToMessageId?: string;
    clientMessageId?: string;
}): Promise<Record<string, unknown>> {
    const form = new FormData();
    form.append("file", new Blob([new Uint8Array(input.bytes)], { type: input.mime }), input.name);
    form.append("client_message_id", input.clientMessageId ?? `rpl18-${Date.now()}-${Math.random()}`);
    if (input.caption !== undefined && input.caption !== "") {
        form.append("caption", input.caption);
    }
    if (input.replyToMessageId !== undefined && input.replyToMessageId !== "") {
        form.append("reply_to_message_id", input.replyToMessageId);
    }
    const response = await fetch(
        `${input.baseUrl.replace(/\/+$/, "")}/admin/v1/orgs/${encodeURIComponent(input.orgId)}/internal-conversations/${encodeURIComponent(input.conversationId)}/files`,
        {
            method: "POST",
            headers: { authorization: `Bearer ${input.token}` },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    if (!response.ok) {
        throw new Error(`internal upload answered HTTP ${response.status}: ${text}`);
    }
    return JSON.parse(text) as Record<string, unknown>;
}

export async function postInternalReplyDirect(input: {
    baseUrl: string;
    token: string;
    orgId: string;
    conversationId: string;
    text: string;
    replyToMessageId?: string;
}): Promise<Record<string, unknown>> {
    const body: Record<string, unknown> = { text: input.text };
    if (input.replyToMessageId !== undefined && input.replyToMessageId !== "") {
        body["reply_to_message_id"] = input.replyToMessageId;
    }
    const response = await fetch(
        `${input.baseUrl.replace(/\/+$/, "")}/admin/v1/orgs/${encodeURIComponent(input.orgId)}/internal-conversations/${encodeURIComponent(input.conversationId)}/messages`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${input.token}`,
                "content-type": "application/json",
                accept: "application/json",
            },
            body: JSON.stringify(body),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const text = await response.text();
    if (!response.ok) {
        throw new Error(`internal message answered HTTP ${response.status}: ${text}`);
    }
    return JSON.parse(text) as Record<string, unknown>;
}

export async function fetchAllInternalMessages(
    baseUrl: string,
    token: string,
    orgId: string,
    conversationId: string,
): Promise<Array<Record<string, unknown>>> {
    const items: Array<Record<string, unknown>> = [];
    let cursor: string | null = null;
    for (let page = 0; page < 30; page += 1) {
        const query = cursor === null ? "?limit=200" : `?limit=200&cursor=${encodeURIComponent(cursor)}`;
        const response = await fetch(
            `${baseUrl.replace(/\/+$/, "")}/admin/v1/orgs/${encodeURIComponent(orgId)}/internal-conversations/${encodeURIComponent(conversationId)}/messages${query}`,
            {
                headers: { authorization: `Bearer ${token}`, accept: "application/json" },
                signal: AbortSignal.timeout(60_000),
            },
        );
        const text = await response.text();
        if (!response.ok) {
            throw new Error(`internal messages answered HTTP ${response.status}: ${text}`);
        }
        const body = JSON.parse(text) as {
            items?: Array<Record<string, unknown>>;
            next_cursor?: string | null;
        };
        items.push(...(body.items ?? []));
        cursor = typeof body.next_cursor === "string" && body.next_cursor !== "" ? body.next_cursor : null;
        if (cursor === null) {
            break;
        }
    }
    return items;
}

export async function waitForInternalMessage(
    world: ReactivityWorld,
    conversationId: string,
    predicate: (item: Record<string, unknown>) => boolean,
    actor: ActorKey = "b",
): Promise<Record<string, unknown>> {
    let found: Record<string, unknown> | undefined;
    await expect
        .poll(
            async () => {
                try {
                    const items = await world.actions.internalMessages(actor, conversationId);
                    found = items.find((item) => predicate(item as Record<string, unknown>)) as
                        | Record<string, unknown>
                        | undefined;
                    return found !== undefined;
                } catch {
                    return false;
                }
            },
            { timeout: LOAD_TIMEOUT },
        )
        .toBe(true);
    return found as Record<string, unknown>;
}

export type Point = { x: number; y: number };

async function touchSequence(
    page: Page,
    from: Point,
    to: Point,
    options: { steps?: number; stepDelayMs?: number; holdMs?: number } = {},
): Promise<void> {
    const client = await page.context().newCDPSession(page);
    const steps = options.steps ?? 8;
    const pause = options.stepDelayMs ?? 16;
    try {
        await client.send("Input.dispatchTouchEvent", {
            type: "touchStart",
            touchPoints: [{ x: from.x, y: from.y, id: 1, radiusX: 1, radiusY: 1, force: 1 }],
        });
        for (let index = 1; index <= steps; index += 1) {
            const ratio = index / steps;
            const x = from.x + (to.x - from.x) * ratio;
            const y = from.y + (to.y - from.y) * ratio;
            await client.send("Input.dispatchTouchEvent", {
                type: "touchMove",
                touchPoints: [{ x, y, id: 1, radiusX: 1, radiusY: 1, force: 1 }],
            });
            await page.waitForTimeout(pause);
        }
        if (options.holdMs !== undefined && options.holdMs > 0) {
            await page.waitForTimeout(options.holdMs);
        }
        await client.send("Input.dispatchTouchEvent", {
            type: "touchEnd",
            touchPoints: [],
        });
    } finally {
        await client.detach().catch(() => undefined);
    }
}

export async function touchDrag(
    page: Page,
    from: Point,
    to: Point,
    options: { steps?: number; stepDelayMs?: number; holdMs?: number } = {},
): Promise<void> {
    await touchSequence(page, from, to, options);
}

export async function touchLongPress(
    page: Page,
    point: Point,
    holdMs = 560,
): Promise<void> {
    const client = await page.context().newCDPSession(page);
    try {
        await client.send("Input.dispatchTouchEvent", {
            type: "touchStart",
            touchPoints: [{ x: point.x, y: point.y, id: 1, radiusX: 1, radiusY: 1, force: 1 }],
        });
        await page.waitForTimeout(holdMs);
        await client.send("Input.dispatchTouchEvent", {
            type: "touchEnd",
            touchPoints: [],
        });
    } finally {
        await client.detach().catch(() => undefined);
    }
}

export async function bubbleCenter(
    page: Page,
    testId: string,
): Promise<{ box: { x: number; y: number; width: number; height: number }; point: Point }> {
    const locator = page.getByTestId(testId);
    await expect(locator).toBeVisible({ timeout: LOAD_TIMEOUT });
    await locator.scrollIntoViewIfNeeded().catch(() => undefined);
    const box = await locator.boundingBox();
    if (box === null) {
        throw new Error(`element has no box: ${testId}`);
    }
    return {
        box,
        point: { x: box.x + Math.min(box.width * 0.25, 48), y: box.y + box.height / 2 },
    };
}

export async function attachFiles(
    page: Page,
    attachTestId: string,
    files: Array<{ name: string; mimeType: string; buffer: Buffer }>,
): Promise<void> {
    const button = page.getByTestId(attachTestId);
    await expect(button).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(button).toBeEnabled({ timeout: LOAD_TIMEOUT });
    const chooserPromise = page.waitForEvent("filechooser", { timeout: 10_000 }).catch(() => null);
    await button.click();
    const chooser = await chooserPromise;
    if (chooser !== null) {
        await chooser.setFiles(files);
        return;
    }
    const input = page.locator("input[type='file']").last();
    await input.setInputFiles(files);
}

export async function captureScreenshot(
    page: Page,
    testInfo: TestInfo,
    name: string,
): Promise<void> {
    const path = testInfo.outputPath(name);
    const body = await page.screenshot({ path });
    await testInfo.attach(name, { body, contentType: "image/png" });
}
