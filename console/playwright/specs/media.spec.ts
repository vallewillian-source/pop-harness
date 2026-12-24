import { randomBytes, randomUUID } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";
import { expect, test, type E2eHarness, type E2eOrg, type SinkClient, uniquePart } from "../fixtures";
import {
    createAgent,
    createDepartment,
    createIntegration,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import { tPt } from "../fixtures/i18n";
import { InboxPage } from "../pages/inbox";
import { WhatsappConversationPage } from "../pages/inbox-whatsapp";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");
const JPG_BYTES = readFileSync(join(ASSETS_DIR, "tiny.jpg"));
const WEBP_BYTES = readFileSync(join(ASSETS_DIR, "tiny.webp"));
const PLAIN_PDF_BYTES = readFileSync(join(ASSETS_DIR, "plain-text.pdf"));
const GHOSTSCRIPT_PDF_BYTES = readFileSync(join(ASSETS_DIR, "ghostscript-lines.pdf"));
const PASSWORD_PDF_BYTES = readFileSync(join(ASSETS_DIR, "password-protected.pdf"));
const SCANNED_PDF_BYTES = readFileSync(join(ASSETS_DIR, "scanned-page.pdf"));
const OPERATOR_ACTOR = "user:usr_e2e_operator";
const LIMIT_BYTES = 104_857_600;

interface SeededChannel {
    instance: string;
    jid: string;
    contactName: string;
}

interface AttachmentJson {
    id: string;
    name: string | null;
    mime: string | null;
    size_bytes: number | null;
    media_state?: string | null;
    media_reason?: string | null;
    kind?: string | null;
    voice?: boolean;
    forwarded?: boolean;
    dangerous?: boolean;
    duration_ms?: number | null;
    extraction_status?: string | null;
    extraction_reason?: string | null;
    transcription_status?: string | null;
    transcription_text?: string | null;
}

interface MessageJson {
    id: string;
    text: string | null;
    attachments: AttachmentJson[] | null;
}

async function listConversations(org: E2eOrg): Promise<Array<JsonRecord & { id: string }>> {
    const page = await org.api.request<{ items: Array<JsonRecord & { id: string }> }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations?limit=200`,
        org.token,
    );
    return page.items;
}

async function seedWhatsAppChannel(
    org: E2eOrg,
    harness: E2eHarness,
    sink: SinkClient,
): Promise<SeededChannel> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Media Dept ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [OPERATOR_ACTOR]);
    const agent = await createAgent(org.api, org.token, org.id, {
        name: `Media Agent ${suffix}`,
        slug: `e2e-media-${suffix}`,
        departmentId: department.id,
    });
    const instance = `e2e-media-${suffix}`;
    const integration = await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const version = typeof integration.version === "number" ? integration.version : 1;
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/json",
                "if-match": String(version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    await expect
        .poll(
            async () => {
                const state = await org.api.request<{ connection_state: string }>(
                    "GET",
                    `/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/state`,
                    org.token,
                );
                return state.connection_state;
            },
            { timeout: 60_000 },
        )
        .toBe("connected");
    const digits = randomUUID().replace(/\D/g, "").padEnd(11, "0").slice(0, 11);
    return {
        instance,
        jid: `55${digits}@s.whatsapp.net`,
        contactName: `Media Contact ${suffix}`,
    };
}

async function openConversationViaText(
    org: E2eOrg,
    sink: SinkClient,
    seeded: SeededChannel,
    marker: string,
): Promise<string> {
    const beforeIds = new Set((await listConversations(org)).map((item) => item.id));
    await sink.inbound.text(seeded.instance, {
        id: `media-open-${uniquePart()}`,
        text: marker,
        jid: seeded.jid,
        pushName: seeded.contactName,
    });
    let conversationId = "";
    await expect
        .poll(
            async () => {
                const found = (await listConversations(org)).find((item) => !beforeIds.has(item.id));
                conversationId = found?.id ?? "";
                return found !== undefined;
            },
            { timeout: 60_000 },
        )
        .toBe(true);
    return conversationId;
}

async function fetchMessages(org: E2eOrg, conversationId: string): Promise<MessageJson[]> {
    const page = await org.api.request<{ items: MessageJson[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/conversations/${conversationId}/messages?limit=200`,
        org.token,
    );
    return page.items;
}

