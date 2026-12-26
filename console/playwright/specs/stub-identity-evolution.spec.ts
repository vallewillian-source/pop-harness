import { expect, test } from "@playwright/test";
import type { BrowserContext, Route } from "@playwright/test";
import { createPublicKey, verify } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer, type IncomingMessage } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createIdentity, type E2eOrgMembership, type E2eUser } from "../stubs/identity";
import { startEvolutionSink, type EvolutionSink } from "../stubs/evolution";

const user: E2eUser = {
    sub: "usr_e2e0001",
    name: "Ana Tester",
    email: "ana@e2e.invalid",
    roles: ["operator"],
    tenant: "tenant-alpha",
};

const memberships: E2eOrgMembership[] = [
    { tenant: "tenant-alpha", name: "Alpha Org", roles: ["operator"] },
    { tenant: "tenant-beta", name: "Beta Org", roles: ["viewer"] },
];

type RouteHandler = (route: Route) => Promise<void>;
type Fulfilled = { status: number; body: string; contentType?: string };

function fakeContext() {
    const handlers: { pattern: RegExp; handler: RouteHandler }[] = [];
    const context = {
        route: async (pattern: unknown, handler: RouteHandler) => {
            handlers.push({ pattern: pattern as RegExp, handler });
        },
    } as unknown as BrowserContext;

    async function invoke(path: string, body?: unknown): Promise<Fulfilled> {
        const match = handlers.find((entry) => entry.pattern.test(path));
        expect(match, `no route handler for ${path}`).toBeDefined();
        let fulfilled: Fulfilled | undefined;
        const route = {
            request: () => ({
                url: () => `http://e2e.invalid${path}`,
                postDataJSON: () => body ?? {},
            }),
            fulfill: async (options: Fulfilled) => {
                fulfilled = options;
            },
        } as unknown as Route;
        await match?.handler(route);
        expect(fulfilled, `handler for ${path} did not fulfill`).toBeDefined();
        return fulfilled as Fulfilled;
    }

    return { context, invoke };
}

function decodeSegment(segment: string): Record<string, unknown> {
    return JSON.parse(Buffer.from(segment, "base64url").toString("utf8")) as Record<string, unknown>;
}

function verifyJwt(jwt: string, jwksFile: string): Record<string, unknown> {
    const document = JSON.parse(readFileSync(jwksFile, "utf8")) as {
        keys: Record<string, unknown>[];
    };
    const jwk = document.keys[0] ?? {};
    const publicKey = createPublicKey({
        key: { kty: "OKP", crv: "Ed25519", x: jwk.x as string, kid: jwk.kid as string },
        format: "jwk",
    });
    const [header, payload, signature] = jwt.split(".");
    expect(header).toBeTruthy();
    expect(payload).toBeTruthy();
    expect(signature).toBeTruthy();
    const valid = verify(
        null,
        Buffer.from(`${header}.${payload}`),
        publicKey,
        Buffer.from(signature ?? "", "base64url"),
    );
    expect(valid).toBe(true);
    return decodeSegment(payload ?? "");
}

test("identity jwks carries an EdDSA public key and mint signs verifiable claims", async () => {
    const identity = await createIdentity();
    const document = JSON.parse(readFileSync(identity.jwksFile, "utf8")) as {
        keys: Record<string, unknown>[];
    };
    const jwk = document.keys[0] ?? {};
    expect(jwk.kty).toBe("OKP");
    expect(jwk.crv).toBe("Ed25519");
    expect(jwk.alg).toBe("EdDSA");
    expect(typeof jwk.kid).toBe("string");
    expect(typeof jwk.x).toBe("string");
    expect(jwk.d).toBeUndefined();

    const token = identity.mint(user);
    const header = decodeSegment(token.split(".")[0] ?? "");
    expect(header.alg).toBe("EdDSA");
    expect(header.kid).toBe(jwk.kid);

    const claims = verifyJwt(token, identity.jwksFile);
    expect(claims.iss).toBe(identity.issuer);
    expect(claims.aud).toContain(identity.audience);
    expect(claims.sub).toBe(user.sub);
    expect(claims.org_id).toBe(user.tenant);
    expect(claims.roles).toEqual(user.roles);
    expect(claims.name).toBe(user.name);
    expect(typeof claims.sid).toBe("string");
    expect(typeof claims.jti).toBe("string");
    expect(typeof claims.iat).toBe("number");
    expect(typeof claims.auth_time).toBe("number");
    expect(claims.nbf as number).toBeLessThanOrEqual(claims.iat as number);
    expect(claims.exp as number).toBeGreaterThan(claims.iat as number);

    const tampered = `${token.split(".")[0]}.${Buffer.from(
        JSON.stringify({ ...claims, roles: ["admin"] }),
    ).toString("base64url")}.${token.split(".")[2]}`;
    expect(() =>
        verifyJwt(tampered, identity.jwksFile),
    ).toThrow();
});

