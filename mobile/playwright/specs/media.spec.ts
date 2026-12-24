import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, installAuthRoutes, test } from "../fixtures/app";
import { e2eOutDir, readRunJson } from "../../../console/playwright/fixtures/bridge";
import type { IdentityClient } from "../../../console/playwright/fixtures/index";
import type { ApiClient } from "../../../console/playwright/harness/api";
import {
    createReactivityWorld,
    type ConversationRecord,
    type ReactivityContact,
    type ReactivityWorld,
} from "../../../console/playwright/harness/reactivity-seed";

const LOAD_TIMEOUT = 30_000;

interface WorldSetup {
    world: ReactivityWorld;
    org: { id: string; name: string; tenant: string };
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
    return { world, org, theme };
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

function wavBytes(seconds: number, fillByte: number): Buffer {
    const sampleRate = 8000;
    const samples = sampleRate * seconds;
    const data = Buffer.alloc(samples, fillByte);
    const header = Buffer.alloc(44);
    header.write("RIFF", 0, "ascii");
    header.writeUInt32LE(36 + samples, 4);
    header.write("WAVE", 8, "ascii");
    header.write("fmt ", 12, "ascii");
    header.writeUInt32LE(16, 16);
    header.writeUInt16LE(1, 20);
    header.writeUInt16LE(1, 22);
    header.writeUInt32LE(sampleRate, 24);
    header.writeUInt32LE(sampleRate, 28);
    header.writeUInt16LE(1, 32);
    header.writeUInt16LE(8, 34);
    header.write("data", 36, "ascii");
    header.writeUInt32LE(samples, 40);
    return Buffer.concat([header, data]);
}

interface AttachmentJson {
    name: string | null;
    media_state?: string | null;
    kind?: string | null;
    transcription_status?: string | null;
    transcription_text?: string | null;
}

async function waitForAttachment(
    harness: { baseUrl: string; globalToken: string },
    orgId: string,
    conversationId: string,
    name: string,
    ready: (attachment: AttachmentJson) => boolean,
): Promise<AttachmentJson> {
    let found: AttachmentJson | null = null;
    await expect
        .poll(
            async () => {
                const response = await fetch(
                    `${harness.baseUrl}/admin/v1/orgs/${orgId}/conversations/${conversationId}/messages?limit=200`,
                    { headers: { authorization: `Bearer ${harness.globalToken}` } },
                );
                if (!response.ok) return false;
                const body = (await response.json()) as {
                    items: Array<{ attachments: AttachmentJson[] | null }>;
                };
                for (const message of body.items) {
                    for (const attachment of message.attachments ?? []) {
                        if (attachment.name === name && ready(attachment)) {
                            found = attachment;
                            return true;
                        }
                    }
                }
                return false;
            },
            { timeout: 90_000 },
        )
        .toBe(true);
    if (found === null) throw new Error(`attachment ${name} never matched`);
    return found;
}

test("[MOB-01] inbound voice audio shows player and transcription, document and image show cards", async (
    { page, harness, api, identity, openMobile, sink, transcription },
    testInfo,
) => {
    const { world, org, theme } = await setupWorld(page, harness, api, identity, testInfo.project.name);
    const contact = world.addContact(`MOB Media ${world.suffix}`);
    await world.inbound("w2", contact, {
        text: `mob01 open ${world.suffix}`,
        id: `mob01-open-${world.suffix}`,
    });
    const conversation = await waitForConversation(world, contact, "w2");
    const instance = world.integrations.w2.instance;
    await transcription.reset();

    const voiceWav = wavBytes(3, 128);
    await sink.inbound.audio(instance, {
        id: `mob01-voice-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        fileName: "voice-note.wav",
        mimetype: "audio/wav",
        bytes: voiceWav,
        seconds: 3,
        voice: true,
    });
    const voice = await waitForAttachment(
        harness,
        org.id,
        conversation.id,
        "voice-note.wav",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
    );
    expect(voice.kind).toBe("audio");
    expect(voice.transcription_text).toContain(`${voiceWav.length} bytes`);

    await world.inbound("w2", contact, {
        document: { fileName: "statement.pdf", mimetype: "application/pdf" },
        id: `mob01-doc-${world.suffix}`,
    });
    const jpgBytes = readFileSync(
        join(
            dirname(fileURLToPath(import.meta.url)),
            "..",
            "..",
            "..",
            "console",
            "playwright",
            "assets",
            "tiny.jpg",
        ),
    );
    await sink.inbound.image(instance, {
        id: `mob01-img-${world.suffix}`,
        jid: contact.jid,
        pushName: contact.name,
        fileName: "photo.jpg",
        mimetype: "image/jpeg",
        bytes: jpgBytes,
    });
    await waitForAttachment(harness, org.id, conversation.id, "photo.jpg", (a) => a.media_state === "ready");
    await waitForAttachment(harness, org.id, conversation.id, "statement.pdf", (a) => a.media_state === "ready");

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(`mob01 open ${world.suffix}`)).toBeVisible({ timeout: LOAD_TIMEOUT });

    const audioSection = page.getByTestId(/attachment-audio-section-/).first();
    await expect(audioSection).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(page.getByTestId(/audio-transcript-text-/).first()).toContainText(
        `${voiceWav.length} bytes`,
        { timeout: LOAD_TIMEOUT },
    );
    await expect(page.getByTestId(/audio-toggle-/).first()).toBeVisible({ timeout: LOAD_TIMEOUT });

    await expect(page.getByTestId(/attachment-name-/).filter({ hasText: "statement.pdf" }).first()).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
    await expect(page.getByTestId(/attachment-image-button-/).first()).toBeVisible({
        timeout: LOAD_TIMEOUT,
    });
});

test("[MOB-02] outbound audio attachment is picked, queued, sent and reaches the channel stub", async (
    { page, harness, api, identity, openMobile, sink },
    testInfo,
) => {
    const { world, org, theme } = await setupWorld(page, harness, api, identity, testInfo.project.name);
    const contact = world.addContact(`MOB Send ${world.suffix}`);
    await world.inbound("w2", contact, {
        text: `mob02 open ${world.suffix}`,
        id: `mob02-open-${world.suffix}`,
    });
    const conversation = await waitForConversation(world, contact, "w2");
    const instance = world.integrations.w2.instance;

    await openConversation(page, openMobile, org.id, conversation.id);
    await expectTheme(page, theme);
    await expect(page.getByText(`mob02 open ${world.suffix}`)).toBeVisible({ timeout: LOAD_TIMEOUT });

    const mp3Bytes = Buffer.concat([Buffer.from("ID3", "ascii"), Buffer.alloc(8192, 11)]);
    const attachButton = page.getByTestId("conversation-composer-attach");
    await expect(attachButton).toBeVisible({ timeout: LOAD_TIMEOUT });
    await expect(attachButton).toBeEnabled({ timeout: LOAD_TIMEOUT });
    const chooserPromise = page.waitForEvent("filechooser", { timeout: 15_000 }).catch(() => null);
    await attachButton.click();
    const chooser = await chooserPromise;
    if (chooser !== null) {
        await chooser.setFiles([{ name: "outgoing.mp3", mimeType: "audio/mpeg", buffer: mp3Bytes }]);
    } else {
        const input = page.locator("input[type='file']").first();
        await input.setInputFiles([{ name: "outgoing.mp3", mimeType: "audio/mpeg", buffer: mp3Bytes }]);
    }
    await expect(page.getByText("outgoing.mp3").first()).toBeVisible({ timeout: LOAD_TIMEOUT });

    await page.getByTestId("conversation-composer-send").click();
    await expect
        .poll(
            async () => {
                const records = await sink.outbound(instance);
                return records.some(
                    (record) => record.kind === "sendMedia" && record.fileName === "outgoing.mp3",
                );
            },
            { timeout: 60_000 },
        )
        .toBe(true);
    const outbound = await sink.outbound(instance);
    const record = outbound.find(
        (item) => item.kind === "sendMedia" && item.fileName === "outgoing.mp3",
    );
    expect(record?.mediatype).toBe("audio");
    await waitForAttachment(harness, org.id, conversation.id, "outgoing.mp3", (a) => a.media_state === "ready");
});