async function waitForAttachment(
    org: E2eOrg,
    conversationId: string,
    name: string,
    ready: (attachment: AttachmentJson) => boolean,
    timeout = 90_000,
): Promise<AttachmentJson> {
    let found: AttachmentJson | null = null;
    let lastSeen: AttachmentJson[] = [];
    try {
        await expect
            .poll(
                async () => {
                    const messages = await fetchMessages(org, conversationId);
                    lastSeen = messages.flatMap((message) =>
                        (message.attachments ?? []).filter((attachment) => attachment.name === name),
                    );
                    for (const attachment of lastSeen) {
                        if (ready(attachment)) {
                            found = attachment;
                            return true;
                        }
                    }
                    return false;
                },
                { timeout },
            )
            .toBe(true);
    } catch (error) {
        throw new Error(
            `attachment ${name} never matched; last seen: ${JSON.stringify(lastSeen)}; cause: ${error instanceof Error ? error.message : String(error)}`,
        );
    }
    if (found === null) {
        throw new Error(`attachment ${name} never matched`);
    }
    return found;
}

function crc32(bytes: Uint8Array): number {
    let value = 0xffffffff;
    for (let index = 0; index < bytes.length; index += 1) {
        value = (value ^ (bytes[index] ?? 0)) >>> 0;
        for (let bit = 0; bit < 8; bit += 1) {
            value = (value & 1) !== 0 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
        }
        value = value >>> 0;
    }
    return (value ^ 0xffffffff) >>> 0;
}

function zipStore(entries: Array<[string, Buffer]>): Buffer {
    const parts: Buffer[] = [];
    const central: Buffer[] = [];
    let offset = 0;
    for (const [name, content] of entries) {
        const nameBytes = Buffer.from(name, "utf8");
        const crc = crc32(content);
        const local = Buffer.alloc(30);
        local.writeUInt32LE(0x04034b50, 0);
        local.writeUInt16LE(20, 4);
        local.writeUInt32LE(crc, 14);
        local.writeUInt32LE(content.length, 18);
        local.writeUInt32LE(content.length, 22);
        local.writeUInt16LE(nameBytes.length, 26);
        parts.push(local, nameBytes, content);
        const record = Buffer.alloc(46);
        record.writeUInt32LE(0x02014b50, 0);
        record.writeUInt16LE(20, 4);
        record.writeUInt32LE(crc, 16);
        record.writeUInt32LE(content.length, 20);
        record.writeUInt32LE(content.length, 24);
        record.writeUInt16LE(nameBytes.length, 28);
        record.writeUInt32LE(offset, 42);
        central.push(record, nameBytes);
        offset += local.length + nameBytes.length + content.length;
    }
    const centralBytes = Buffer.concat(central);
    const end = Buffer.alloc(22);
    end.writeUInt32LE(0x06054b50, 0);
    end.writeUInt16LE(entries.length, 8);
    end.writeUInt16LE(entries.length, 10);
    end.writeUInt32LE(centralBytes.length, 12);
    end.writeUInt32LE(offset, 16);
    return Buffer.concat([...parts, centralBytes, end]);
}

function docxBytes(marker: string): Buffer {
    const document = `<?xml version="1.0"?><w:document xmlns:w="urn:x"><w:body><w:p><w:r><w:t>${marker}</w:t></w:r></w:p></w:body></w:document>`;
    return zipStore([
        ["[Content_Types].xml", Buffer.from('<?xml version="1.0"?><Types xmlns="urn:t"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')],
        ["word/document.xml", Buffer.from(document)],
    ]);
}