test("identity loginAs answers refresh switch reauthenticate logout and expire", async () => {
    const identity = await createIdentity();
    const { context, invoke } = fakeContext();
    await identity.loginAs(context, user, memberships);

    const refresh = await invoke("/v1/auth/refresh");
    expect(refresh.status).toBe(200);
    const human = JSON.parse(refresh.body) as {
        access_token: string;
        token_type: string;
        expires_in: number;
        user: {
            id: string;
            email: string;
            display_name: string;
            organizations: { org_id: string; name: string; roles: string[] }[];
        };
    };
    expect(human.token_type).toBe("Bearer");
    expect(human.expires_in).toBeGreaterThan(0);
    expect(human.user.id).toBe(user.sub);
    expect(human.user.email).toBe(user.email);
    expect(human.user.display_name).toBe(user.name);
    expect(human.user.organizations).toEqual([
        { org_id: "tenant-alpha", name: "Alpha Org", roles: ["operator"] },
        { org_id: "tenant-beta", name: "Beta Org", roles: ["viewer"] },
    ]);
    const refreshClaims = verifyJwt(human.access_token, identity.jwksFile);
    expect(refreshClaims.org_id).toBe("tenant-alpha");

    const switched = await invoke("/v1/auth/switch-org", { org_id: "tenant-beta" });
    expect(switched.status).toBe(200);
    const switchBody = JSON.parse(switched.body) as { access_token: string };
    const switchClaims = verifyJwt(switchBody.access_token, identity.jwksFile);
    expect(switchClaims.org_id).toBe("tenant-beta");
    expect(switchClaims.roles).toEqual(["viewer"]);

    const refreshedAfterSwitch = await invoke("/v1/auth/refresh");
    const afterSwitch = JSON.parse(refreshedAfterSwitch.body) as { access_token: string };
    expect(verifyJwt(afterSwitch.access_token, identity.jwksFile).org_id).toBe("tenant-beta");

    const before = Math.floor(Date.now() / 1000) - 5;
    const reauthenticated = await invoke("/v1/auth/reauthenticate", {
        email: user.email,
        password: "secret",
        purpose: "elevated",
    });
    expect(reauthenticated.status).toBe(200);
    const reauthBody = JSON.parse(reauthenticated.body) as {
        reauth_token: string;
        auth_time: string;
        expires_at: string;
        user: { id: string; display_name: string; email: string };
        organizations: { id: string; name: string; roles: string[] }[];
    };
    expect(reauthBody.user).toEqual({ id: user.sub, display_name: user.name, email: user.email });
    expect(reauthBody.organizations[0]?.id).toBe("tenant-alpha");
    const reauthClaims = verifyJwt(reauthBody.reauth_token, identity.jwksFile);
    expect(reauthClaims.auth_time as number).toBeGreaterThanOrEqual(before);

    const logout = await invoke("/v1/auth/logout");
    expect(logout.status).toBe(204);
    const afterLogout = await invoke("/v1/auth/refresh");
    expect(afterLogout.status).toBe(401);

    const second = fakeContext();
    await identity.loginAs(second.context, user, memberships);
    expect((await second.invoke("/v1/auth/refresh")).status).toBe(200);
    identity.expire(second.context);
    expect((await second.invoke("/v1/auth/refresh")).status).toBe(401);
});

const assetsDir = join(process.cwd(), "playwright", "assets");
const instanceName = "inst-1";
const contactJid = "5511000000099@s.whatsapp.net";

type Received = {
    headers: IncomingMessage["headers"];
    body: Record<string, unknown>;
};