function odtBytes(marker: string): Buffer {
    const content = `<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p>${marker}</text:p></office:text></office:body></office:document-content>`;
    return zipStore([
        ["mimetype", Buffer.from("application/vnd.oasis.opendocument.text")],
        ["content.xml", Buffer.from(content)],
    ]);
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

function pngChunk(type: string, data: Buffer): Buffer {
    const crcTable = new Uint32Array(256);
    for (let i = 0; i < 256; i += 1) {
        let c = i;
        for (let bit = 0; bit < 8; bit += 1) {
            c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        }
        crcTable[i] = c >>> 0;
    }
    const typeBytes = Buffer.from(type, "ascii");
    let crc = 0xffffffff;
    for (const byte of Buffer.concat([typeBytes, data])) {
        crc = (crcTable[(crc ^ byte) & 0xff] ?? 0) ^ (crc >>> 8);
    }
    crc = (crc ^ 0xffffffff) >>> 0;
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length, 0);
    const crcBytes = Buffer.alloc(4);
    crcBytes.writeUInt32BE(crc, 0);
    return Buffer.concat([length, typeBytes, data, crcBytes]);
}

function rgbaPng(width: number, height: number, noisy: boolean): Buffer {
    const raw = Buffer.alloc((width * 4 + 1) * height);
    for (let y = 0; y < height; y += 1) {
        const row = y * (width * 4 + 1);
        raw[row] = 0;
        for (let x = 0; x < width; x += 1) {
            const offset = row + 1 + x * 4;
            if (noisy) {
                const noise = randomBytes(4);
                noise.copy(raw, offset);
                raw[offset + 3] = 255;
            } else {
                raw[offset] = 30;
                raw[offset + 1] = 120;
                raw[offset + 2] = 200;
                raw[offset + 3] = 128;
            }
        }
    }
    const header = Buffer.alloc(13);
    header.writeUInt32BE(width, 0);
    header.writeUInt32BE(height, 4);
    header[8] = 8;
    header[9] = 6;
    header[10] = 0;
    header[11] = 0;
    header[12] = 0;
    return Buffer.concat([
        Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        pngChunk("IHDR", header),
        pngChunk("IDAT", deflateSync(raw)),
        pngChunk("IEND", Buffer.alloc(0)),
    ]);
}

function bigFilePath(name: string, size: number, fill: number): string {
    const dir = join(tmpdir(), "poph-media-e2e");
    mkdirSync(dir, { recursive: true });
    const path = join(dir, name);
    writeFileSync(path, Buffer.alloc(size, fill));
    return path;
}

function mp4Bytes(): Buffer {
    const ftyp = Buffer.alloc(24);
    ftyp.writeUInt32BE(24, 0);
    ftyp.write("ftyp", 4, "ascii");
    ftyp.write("isom", 8, "ascii");
    ftyp.writeUInt32BE(512, 12);
    ftyp.write("isomiso2", 16, "ascii");
    return ftyp;
}

test("[MED-01] inbound documents of every kind are stored and shown, unreadable ones keep the file @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med01 open ${suffix}`);

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(`med01 open ${suffix}`, 30_000);

    const inbox = new InboxPage(operatorPage, harness.baseUrl);
    await inbox.goto(org.id);

    const exeBytes = Buffer.concat([Buffer.from("MZ", "ascii"), Buffer.alloc(512, 0x90)]);
    const damagedBytes = Buffer.from("%PDF-1.4\n1 0 obj\n<< broken");
    const cases: Array<{
        name: string;
        bytes: Buffer;
        mime: string;
        extraction?: string;
        reason?: string;
        dangerous?: boolean;
    }> = [
        { name: "plain.pdf", bytes: PLAIN_PDF_BYTES, mime: "application/pdf", extraction: "ok" },
        { name: "ghost-lines.pdf", bytes: GHOSTSCRIPT_PDF_BYTES, mime: "application/pdf", extraction: "ok" },
        { name: "locked.pdf", bytes: PASSWORD_PDF_BYTES, mime: "application/pdf", extraction: "failed", reason: "password" },
        { name: "damaged.pdf", bytes: damagedBytes, mime: "application/pdf" },
        { name: "scan.pdf", bytes: SCANNED_PDF_BYTES, mime: "application/pdf" },
        { name: "notes.docx", bytes: docxBytes(`docx marker ${suffix}`), mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document" },
        { name: "letter.odt", bytes: odtBytes(`odt marker ${suffix}`), mime: "application/vnd.oasis.opendocument.text" },
        { name: "table.csv", bytes: Buffer.from(`name,value\nmedia,${suffix}\n`), mime: "text/csv", extraction: "ok" },
        { name: "readme.txt", bytes: Buffer.from(`plain text ${suffix}\n`), mime: "text/plain", extraction: "ok" },
        { name: "page.html", bytes: Buffer.from(`<html><body><p>html marker ${suffix}</p></body></html>`), mime: "text/html", extraction: "ok" },
        { name: "bundle.zip", bytes: zipStore([["inner.txt", Buffer.from("zip inner text")]]), mime: "application/zip" },
        { name: "program.exe", bytes: exeBytes, mime: "application/x-msdownload", dangerous: true },
    ];
    for (const item of cases) {
        await sink.inbound.document(seeded.instance, {
            id: `med01-${item.name}-${suffix}`,
            jid: seeded.jid,
            fileName: item.name,
            mimetype: item.mime,
            bytes: item.bytes,
        });
        const attachment = await waitForAttachment(org, conversationId, item.name, (candidate) => {
            if (candidate.media_state !== "ready") {
                return false;
            }
            if (item.extraction !== undefined && candidate.extraction_status !== item.extraction) {
                return false;
            }
            if (item.reason !== undefined && candidate.extraction_reason !== item.reason) {
                return false;
            }
            if (item.dangerous !== undefined && candidate.dangerous !== item.dangerous) {
                return false;
            }
            return true;
        });
        expect(attachment.kind, item.name).toBe("document");
        expect(attachment.size_bytes, item.name).toBe(item.bytes.length);
    }

    await conversation.goto(org.id, conversationId);
    for (const item of cases) {
        await expect(conversation.messageText(item.name)).toBeVisible({ timeout: 30_000 });
    }
    await expect(conversation.messageText("This file type can be dangerous")).toBeVisible({
        timeout: 30_000,
    });
    await expect(conversation.historyRegion().getByText("locked.pdf", { exact: false })).toBeVisible({
        timeout: 30_000,
    });
});

test("[MED-02] inbound image, transparent PNG, 12 MB image, video and sticker are stored and shown @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med02 open ${suffix}`);

    await sink.inbound.image(seeded.instance, {
        id: `med02-jpg-${suffix}`,
        jid: seeded.jid,
        fileName: "photo.jpg",
        mimetype: "image/jpeg",
        bytes: JPG_BYTES,
    });
    const jpg = await waitForAttachment(org, conversationId, "photo.jpg", (a) => a.media_state === "ready");
    expect(jpg.kind).toBe("image");

    await sink.inbound.image(seeded.instance, {
        id: `med02-png-${suffix}`,
        jid: seeded.jid,
        fileName: "transparent.png",
        mimetype: "image/png",
        bytes: rgbaPng(8, 8, false),
    });
    const png = await waitForAttachment(org, conversationId, "transparent.png", (a) => a.media_state === "ready");
    expect(png.kind).toBe("image");

    const bigPng = rgbaPng(2400, 1800, true);
    expect(bigPng.length).toBeGreaterThan(12 * 1024 * 1024);
    expect(bigPng.length).toBeLessThan(16 * 1024 * 1024);
    await sink.inbound.image(seeded.instance, {
        id: `med02-big-${suffix}`,
        jid: seeded.jid,
        fileName: "big-photo.png",
        mimetype: "image/png",
        bytes: bigPng,
    });
    const big = await waitForAttachment(
        org,
        conversationId,
        "big-photo.png",
        (a) => a.media_state === "ready",
        180_000,
    );
    expect(big.kind).toBe("image");
    expect(big.size_bytes).toBe(bigPng.length);

    await sink.inbound.video(seeded.instance, {
        id: `med02-video-${suffix}`,
        jid: seeded.jid,
        fileName: "clip.mp4",
        mimetype: "video/mp4",
        bytes: mp4Bytes(),
        seconds: 5,
    });
    const video = await waitForAttachment(org, conversationId, "clip.mp4", (a) => a.media_state === "ready");
    expect(video.kind).toBe("video");

    await sink.inbound.sticker(seeded.instance, {
        id: `med02-sticker-${suffix}`,
        jid: seeded.jid,
        fileName: "sticker.webp",
        mimetype: "image/webp",
        bytes: WEBP_BYTES,
    });
    const sticker = await waitForAttachment(org, conversationId, "sticker.webp", (a) => a.media_state === "ready");
    expect(sticker.kind).toBe("sticker");

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.historyRegion().evaluate((region) => {
        const leaf = [...region.querySelectorAll("*")].find(
            (node) => node.children.length === 0 && (node.textContent ?? "").includes("photo.jpg"),
        );
        leaf?.scrollIntoView({ block: "center" });
    });
    await expect(conversation.messageText("photo.jpg")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.messageText("transparent.png")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.imagePreviewButton("big-photo.png")).toBeVisible({ timeout: 60_000 });
    await conversation.imagePreviewButton("big-photo.png").click();
    await expect(conversation.imagePreviewDialog("big-photo.png")).toBeVisible({ timeout: 15_000 });
    await conversation.imagePreviewClose("big-photo.png").click();
    await expect(conversation.imagePreviewDialog("big-photo.png")).toBeHidden({ timeout: 15_000 });
    await expect(conversation.messageText("clip.mp4")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.imagePreviewButton("sticker.webp")).toBeVisible({ timeout: 30_000 });
    await expect(conversation.messageText("big-photo.png")).toBeVisible({ timeout: 30_000 });
});