async function startCapture() {
    const received: Received[] = [];
    const server = createServer((request, response) => {
        const chunks: Buffer[] = [];
        request.on("data", (chunk: Buffer) => chunks.push(chunk));
        request.on("end", () => {
            received.push({
                headers: request.headers,
                body: JSON.parse(Buffer.concat(chunks).toString("utf8")) as Record<
                    string,
                    unknown
                >,
            });
            response.writeHead(200, { "content-type": "application/json" });
            response.end(JSON.stringify({ received: true }));
        });
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const address = server.address() as AddressInfo;
    return {
        received,
        url: `http://127.0.0.1:${address.port}/webhook/evolution/org-1/${instanceName}`,
        stop: () =>
            new Promise<void>((resolve) => {
                server.close(() => resolve());
                server.closeAllConnections();
            }),
    };
}

async function sinkCall(
    sink: EvolutionSink,
    path: string,
    options: { method?: string; body?: unknown; key?: string | null } = {},
) {
    const headers: Record<string, string> = {};
    const key = options.key === undefined ? sink.apiKey : options.key;
    if (key !== null) {
        headers.apikey = key;
    }
    if (options.body !== undefined) {
        headers["content-type"] = "application/json";
    }
    const response = await fetch(`${sink.url}${path}`, {
        method: options.method ?? (options.body === undefined ? "GET" : "POST"),
        headers,
        body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
    const text = await response.text();
    return {
        status: response.status,
        body: (text === "" ? {} : JSON.parse(text)) as Record<string, unknown>,
    };
}

async function withSink(run: (sink: EvolutionSink) => Promise<void>): Promise<void> {
    const sink = await startEvolutionSink();
    try {
        await run(sink);
    } finally {
        await sink.stop();
    }
}

test("evolution sink enforces the apikey header", async () => {
    await withSink(async (sink) => {
        const missing = await sinkCall(sink, `/instance/connectionState/${instanceName}`, {
            key: null,
        });
        expect(missing.status).toBe(401);
        const wrong = await sinkCall(sink, `/instance/connectionState/${instanceName}`, {
            key: "wrong-key",
        });
        expect(wrong.status).toBe(401);
        const right = await sinkCall(sink, `/instance/connectionState/${instanceName}`);
        expect(right.status).toBe(200);
    });
});

test("evolution sink returns QR and opens only after open", async () => {
    await withSink(async (sink) => {
        const created = await sinkCall(sink, "/instance/create", {
            body: { instanceName, integration: "WHATSAPP-BAILEYS", qrcode: true },
        });
        expect(created.status).toBe(200);

        const connect = await sinkCall(sink, `/instance/connect/${instanceName}`);
        expect(connect.status).toBe(200);
        const qrcode = connect.body.qrcode as Record<string, unknown>;
        expect(typeof qrcode.base64).toBe("string");
        const qrBytes = Buffer.from(qrcode.base64 as string, "base64");
        expect(qrBytes.subarray(0, 4)).toEqual(Buffer.from([0x89, 0x50, 0x4e, 0x47]));

        const connecting = await sinkCall(sink, `/instance/connectionState/${instanceName}`);
        expect((connecting.body.instance as Record<string, unknown>).state).toBe("connecting");

        await sink.open(instanceName);

        const open = await sinkCall(sink, `/instance/connectionState/${instanceName}`);
        expect((open.body.instance as Record<string, unknown>).state).toBe("open");
    });
});

test("evolution sink captures webhook settings and outbound sends", async () => {
    await withSink(async (sink) => {
        const capture = await startCapture();
        try {
            await sinkCall(sink, "/instance/create", { body: { instanceName } });
            const settings = await sinkCall(sink, `/settings/set/${instanceName}`, {
                body: { rejectCall: false, groupsIgnore: true },
            });
            expect(settings.status).toBe(200);

            const webhookSet = await sinkCall(sink, `/webhook/set/${instanceName}`, {
                body: {
                    webhook: {
                        enabled: true,
                        url: capture.url,
                        byEvents: false,
                        base64: false,
                        headers: { "X-Evolution-Webhook-Secret": "secret-1" },
                        events: ["MESSAGES_UPSERT"],
                    },
                },
            });
            expect(webhookSet.status).toBe(200);
            expect(await sink.webhook(instanceName)).toEqual({
                url: capture.url,
                headers: { "X-Evolution-Webhook-Secret": "secret-1" },
            });

            const sentText = await sinkCall(sink, `/message/sendText/${instanceName}`, {
                body: { number: "5511000000099", text: "hello out" },
            });
            expect(sentText.status).toBe(200);
            expect(typeof (sentText.body.key as Record<string, unknown>).id).toBe("string");

            const pdfBytes = readFileSync(join(assetsDir, "tiny.pdf"));
            const sentMedia = await sinkCall(sink, `/message/sendMedia/${instanceName}`, {
                body: {
                    number: "5511000000099",
                    mediatype: "document",
                    mimetype: "application/pdf",
                    fileName: "tiny.pdf",
                    media: pdfBytes.toString("base64"),
                    caption: "a file",
                },
            });
            expect(sentMedia.status).toBe(200);

            const sentReaction = await sinkCall(sink, `/message/sendReaction/${instanceName}`, {
                body: {
                    key: { id: "MSG-1", remoteJid: contactJid, fromMe: false },
                    reaction: "👍",
                },
            });
            expect(sentReaction.status).toBe(200);
            expect(typeof (sentReaction.body.key as Record<string, unknown>).id).toBe("string");

            const presence = await sinkCall(sink, `/chat/sendPresence/${instanceName}`, {
                body: { number: "5511000000099", presence: "composing" },
            });
            expect(presence.status).toBe(200);

            const picture = await sinkCall(
                sink,
                `/chat/fetchProfilePictureUrl/${instanceName}`,
                { body: { number: contactJid } },
            );
            expect(picture.status).toBe(200);
            expect(typeof picture.body.profilePictureUrl).toBe("string");

            const instances = await sinkCall(sink, "/instance/fetchInstances");
            expect(instances.status).toBe(200);
            const rows = instances.body as unknown as Record<string, unknown>[];
            expect(Array.isArray(rows)).toBe(true);

            const outbound = await sink.outbound(instanceName);
            expect(outbound.map((record) => record.kind)).toEqual([
                "sendText",
                "sendMedia",
                "sendReaction",
                "sendPresence",
            ]);
            expect(outbound[0]?.text).toBe("hello out");
            expect(outbound[1]?.fileName).toBe("tiny.pdf");
            expect(outbound[1]?.mimetype).toBe("application/pdf");
            expect(outbound[2]?.reaction).toBe("👍");
        } finally {
            await capture.stop();
        }
    });
});

test("evolution inbound helpers post messages.upsert envelopes with captured headers", async () => {
    await withSink(async (sink) => {
        const capture = await startCapture();
        try {
            await sinkCall(sink, `/webhook/set/${instanceName}`, {
                body: {
                    webhook: {
                        enabled: true,
                        url: capture.url,
                        headers: { "X-Evolution-Webhook-Secret": "secret-1" },
                        events: ["MESSAGES_UPSERT", "CONNECTION_UPDATE"],
                    },
                },
            });

            await sink.inbound.text(instanceName, {
                jid: contactJid,
                id: "MSG-1",
                text: "hello in",
                pushName: "Carol Contact",
            });
            expect(capture.received).toHaveLength(1);
            const textHit = capture.received[0];
            expect(textHit?.headers["x-evolution-webhook-secret"]).toBe("secret-1");
            expect(textHit?.body.event).toBe("messages.upsert");
            expect(textHit?.body.instance).toBe(instanceName);
            const textData = textHit?.body.data as Record<string, unknown>;
            expect(textData.key).toEqual({ id: "MSG-1", remoteJid: contactJid, fromMe: false });
            expect(textData.message).toEqual({ conversation: "hello in" });
            expect(textData.pushName).toBe("Carol Contact");
            expect(typeof textData.messageTimestamp).toBe("number");

            const pngBytes = readFileSync(join(assetsDir, "tiny.png"));
            await sink.inbound.image(instanceName, {
                jid: contactJid,
                id: "MSG-2",
                mimetype: "image/png",
                caption: "a picture",
                bytes: pngBytes,
            });
            const imageHit = capture.received[1];
            const imageData = imageHit?.body.data as Record<string, unknown>;
            const imageMessage = (imageData.message as Record<string, unknown>)
                .imageMessage as Record<string, unknown>;
            expect(imageMessage.mimetype).toBe("image/png");
            expect(imageMessage.caption).toBe("a picture");

            const downloaded = await sinkCall(
                sink,
                `/chat/getBase64FromMediaMessage/${instanceName}`,
                { body: { message: imageData } },
            );
            expect(downloaded.status).toBe(200);
            const downloadData = downloaded.body.data as Record<string, unknown>;
            expect(Buffer.from(downloadData.base64 as string, "base64")).toEqual(pngBytes);
            expect(downloadData.mimetype).toBe("image/png");

            const pdfBytes = readFileSync(join(assetsDir, "tiny.pdf"));
            await sink.inbound.document(instanceName, {
                jid: contactJid,
                id: "MSG-3",
                fileName: "tiny.pdf",
                bytes: pdfBytes,
            });
            const documentHit = capture.received[2];
            const documentData = documentHit?.body.data as Record<string, unknown>;
            const documentMessage = (documentData.message as Record<string, unknown>)
                .documentMessage as Record<string, unknown>;
            expect(documentMessage.fileName).toBe("tiny.pdf");
            expect(documentMessage.mimetype).toBe("application/pdf");

            const senderTimestampMs = Date.now();
            await sink.inbound.reaction(instanceName, {
                jid: contactJid,
                id: "EV-1",
                targetId: "MSG-1",
                emoji: "👍",
                senderTimestampMs,
            });
            const reactionHit = capture.received[3];
            const reactionData = reactionHit?.body.data as Record<string, unknown>;
            const reactionMessage = (reactionData.message as Record<string, unknown>)
                .reactionMessage as Record<string, unknown>;
            expect(reactionMessage.text).toBe("👍");
            expect(reactionMessage.senderTimestampMs).toBe(senderTimestampMs);
            expect((reactionMessage.key as Record<string, unknown>).id).toBe("MSG-1");
            expect(reactionData.messageTimestamp).toBe(Math.floor(senderTimestampMs / 1000));

            const found = await sinkCall(sink, `/chat/findMessages/${instanceName}`, {
                body: {
                    where: {
                        messageType: "reactionMessage",
                        key: { remoteJid: contactJid, remoteJidAlt: contactJid },
                        messageTimestamp: {
                            gte: senderTimestampMs - 1000,
                            lte: senderTimestampMs + 1000,
                        },
                    },
                    page: 1,
                    offset: 20,
                },
            });
            expect(found.status).toBe(200);
            const records = (found.body.messages as Record<string, unknown>).records as Record<
                string,
                unknown
            >[];
            expect(records).toHaveLength(1);
        } finally {
            await capture.stop();
        }
    });
});

test("assets carry the expected magic bytes and oversize stays runtime-only", () => {
    const png = readFileSync(join(assetsDir, "tiny.png"));
    expect(png.subarray(0, 4)).toEqual(Buffer.from([0x89, 0x50, 0x4e, 0x47]));
    const jpg = readFileSync(join(assetsDir, "tiny.jpg"));
    expect(jpg.subarray(0, 2)).toEqual(Buffer.from([0xff, 0xd8]));
    const webp = readFileSync(join(assetsDir, "tiny.webp"));
    expect(webp.subarray(0, 4).toString("ascii")).toBe("RIFF");
    expect(webp.subarray(8, 12).toString("ascii")).toBe("WEBP");
    const pdf = readFileSync(join(assetsDir, "tiny.pdf"));
    expect(pdf.subarray(0, 5).toString("ascii")).toBe("%PDF-");
    for (const name of ["tiny.png", "tiny.jpg", "tiny.webp", "tiny.pdf"]) {
        expect(statSync(join(assetsDir, name)).size).toBeLessThan(4096);
    }
    expect(existsSync(join(assetsDir, "oversize.bin"))).toBe(false);

    const directory = mkdtempSync(join(tmpdir(), "poph-e2e-oversize-"));
    try {
        const path = join(directory, "oversize.bin");
        writeFileSync(path, Buffer.alloc(2 * 1024 * 1024, 7));
        expect(statSync(path).size).toBe(2 * 1024 * 1024);
        expect(readFileSync(path)[0]).toBe(7);
    } finally {
        rmSync(directory, { recursive: true, force: true });
    }
});

function multipartRequest(
    fields: Array<[string, string]>,
    file?: { name: string; filename: string; mime: string; bytes: Uint8Array },
): { body: Uint8Array; contentType: string } {
    const boundary = "e2e-reply-boundary";
    const chunks: Uint8Array[] = [];
    const encoder = new TextEncoder();
    for (const [name, value] of fields) {
        chunks.push(encoder.encode(
            `--${boundary}\r\nContent-Disposition: form-data; name="${name}"\r\n\r\n${value}\r\n`,
        ));
    }
    if (file !== undefined) {
        chunks.push(encoder.encode(
            `--${boundary}\r\nContent-Disposition: form-data; name="${file.name}"; filename="${file.filename}"\r\nContent-Type: ${file.mime}\r\n\r\n`,
        ));
        chunks.push(file.bytes);
        chunks.push(encoder.encode("\r\n"));
    }
    chunks.push(encoder.encode(`--${boundary}--\r\n`));
    const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
    const body = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
        body.set(chunk, offset);
        offset += chunk.length;
    }
    return { body, contentType: `multipart/form-data; boundary=${boundary}` };
}

async function sinkRaw(
    sink: EvolutionSink,
    path: string,
    payload: { body: Uint8Array; contentType: string },
): Promise<{ status: number; body: Record<string, unknown> }> {
    const response = await fetch(`${sink.url}${path}`, {
        method: "POST",
        headers: { apikey: sink.apiKey, "content-type": payload.contentType },
        body: payload.body as unknown as BodyInit,
    });
    const text = await response.text();
    return {
        status: response.status,
        body: (text === "" ? {} : JSON.parse(text)) as Record<string, unknown>,
    };
}

test("evolution sink validates reply quote formats and puts contextInfo in inbound envelopes", async () => {
    await withSink(async (sink) => {
        await sinkCall(sink, "/instance/create", { body: { instanceName } });
        const textPath = `/message/sendText/${instanceName}`;
        const validJson = await sinkCall(sink, textPath, {
            body: {
                number: "5511000000099",
                text: "valid json quote",
                quoted: {
                    key: {
                        id: "QUOTED-JSON",
                        remoteJid: contactJid,
                        participant: contactJid,
                    },
                    message: { conversation: "quoted text" },
                },
            },
        });
        expect(validJson.status).toBe(200);
        const onlyId = await sinkCall(sink, textPath, {
            body: {
                number: "5511000000099",
                text: "only id",
                quoted: { key: { id: "ONLY-ID" } },
            },
        });
        expect(onlyId.status).toBe(200);
        const fromMe = await sinkCall(sink, textPath, {
            body: {
                number: "5511000000099",
                text: "from me",
                quoted: {
                    key: { id: "BAD", remoteJid: contactJid, participant: contactJid, fromMe: false },
                    message: { conversation: "bad" },
                },
            },
        });
        expect(fromMe.status).toBe(400);
        const quotedText = await sinkCall(sink, textPath, {
            body: { number: "5511000000099", text: "string quote", quoted: '{"key":{"id":"X"}}' },
        });
        expect(quotedText.status).toBe(400);
        const outbound = await sink.outbound(instanceName);
        const validRecord = outbound.find((record) => record.text === "valid json quote");
        expect(validRecord?.quoteApplied).toBe(true);
        expect(validRecord?.quoted).toEqual({
            key: { id: "QUOTED-JSON", remoteJid: contactJid, participant: contactJid },
            message: { conversation: "quoted text" },
        });
        const onlyRecord = outbound.find((record) => record.text === "only id");
        expect(onlyRecord?.quoteApplied).toBe(false);
        expect(onlyRecord?.quoted).toBeNull();

        const mediaPath = `/message/sendMedia/${instanceName}`;
        const jsonText = await sinkRaw(sink, mediaPath, multipartRequest([
            ["number", "5511000000099"],
            ["mediatype", "image"],
            ["quoted", '{"key":{"id":"JSON-TEXT"}}'],
        ]));
        expect(jsonText.status).toBe(500);
        const fieldFromMe = await sinkRaw(sink, mediaPath, multipartRequest([
            ["number", "5511000000099"],
            ["mediatype", "image"],
            ["quoted[key][id]", "BAD"],
            ["quoted[key][fromMe]", "false"],
        ]));
        expect(fieldFromMe.status).toBe(400);
        const onlyMediaId = await sinkRaw(sink, mediaPath, multipartRequest([
            ["number", "5511000000099"],
            ["mediatype", "image"],
            ["fileName", "photo.jpg"],
            ["quoted[key][id]", "ONLY-MEDIA-ID"],
        ]));
        expect(onlyMediaId.status).toBe(200);
        const validMedia = await sinkRaw(sink, mediaPath, multipartRequest([
            ["number", "5511000000099"],
            ["mediatype", "image"],
            ["mimetype", "image/jpeg"],
            ["fileName", "photo.jpg"],
            ["caption", "photo caption"],
            ["quoted[key][id]", "QUOTED-MEDIA"],
            ["quoted[key][remoteJid]", contactJid],
            ["quoted[key][participant]", contactJid],
            ["quoted[message][conversation]", "quoted media text"],
        ], {
            name: "file",
            filename: "photo.jpg",
            mime: "image/jpeg",
            bytes: new Uint8Array([0xff, 0xd8, 0xff, 0xe0]),
        }));
        expect(validMedia.status).toBe(200);
        const mediaRecords = await sink.outbound(instanceName);
        const onlyMedia = mediaRecords.find((record) => record.fileName === "photo.jpg" && record.text === undefined && !record.quoteApplied);
        expect(onlyMedia?.quoted).toBeNull();
        const quotedMedia = mediaRecords.find((record) => record.caption === "photo caption");
        expect(quotedMedia?.quoteApplied).toBe(true);
        expect(quotedMedia?.formFields?.["quoted[key][id]"]).toBe("QUOTED-MEDIA");
        expect(quotedMedia?.quoted).toEqual({
            key: { id: "QUOTED-MEDIA", remoteJid: contactJid, participant: contactJid },
            message: { conversation: "quoted media text" },
        });
        const rejected = await sink.rejected(instanceName);
        expect(rejected.some((record) => record.status === 500 && record.reason?.includes("JSON text"))).toBe(true);
        expect(rejected.some((record) => record.status === 400 && record.reason?.includes("fromMe"))).toBe(true);

        const capture = await startCapture();
        try {
            await sinkCall(sink, `/webhook/set/${instanceName}`, {
                body: {
                    webhook: {
                        enabled: true,
                        url: capture.url,
                        headers: { "X-Evolution-Webhook-Secret": "secret-1" },
                        events: ["MESSAGES_UPSERT"],
                    },
                },
            });
            await sink.inbound.text(instanceName, {
                jid: contactJid,
                id: "MSG-REPLY-TEXT",
                text: "reply text",
                pushName: "Carol Contact",
                reply: {
                    stanzaId: "QUOTED-1",
                    participant: contactJid,
                    quotedMessage: { conversation: "quoted original" },
                },
            });
            const textHit = capture.received[0];
            const textData = textHit?.body.data as Record<string, unknown>;
            expect(textData.contextInfo).toEqual({
                stanzaId: "QUOTED-1",
                participant: contactJid,
                quotedMessage: { conversation: "quoted original" },
            });
            await sink.inbound.image(instanceName, {
                jid: contactJid,
                id: "MSG-REPLY-IMAGE",
                bytes: readFileSync(join(assetsDir, "tiny.png")),
                caption: "reply image",
                reply: {
                    stanzaId: "QUOTED-2",
                    participant: contactJid,
                    quotedMessage: {
                        imageMessage: { mimetype: "image/jpeg", caption: "quoted photo" },
                    },
                    placement: "inner",
                },
            });
            const imageData = capture.received[1]?.body.data as Record<string, unknown>;
            const imageMessage = (imageData.message as Record<string, unknown>).imageMessage as Record<string, unknown>;
            expect(imageMessage.contextInfo).toEqual({
                stanzaId: "QUOTED-2",
                participant: contactJid,
                quotedMessage: {
                    imageMessage: { mimetype: "image/jpeg", caption: "quoted photo" },
                },
            });
            expect(imageData.contextInfo).toBeUndefined();
            await sink.inbound.document(instanceName, {
                jid: contactJid,
                id: "MSG-REPLY-DOC",
                fileName: "reply.pdf",
                caption: "document caption",
                bytes: readFileSync(join(assetsDir, "tiny.pdf")),
                reply: {
                    stanzaId: "QUOTED-3",
                    participant: contactJid,
                    quotedMessage: { conversation: "quoted for document" },
                    placement: "documentWithCaption",
                },
            });
            const docData = capture.received[2]?.body.data as Record<string, unknown>;
            expect(docData.messageType).toBe("documentWithCaptionMessage");
            const wrapper = (docData.message as Record<string, unknown>).documentWithCaptionMessage as Record<string, unknown>;
            const inner = (wrapper.message as Record<string, unknown>).documentMessage as Record<string, unknown>;
            expect(inner.caption).toBe("document caption");
            expect(inner.contextInfo).toEqual({
                stanzaId: "QUOTED-3",
                participant: contactJid,
                quotedMessage: { conversation: "quoted for document" },
            });
        } finally {
            await capture.stop();
        }
    });
});