test("[MED-03] inbound voice note, forwarded audio, MP3, M4A and WAV play and show transcription @media", async ({
    harness,
    org,
    sink,
    transcription,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med03 open ${suffix}`);
    await transcription.reset();

    const voiceWav = wavBytes(3, 128);
    await sink.inbound.audio(seeded.instance, {
        id: `med03-voice-${suffix}`,
        jid: seeded.jid,
        fileName: "voice-note.wav",
        mimetype: "audio/wav",
        bytes: voiceWav,
        seconds: 3,
        voice: true,
    });
    const voice = await waitForAttachment(
        org,
        conversationId,
        "voice-note.wav",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
    );
    expect(voice.kind).toBe("audio");
    expect(voice.voice).toBe(true);
    expect(voice.transcription_text).toContain(`${voiceWav.length} bytes`);

    const forwardedWav = wavBytes(4, 129);
    await sink.inbound.audio(seeded.instance, {
        id: `med03-forwarded-${suffix}`,
        jid: seeded.jid,
        fileName: "forwarded.wav",
        mimetype: "audio/wav",
        bytes: forwardedWav,
        seconds: 4,
        forwarded: true,
    });
    const forwarded = await waitForAttachment(
        org,
        conversationId,
        "forwarded.wav",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
    );
    expect(forwarded.forwarded).toBe(true);

    const mp3Bytes = Buffer.concat([Buffer.from("ID3", "ascii"), Buffer.alloc(4096, 7)]);
    await sink.inbound.audio(seeded.instance, {
        id: `med03-mp3-${suffix}`,
        jid: seeded.jid,
        fileName: "song.mp3",
        mimetype: "audio/mpeg",
        bytes: mp3Bytes,
        seconds: 3,
    });
    const mp3 = await waitForAttachment(
        org,
        conversationId,
        "song.mp3",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
    );
    expect(mp3.kind).toBe("audio");

    const m4aBytes = Buffer.concat([mp4Bytes(), Buffer.alloc(2048, 9)]);
    await sink.inbound.audio(seeded.instance, {
        id: `med03-m4a-${suffix}`,
        jid: seeded.jid,
        fileName: "memo.m4a",
        mimetype: "audio/mp4",
        bytes: m4aBytes,
        seconds: 3,
    });
    await waitForAttachment(
        org,
        conversationId,
        "memo.m4a",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
    );

    const calls = await transcription.requests();
    expect(calls.length).toBeGreaterThanOrEqual(4);
    expect(calls.some((call) => call.audioBytes === voiceWav.length && call.format === "wav")).toBe(true);
    expect(calls.some((call) => call.audioBytes === mp3Bytes.length && call.format === "mp3")).toBe(true);
    expect(calls.some((call) => call.audioBytes === m4aBytes.length && call.format === "m4a")).toBe(true);
    expect(calls.every((call) => call.zeroDataRetention)).toBe(true);

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.historyRegion().getByText("Transcription", { exact: false }).first()).toBeVisible({ timeout: 30_000 });
    await expect(conversation.historyRegion().getByText(`${voiceWav.length} bytes`, { exact: false }).first()).toBeVisible({ timeout: 30_000 });
    await expect(conversation.historyRegion().getByText("Voice message", { exact: false }).first()).toBeVisible({ timeout: 30_000 });
    await expect(conversation.historyRegion().getByText("Forwarded", { exact: false }).first()).toBeVisible({ timeout: 30_000 });
    const playButton = conversation.historyRegion().getByRole("button", { name: "Play" }).first();
    await expect(playButton).toBeVisible({ timeout: 30_000 });
    await playButton.click();
    await expect(conversation.historyRegion().getByRole("button", { name: "Pause" }).first()).toBeVisible({
        timeout: 15_000,
    });
});

test("[MED-04] audio of exactly 2:00 is transcribed and 2:01 is not, in dark theme and pt-BR @media", async ({
    harness,
    org,
    sink,
    transcription,
    loginAs,
    prefs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med04 open ${suffix}`);
    await transcription.reset();

    const exactWav = wavBytes(120, 130);
    await sink.inbound.audio(seeded.instance, {
        id: `med04-exact-${suffix}`,
        jid: seeded.jid,
        fileName: "exact-two.wav",
        mimetype: "audio/wav",
        bytes: exactWav,
        seconds: 120,
        voice: true,
    });
    const exact = await waitForAttachment(
        org,
        conversationId,
        "exact-two.wav",
        (a) => a.media_state === "ready" && a.transcription_status === "ok",
        180_000,
    );
    expect(exact.transcription_text).toContain(`${exactWav.length} bytes`);

    const longWav = wavBytes(121, 131);
    await sink.inbound.audio(seeded.instance, {
        id: `med04-long-${suffix}`,
        jid: seeded.jid,
        fileName: "over-two.wav",
        mimetype: "audio/wav",
        bytes: longWav,
        seconds: 121,
        voice: true,
    });
    await waitForAttachment(
        org,
        conversationId,
        "over-two.wav",
        (a) => a.media_state === "ready" && a.transcription_status === "too_long",
        180_000,
    );
    const calls = await transcription.requests();
    expect(calls.filter((call) => call.audioBytes === longWav.length)).toHaveLength(0);
    expect(calls.filter((call) => call.audioBytes === exactWav.length)).toHaveLength(1);

    const operatorContext = await loginAs("operator");
    await prefs(operatorContext, { theme: "dark", locale: "pt-BR" });
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(
        operatorPage.getByText(new RegExp(`Transcribed audio \\(${exactWav.length} bytes\\)`)).first(),
    ).toBeVisible({ timeout: 30_000 });
    await expect(operatorPage.getByText(tPt("conversation.media.transcription.tooLong"), { exact: false }).first()).toBeVisible({
        timeout: 30_000,
    });
    await expect(
        operatorPage.getByRole("button", { name: tPt("conversation.media.player.play") }).first(),
    ).toBeVisible({ timeout: 30_000 });
    await expect(
        operatorPage.getByText(tPt("conversation.media.transcription.label"), { exact: false }).first(),
    ).toBeVisible({ timeout: 30_000 });
});

test("[MED-05] redelivery never duplicates a message, an attachment or device media @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med05 open ${suffix}`);

    const externalId = `med05-doc-${suffix}`;
    const options = {
        id: externalId,
        jid: seeded.jid,
        fileName: "once.pdf",
        mimetype: "application/pdf",
        bytes: PLAIN_PDF_BYTES,
    };
    await sink.inbound.document(seeded.instance, options);
    await sink.inbound.document(seeded.instance, options);
    await waitForAttachment(org, conversationId, "once.pdf", (a) => a.media_state === "ready");
    const afterRedelivery = await fetchMessages(org, conversationId);
    const pdfAttachments = afterRedelivery.flatMap((message) =>
        (message.attachments ?? []).filter((attachment) => attachment.name === "once.pdf"),
    );
    expect(pdfAttachments).toHaveLength(1);

    const deviceAudioId = `med05-audio-${suffix}`;
    const deviceAudio = {
        id: deviceAudioId,
        jid: seeded.jid,
        fileName: "echo-check.wav",
        mimetype: "audio/wav",
        bytes: wavBytes(2, 140),
        seconds: 2,
        fromMe: true,
    };
    await sink.inbound.audio(seeded.instance, deviceAudio);
    await sink.inbound.audio(seeded.instance, deviceAudio);
    await waitForAttachment(org, conversationId, "echo-check.wav", (a) => a.media_state === "ready");
    const deviceTextId = `med05-echo-${suffix}`;
    const deviceText = {
        id: deviceTextId,
        jid: seeded.jid,
        text: `med05 device text ${suffix}`,
        fromMe: true,
    };
    await sink.inbound.text(seeded.instance, deviceText);
    await sink.inbound.text(seeded.instance, deviceText);
    await expect
        .poll(
            async () => {
                const messages = await fetchMessages(org, conversationId);
                return messages.filter((message) => (message.text ?? "").includes("med05 device text")).length;
            },
            { timeout: 30_000 },
        )
        .toBe(1);
    const finalMessages = await fetchMessages(org, conversationId);
    const audioAttachments = finalMessages.flatMap((message) =>
        (message.attachments ?? []).filter((attachment) => attachment.name === "echo-check.wav"),
    );
    expect(audioAttachments).toHaveLength(1);

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await expect(conversation.messageText("once.pdf")).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => conversation.messageText("once.pdf").count()).toBe(1);
});

test("[MED-06] outbound MP3 goes as playable audio, WAV as document, EXE is refused @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med06 open ${suffix}`);

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(`med06 open ${suffix}`, 30_000);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    const mp3Bytes = Buffer.concat([Buffer.from("ID3", "ascii"), Buffer.alloc(8192, 11)]);
    await conversation.fileInput().setInputFiles([
        { name: "outgoing.mp3", mimeType: "audio/mpeg", buffer: mp3Bytes },
    ]);
    await expect(conversation.queueGroup().getByText("outgoing.mp3")).toBeVisible({ timeout: 15_000 });
    await conversation.sendButton().click();
    let mp3Record: { mediatype?: string } | undefined;
    let seenOutbound: unknown[] = [];
    try {
        await expect
            .poll(
                async () => {
                    const outbound = await sink.outbound(seeded.instance);
                    seenOutbound = outbound.map((item) => ({
                        kind: item.kind,
                        fileName: item.fileName,
                        mediatype: item.mediatype,
                        mimetype: item.mimetype,
                    }));
                    mp3Record = outbound.find(
                        (item) => item.kind === "sendMedia" && item.fileName === "outgoing.mp3",
                    );
                    return mp3Record !== undefined;
                },
                { timeout: 60_000 },
            )
            .toBe(true);
    } catch (error) {
        throw new Error(
            `no sendMedia for outgoing.mp3; stub saw: ${JSON.stringify(seenOutbound)}; cause: ${error instanceof Error ? error.message : String(error)}`,
        );
    }
    expect(mp3Record?.mediatype).toBe("audio");

    await operatorPage.reload();
    await conversation.goto(org.id, conversationId);
    await waitForAttachment(org, conversationId, "outgoing.mp3", (a) => a.media_state === "ready");
    await conversation.fileInput().setInputFiles([
        { name: "outgoing.wav", mimeType: "audio/x-wav", buffer: wavBytes(2, 150) },
    ]);
    await expect(conversation.queueGroup().getByText("outgoing.wav")).toBeVisible({ timeout: 15_000 });
    await conversation.sendButton().click({ timeout: 15_000 });
    let wavRecord: { mediatype?: string } | undefined;
    await expect
        .poll(
            async () => {
                const outbound = await sink.outbound(seeded.instance);
                wavRecord = outbound.find(
                    (item) => item.kind === "sendMedia" && item.fileName === "outgoing.wav",
                );
                return wavRecord !== undefined;
            },
            { timeout: 60_000 },
        )
        .toBe(true);
    expect(wavRecord?.mediatype).toBe("document");

    const messageCount = async () =>
        (await fetchMessages(org, conversationId)).filter((message) => message.text !== null).length;
    const beforeExe = await messageCount();
    const exeBytes = Buffer.concat([Buffer.from("MZ", "ascii"), Buffer.alloc(1024, 0x90)]);
    await conversation.fileInput().setInputFiles([
        { name: "blocked.exe", mimeType: "application/x-msdownload", buffer: exeBytes },
    ]);
    await expect(conversation.queueGroup().getByText("blocked.exe")).toBeVisible({ timeout: 15_000 });
    await expect(operatorPage.getByText("File type not accepted.")).toBeVisible({ timeout: 15_000 });
    await expect(conversation.sendButton()).toBeDisabled({ timeout: 15_000 });
    await expect
        .poll(
            async () => {
                const outbound = await sink.outbound(seeded.instance);
                return outbound.some(
                    (item) => item.kind === "sendMedia" && item.fileName === "blocked.exe",
                );
            },
            { timeout: 10_000 },
        )
        .toBe(false);
    expect(await messageCount()).toBe(beforeExe);
});

test("[MED-07] one byte over the 100 MiB limit is refused inbound and outbound with a clear reason @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med07 open ${suffix}`);

    await sink.inbound.document(seeded.instance, {
        id: `med07-over-${suffix}`,
        jid: seeded.jid,
        fileName: "over-limit.bin",
        mimetype: "application/octet-stream",
        bytes: Buffer.from("small payload, huge declared size"),
        fileLength: LIMIT_BYTES + 1,
    });
    const failed = await waitForAttachment(
        org,
        conversationId,
        "over-limit.bin",
        (a) => a.media_state === "failed",
        120_000,
    );
    expect(failed.media_reason).toBe("too_large");

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(`med07 open ${suffix}`, 30_000);
    await expect(conversation.messageText("The file is over the 100 MB limit")).toBeVisible({
        timeout: 30_000,
    });
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    const overPath = bigFilePath("over-limit.txt", LIMIT_BYTES + 1, 0x61);
    await conversation.fileInput().setInputFiles(overPath);
    await expect(conversation.queueGroup().getByText(/over the .* limit/)).toBeVisible({ timeout: 30_000 });
    await expect(conversation.sendButton()).toBeDisabled({ timeout: 15_000 });
    const outbound = await sink.outbound(seeded.instance);
    expect(
        outbound.some((item) => item.kind === "sendMedia" && item.fileName === "over-limit.txt"),
    ).toBe(false);
    const messages = await fetchMessages(org, conversationId);
    const broken = messages.flatMap((message) =>
        (message.attachments ?? []).filter((attachment) => attachment.name === "over-limit.txt"),
    );
    expect(broken).toHaveLength(0);
});

test("[MED-08] a file of exactly 100 MiB arrives and leaves @media", async ({
    harness,
    org,
    sink,
    loginAs,
}) => {
    const suffix = uniquePart();
    const seeded = await seedWhatsAppChannel(org, harness, sink);
    const conversationId = await openConversationViaText(org, sink, seeded, `med08 open ${suffix}`);

    const exactBytes = Buffer.alloc(LIMIT_BYTES, 0x62);
    await sink.inbound.document(seeded.instance, {
        id: `med08-exact-${suffix}`,
        jid: seeded.jid,
        fileName: "exact-limit.txt",
        mimetype: "text/plain",
        bytes: exactBytes,
        fileLength: LIMIT_BYTES,
    });
    const arrived = await waitForAttachment(
        org,
        conversationId,
        "exact-limit.txt",
        (a) => a.media_state === "ready",
        280_000,
    );
    expect(arrived.size_bytes).toBe(LIMIT_BYTES);

    const operatorContext = await loginAs("operator");
    const operatorPage = await operatorContext.newPage();
    const conversation = new WhatsappConversationPage(operatorPage, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    await conversation.expectMessageVisible(`med08 open ${suffix}`, 30_000);
    await expect(conversation.takeOverNowButton()).toBeVisible({ timeout: 30_000 });
    await conversation.takeOver();

    await conversation.fileInput().setInputFiles(bigFilePath("exact-out.txt", LIMIT_BYTES, 0x62));
    await expect(conversation.queueGroup().getByText("exact-out.txt")).toBeVisible({ timeout: 180_000 });
    await conversation.sendButton().click();
    await expect
        .poll(
            async () => {
                const outbound = await sink.outbound(seeded.instance);
                return outbound.some(
                    (item) => item.kind === "sendMedia" && item.fileName === "exact-out.txt",
                );
            },
            { timeout: 240_000 },
        )
        .toBe(true);
});
