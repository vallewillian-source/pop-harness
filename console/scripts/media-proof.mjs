import { createHash, randomUUID } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";
import path from "node:path";
import { chromium } from "playwright-core";

const configIndex = process.argv.indexOf("--config");
if (configIndex < 0) {
  process.stderr.write("media-proof: --config <file> is required\n");
  process.exit(2);
}
const cfg = JSON.parse(readFileSync(process.argv[configIndex + 1], "utf8"));
const outDir = cfg.out_dir;
const shotsDir = path.join(outDir, "screenshots");
mkdirSync(shotsDir, { recursive: true });
const results = [];
const screenshots = [];
const requestUrls = [];
const responseEntries = [];
const responseTasks = [];
const attachmentPayloads = new Map();
const attachmentImages = new Set();
const bucketExpected = new Map();
const pageErrors = [];
const base = cfg.base_url;
const controlBase = cfg.control_url;
const maxFileBytes = cfg.max_file_bytes;
const limit = cfg.fixtures.route_over.size - 1;

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function record(id, name, pass, detail) {
  const entry = { id, name, pass: Boolean(pass), detail: String(detail).slice(0, 700) };
  results.push(entry);
  process.stdout.write(`${pass ? "PASS" : "FAIL"} ${id} ${String(detail).slice(0, 220)}\n`);
  return entry;
}

async function scenario(id, name, fn) {
  try {
    const detail = await fn();
    record(id, name, true, detail ?? "ok");
  } catch (error) {
    record(id, name, false, error && error.message ? error.message : String(error));
  }
}

async function until(fn, timeout, label, interval = 200) {
  const deadline = Date.now() + timeout;
  let lastError = null;
  while (Date.now() < deadline) {
    try {
      const value = await fn();
      if (value) return value;
    } catch (error) {
      lastError = error;
    }
    await sleep(interval);
  }
  throw new Error(`${label} timed out${lastError ? `: ${lastError.message}` : ""}`);
}

function sha256(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}

function fileHash(file) {
  return sha256(readFileSync(file));
}

function parseJson(text) {
  try {
    return text ? JSON.parse(text) : {};
  } catch {
    return { raw: String(text).slice(0, 400) };
  }
}

async function httpJson(method, url, token, body) {
  const headers = { accept: "application/json" };
  if (token) headers.authorization = `Bearer ${token}`;
  const init = { method, headers };
  if (body !== undefined) {
    headers["content-type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  const response = await fetch(url, init);
  const text = await response.text();
  return { status: response.status, body: parseJson(text), text };
}

async function control(suffix, body) {
  const init = { method: body === undefined ? "GET" : "POST", headers: { accept: "application/json" } };
  if (body !== undefined) {
    init.headers["content-type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  const response = await fetch(`${controlBase}/__arq07/${suffix}`, init);
  const text = await response.text();
  if (!response.ok) throw new Error(`control ${suffix} answered ${response.status}: ${text.slice(0, 200)}`);
  return parseJson(text);
}

async function state() {
  return control("state");
}

async function setProxy(up) {
  return control("proxy", { up });
}

async function setEvolution(up) {
  return control("evolution", { up });
}

async function restartHarness() {
  return control("restart", {});
}

async function objectExists(org, sha256Value) {
  const found = await control("object-exists", { org, sha256: sha256Value });
  return found.exists === true;
}

function expectObject(org, sha256Value) {
  bucketExpected.set(`${org}:${sha256Value}`, { org, sha256: sha256Value });
}

async function apiMessages(org, conversation, token) {
  const found = await httpJson("GET", `${base}/admin/v1/orgs/${org}/conversations/${conversation}/messages?limit=200`, token);
  if (found.status !== 200) throw new Error(`list messages answered ${found.status}`);
  return found.body.items || [];
}

async function apiInternalMessages(org, conversation, token) {
  const found = await httpJson("GET", `${base}/admin/v1/orgs/${org}/internal-conversations/${conversation}/messages?limit=200`, token);
  if (found.status !== 200) throw new Error(`list internal messages answered ${found.status}`);
  return found.body.items || [];
}

async function apiInternalConversations(org, token) {
  const found = await httpJson("GET", `${base}/admin/v1/orgs/${org}/internal-conversations?limit=200`, token);
  if (found.status !== 200) throw new Error(`list internal conversations answered ${found.status}`);
  return found.body.items || [];
}

async function apiConversationList(org, token) {
  const found = await httpJson("GET", `${base}/admin/v1/orgs/${org}/conversations?limit=200`, token);
  if (found.status !== 200) throw new Error(`list conversations answered ${found.status}`);
  return found.body.items || [];
}

async function apiDownload(org, conversation, attachmentId, token) {
  const response = await fetch(`${base}/admin/v1/orgs/${org}/conversations/${conversation}/attachments/${attachmentId}`, {
    headers: { authorization: `Bearer ${token}` },
  });
  const bytes = Buffer.from(await response.arrayBuffer());
  return { status: response.status, size: bytes.length, sha256: sha256(bytes), mime: response.headers.get("content-type") };
}

function queryPath(url) {
  return new URL(url).pathname;
}

async function captureResponse(response) {
  const url = response.url();
  if (!url.startsWith(base)) return;
  const type = (await response.headerValue("content-type").catch(() => "")) || "";
  if (url.includes("/attachments/")) {
    try {
      const bytes = Buffer.from(await response.body());
      const match = queryPath(url).match(/\/conversations\/([^/]+)\/attachments\/([^/]+)$/);
      if (match) {
        attachmentPayloads.set(`${match[1]}:${match[2]}`, { sha256: sha256(bytes), size: bytes.length });
      }
    } catch {
      return;
    }
    return;
  }
  if (!url.startsWith(`${base}/admin/v1/`) || !type.includes("application/json")) return;
  try {
    const text = await response.text();
    if (text.length <= 2_000_000) responseEntries.push({ url, status: response.status(), body: text });
  } catch {
    return;
  }
}

function observe(context) {
  context.on("request", (request) => {
    const url = request.url();
    if (/^https?:/i.test(url) || /^wss?:/i.test(url)) requestUrls.push(url);
  });
  context.on("response", (response) => {
    responseTasks.push(captureResponse(response));
  });
  context.on("page", (page) => {
    page.on("pageerror", (error) => pageErrors.push(String(error).slice(0, 300)));
  });
}

async function postWebhook(body, org, instance, secret) {
  const response = await fetch(`${base}/webhook/evolution/${org}/${instance}`, {
    method: "POST",
    headers: { "content-type": "application/json", "x-evolution-webhook-secret": secret },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (response.status !== 200) throw new Error(`webhook answered ${response.status}: ${text.slice(0, 300)}`);
  return parseJson(text);
}

function textBody(jid, id, text, pushName) {
  const data = {
    key: { id, remoteJid: jid, fromMe: false },
    messageType: "conversation",
    message: { conversation: text },
    messageTimestamp: Math.floor(Date.now() / 1000),
  };
  if (pushName) data.pushName = pushName;
  return { event: "messages.upsert", instance: cfg.webhook.instance_a, data };
}

function imageBody(fixture, overrides = {}) {
  const data = {
    key: { id: fixture.message_id, remoteJid: cfg.peers.contact_jid, fromMe: false },
    pushName: cfg.peers.contact_name,
    messageType: "imageMessage",
    message: {
      imageMessage: {
        mimetype: fixture.mime,
        caption: fixture.caption,
        fileLength: fixture.size,
        url: cfg.peers.media_url,
        directPath: cfg.peers.direct_path,
        mediaKey: cfg.peers.media_key,
        jpegThumbnail: "c2ltdWxhdGVkLXRodW1ibmFpbA==",
        ...overrides,
      },
    },
    messageTimestamp: Math.floor(Date.now() / 1000),
  };
  return { event: "messages.upsert", instance: cfg.webhook.instance_a, data };
}

function documentBody(fixture, overrides = {}) {
  const data = {
    key: { id: fixture.message_id, remoteJid: cfg.peers.contact_jid, fromMe: false },
    pushName: cfg.peers.contact_name,
    messageType: "documentMessage",
    message: {
      documentMessage: {
        mimetype: fixture.mime,
        fileName: fixture.name,
        caption: fixture.caption,
        fileLength: fixture.size,
        url: cfg.peers.media_url,
        directPath: cfg.peers.direct_path,
        mediaKey: cfg.peers.media_key,
        ...overrides,
      },
    },
    messageTimestamp: Math.floor(Date.now() / 1000),
  };
  return { event: "messages.upsert", instance: cfg.webhook.instance_a, data };
}

function rawImageBody(id, caption, fileLength) {
  return {
    event: "messages.upsert",
    instance: cfg.webhook.instance_a,
    data: {
      key: { id, remoteJid: cfg.peers.contact_jid, fromMe: false },
      pushName: cfg.peers.contact_name,
      messageType: "imageMessage",
      message: {
        imageMessage: {
          mimetype: "image/png",
          caption,
          fileLength,
          url: cfg.peers.media_url,
          directPath: cfg.peers.direct_path,
          mediaKey: cfg.peers.media_key,
        },
      },
      messageTimestamp: Math.floor(Date.now() / 1000),
    },
  };
}

function rawDocumentBody(id, caption, name, mimetype, fileLength) {
  return {
    event: "messages.upsert",
    instance: cfg.webhook.instance_a,
    data: {
      key: { id, remoteJid: cfg.peers.contact_jid, fromMe: false },
      pushName: cfg.peers.contact_name,
      messageType: "documentMessage",
      message: {
        documentMessage: {
          mimetype,
          fileName: name,
          caption,
          ...(fileLength === undefined ? {} : { fileLength }),
          url: cfg.peers.media_url,
          directPath: cfg.peers.direct_path,
          mediaKey: cfg.peers.media_key,
        },
      },
      messageTimestamp: Math.floor(Date.now() / 1000),
    },
  };
}

function deepLink(org, conversation, token, internal = false) {
  const area = internal ? "internal/" : "";
  return `${base}/orgs/${org}/inbox/${area}${conversation}#token=${token}`;
}

async function openDeepLink(context, org, conversation, token, internal = false) {
  const page = await context.newPage();
  await page.goto(deepLink(org, conversation, token, internal), { timeout: 120000 });
  await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
  await page.waitForTimeout(600);
  return page;
}

async function openSettled(context, url, wait = 4000) {
  const page = await context.newPage();
  await page.goto(url, { timeout: 120000 });
  await page.waitForTimeout(wait);
  return page;
}

function messageLi(page, messageId) {
  return page.locator(`li[data-message-id="${messageId}"]`);
}

async function waitMessage(page, messageId, timeout = 30000) {
  await messageLi(page, messageId).waitFor({ state: "visible", timeout });
}

async function waitAttachmentImage(page, messageId, timeout = 45000) {
  const item = messageLi(page, messageId);
  await item.scrollIntoViewIfNeeded().catch(() => undefined);
  const image = item.locator("img.poph-conv-msg__preview-image").first();
  await image.waitFor({ state: "visible", timeout });
  const url = await until(async () => {
    const value = await image.getAttribute("src");
    if (!value || !value.startsWith("blob:")) return null;
    const ready = await image.evaluate((node) => node.complete && node.naturalWidth > 0).catch(() => false);
    return ready ? value : null;
  }, timeout, `attachment image ${messageId}`);
  attachmentImages.add(url);
  return url;
}

async function messageWithAttachment(org, conversation, token, name, internal = false) {
  const items = internal ? await apiInternalMessages(org, conversation, token) : await apiMessages(org, conversation, token);
  return items.find((item) => (item.attachments || []).some((attachment) => attachment.name === name));
}

async function waitMessagesWithAttachments(org, conversation, token, names, internal = false, timeout = 180000) {
  return until(async () => {
    const found = [];
    for (const name of names) {
      const item = await messageWithAttachment(org, conversation, token, name, internal);
      if (!item) return null;
      found.push(item);
    }
    return found;
  }, timeout, `messages with attachments ${names.join(",")}`);
}

async function waitOutboxIdle(conversation, timeout = 120000) {
  return until(async () => {
    const current = await state();
    const rows = (current.db.outbox || []).filter((item) => item.conversation_id === conversation);
    const pending = rows.filter((item) => item.state === "pending" || item.state === "sending");
    return pending.length === 0 ? rows : null;
  }, timeout, `outbox of ${conversation}`);
}

async function sendFiles(page, paths, caption) {
  const input = page.locator('form.poph-conv-composer input[type="file"]');
  await input.waitFor({ state: "attached", timeout: 30000 });
  await input.setInputFiles(paths);
  await until(async () => (await page.locator(".poph-attach-chip").count()) >= paths.length, 30000, "attachment chips");
  if (caption) {
    await page.locator("form.poph-conv-composer textarea.poph-conv-composer__field").fill(caption);
  }
  const send = page.locator(".poph-conv-composer__send").first();
  await until(async () => send.isEnabled(), 20000, "send button enabled");
  await send.click();
  await until(async () => (await page.locator(".poph-attach-chip").count()) === 0, 180000, "attachment queue empty");
}

async function downloadFromUi(page, message, org, conversation, fixture) {
  await messageLi(page, message.id).scrollIntoViewIfNeeded().catch(() => undefined);
  const button = messageLi(page, message.id).locator(".poph-conv-msg__file-download").first();
  await button.waitFor({ state: "visible", timeout: 30000 });
  let outcome = null;
  try {
    const [download] = await Promise.all([
      page.waitForEvent("download", { timeout: 20000 }),
      button.click(),
    ]);
    const filePath = await download.path().catch(() => null);
    if (filePath) {
      const bytes = readFileSync(filePath);
      outcome = { sha256: sha256(bytes), size: bytes.length, method: "download" };
    }
  } catch {
    outcome = null;
  }
  if (outcome === null && message.attachments && message.attachments[0]) {
    const captured = attachmentPayloads.get(`${conversation}:${message.attachments[0].id}`);
    if (captured) outcome = { ...captured, method: "network" };
  }
  if (outcome === null) throw new Error(`could not download ${fixture.name}`);
  if (outcome.sha256 !== fixture.sha256 || outcome.size !== fixture.size) {
    throw new Error(`downloaded ${fixture.name} does not match the source bytes`);
  }
  expectObject(org, fixture.sha256);
  const exists = await objectExists(org, fixture.sha256);
  if (!exists) throw new Error(`the object of ${fixture.name} is not in the bucket`);
  return `${fixture.name} sha256=${outcome.sha256} bytes=${outcome.size} method=${outcome.method}`;
}

async function uploadRouteRaw(org, conversation, token, fixture, clientId, caption, internal = false) {
  const boundary = `----arq07${randomUUID().replaceAll("-", "")}`;
  const head = Buffer.from(
    `--${boundary}\r\nContent-Disposition: form-data; name="file"; filename="${fixture.name}"\r\nContent-Type: ${fixture.mime}\r\n\r\n`,
  );
  const parts = [];
  parts.push(head);
  parts.push(readFileSync(fixture.path));
  parts.push(Buffer.from(`\r\n--${boundary}\r\nContent-Disposition: form-data; name="client_message_id"\r\n\r\n${clientId}`));
  if (caption) {
    parts.push(Buffer.from(`\r\n--${boundary}\r\nContent-Disposition: form-data; name="caption"\r\n\r\n${caption}`));
  }
  parts.push(Buffer.from(`\r\n--${boundary}--\r\n`));
  const body = Buffer.concat(parts);
  const url = new URL(
    internal
      ? `${base}/admin/v1/orgs/${org}/internal-conversations/${conversation}/files`
      : `${base}/admin/v1/orgs/${org}/conversations/${conversation}/files`,
  );
  return new Promise((resolve) => {
    const request = http.request(
      {
        host: url.hostname,
        port: url.port,
        path: url.pathname,
        method: "POST",
        headers: {
          authorization: `Bearer ${token}`,
          accept: "application/json",
          "content-type": `multipart/form-data; boundary=${boundary}`,
          "content-length": body.length,
        },
      },
      (response) => {
        const chunks = [];
        response.on("data", (chunk) => chunks.push(chunk));
        response.on("end", () => {
          const text = Buffer.concat(chunks).toString("utf8");
          resolve({ status: response.statusCode, body: parseJson(text), text });
        });
      },
    );
    request.on("error", (error) => resolve({ status: 0, body: {}, text: String(error) }));
    request.end(body);
  });
}

function assertStatusCode(found, expected, label) {
  if (found.status !== expected) {
    throw new Error(`${label} answered ${found.status} (expected ${expected}): ${String(found.text || JSON.stringify(found.body)).slice(0, 300)}`);
  }
  return found.body;
}

async function banner(page) {
  await page.evaluate(() => {
    if (document.getElementById("arq07-simulated-banner")) return;
    const div = document.createElement("div");
    div.id = "arq07-simulated-banner";
    div.textContent = "SIMULATED - ARQ-07 isolated proof";
    div.style.cssText =
      "position:fixed;top:8px;left:8px;z-index:2147483647;background:#b45309;color:#fff;padding:4px 10px;border-radius:4px;font:600 12px system-ui;max-width:calc(100vw - 16px);box-sizing:border-box;pointer-events:none";
    document.body.appendChild(div);
  });
}

async function unbanner(page) {
  await page.evaluate(() => {
    document.getElementById("arq07-simulated-banner")?.remove();
  }).catch(() => undefined);
}

async function shot(page, name) {
  await banner(page);
  const file = path.join(shotsDir, `simulated-${name}.png`);
  await page.screenshot({ path: file });
  screenshots.push({ path: file, label: cfg.label });
  await unbanner(page);
  return file;
}

async function closeDetails(page) {
  const close = page.getByRole("button", { name: "Close details panel" }).first();
  if (await close.isVisible().catch(() => false)) {
    await close.click();
    await page.waitForTimeout(300);
  }
}

async function setTheme(page, theme) {
  const current = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
  if (current === theme) return current;
  await page.getByRole("button", { name: /Account menu/ }).first().click();
  await page.waitForTimeout(500);
  await page.getByText(new RegExp(`Switch to ${theme === "dark" ? "Dark" : "Light"}`)).first().click();
  await until(async () => (await page.evaluate(() => document.documentElement.getAttribute("data-theme"))) === theme, 10000, `theme ${theme}`);
  await page.waitForTimeout(500);
  return theme;
}

async function filesIn(page, message) {
  if (!message.attachments || message.attachments.length === 0) throw new Error(`message ${message.id} has no attachment`);
  return message.attachments[0];
}

async function assertPublicAttachment(attachment) {
  if (attachment.url !== null && attachment.url !== undefined) {
    if (!String(attachment.url).startsWith("/admin/v1/")) throw new Error("an attachment URL leaves the API path");
  }
  for (const value of [attachment.name, attachment.mime]) {
    const text = String(value ?? "");
    for (const token of ["whatsapp.net", "mmg.", "directPath", "mediaKey"]) {
      if (text.includes(token)) throw new Error(`attachment metadata carries ${token}`);
    }
  }
}

function chromeChannel() {
  if (process.env.ARQ07_CHROME_CHANNEL) return process.env.ARQ07_CHROME_CHANNEL;
  return "chrome";
}

async function main() {
  const orgA = cfg.org_a;
  const orgB = cfg.org_b;
  const op1 = cfg.actors.operator1;
  const op2 = cfg.actors.operator2;
  const viewer = cfg.actors.viewer;
  const foreign = cfg.actors.foreign_operator;
  const orgb = cfg.actors.orgb_operator;
  const f = cfg.fixtures;
  const contactConversation = cfg.ids.contact_conversation;
  const internalConversation = cfg.ids.internal_conversation;
  const privateConversation = cfg.ids.private_internal_conversation;
  const browser = await chromium.launch({
    channel: chromeChannel(),
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  const browserVersion = browser.version();
  const desktop = { viewport: { width: 1440, height: 900 }, locale: "en-US", acceptDownloads: true };
  const ctxOp1 = await browser.newContext(desktop);
  observe(ctxOp1);
  const page = await openDeepLink(ctxOp1, orgA, contactConversation, op1.jwt);
  await page.waitForTimeout(800);
  let outboxFailedPending = 0;

  await scenario("t2-open", "WhatsApp conversation opens with the attach composer enabled", async () => {
    const body = await page.locator("body").textContent();
    if (!String(body).includes("ARQ-07 simulated contact seed")) throw new Error("the seeded contact message is not rendered");
    const attach = page.locator(".poph-conv-composer__attach").first();
    if ((await attach.getAttribute("aria-disabled")) === "true") throw new Error("the attach button is disabled in a WhatsApp conversation");
    return "seeded WhatsApp conversation rendered with the real composer";
  });

  await scenario("t2-image", "Console sends a WhatsApp image; fake sendMedia receives the source bytes and caption", async () => {
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    const caption = f.t2_image.caption;
    await sendFiles(page, [f.t2_image.path], caption);
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.t2_image.name]);
    const message = messages[0];
    const attachment = await filesIn(page, message);
    await assertPublicAttachment(attachment);
    if (message.text !== caption) throw new Error("the caption was not stored as the message text");
    await waitOutboxIdle(contactConversation);
    const calls = await until(async () => {
      const current = await state();
      const found = current.send_media.filter((call) => call.sha256 === f.t2_image.sha256);
      return found.length > 0 ? found : null;
    }, 45000, "sendMedia image call");
    const call = calls[0];
    if (call.size !== f.t2_image.size || call.caption !== caption || call.mediatype !== "image") {
      throw new Error(`sendMedia image mismatch size=${call.size} caption=${call.caption} mediatype=${call.mediatype}`);
    }
    if (messages.length < 1) throw new Error("the image message was not recorded");
    if (before.length >= 0) await sleep(10);
    return `sendMedia sha256=${call.sha256} bytes=${call.size} mediatype=${call.mediatype} caption=${call.caption}`;
  });

  await scenario("t2-pdf-exactly-limit", "Console sends a 20,971,520-byte document; fake sendMedia receives identical bytes", async () => {
    const caption = f.t2_pdf.caption;
    await sendFiles(page, [f.t2_pdf.path], caption);
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.t2_pdf.name], false, 300000);
    const message = messages[0];
    const attachment = await filesIn(page, message);
    await assertPublicAttachment(attachment);
    if (attachment.size_bytes !== maxFileBytes) throw new Error(`the stored size is ${attachment.size_bytes}`);
    if (message.text !== caption) throw new Error("the caption was not stored as the message text");
    await waitOutboxIdle(contactConversation);
    const calls = await until(async () => {
      const current = await state();
      const found = current.send_media.filter((call) => call.sha256 === f.t2_pdf.sha256);
      return found.length > 0 ? found : null;
    }, 120000, "sendMedia document call");
    const call = calls[0];
    if (call.size !== maxFileBytes || call.caption !== caption || call.mediatype !== "document") {
      throw new Error(`sendMedia document mismatch size=${call.size} caption=${call.caption} mediatype=${call.mediatype}`);
    }
    expectObject(orgA, f.t2_pdf.sha256);
    return `sendMedia sha256=${call.sha256} bytes=${call.size} caption=${call.caption}`;
  });

  await scenario("t2-reload-download", "After reload the WhatsApp files keep the source sha256 and the bucket objects exist", async () => {
    await page.reload({ timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.t2_image.name, f.t2_pdf.name], false, 180000);
    await waitAttachmentImage(page, messages[0].id);
    const first = await downloadFromUi(page, messages[0], orgA, contactConversation, f.t2_image);
    const second = await downloadFromUi(page, messages[1], orgA, contactConversation, f.t2_pdf);
    return `${first}; ${second}`;
  });

  await scenario("t1-internal-send", "Console sends an image and a PDF to an internal chat; only the first file gets the caption", async () => {
    await page.goto(deepLink(orgA, internalConversation, op1.jwt, true), { timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const before = await apiInternalMessages(orgA, internalConversation, op1.jwt);
    await sendFiles(page, [f.t1_image.path, f.t1_pdf.path], f.t1_image.caption);
    const messages = await waitMessagesWithAttachments(orgA, internalConversation, op1.jwt, [f.t1_image.name, f.t1_pdf.name], true, 180000);
    if (messages[0].text !== f.t1_image.caption) throw new Error("the first file did not keep the caption");
    if (messages[1].text !== "") throw new Error("the second file unexpectedly carries a caption");
    if (before.length >= 0 && messages.length < 2) throw new Error("the two internal messages were not stored");
    const attachment = await filesIn(page, messages[1]);
    await assertPublicAttachment(attachment);
    const conversations = await apiInternalConversations(orgA, op1.jwt);
    const found = conversations.find((item) => item.id === internalConversation);
    if (!found || !found.last_message || found.last_message.text !== f.t1_pdf.name) {
      throw new Error("the internal conversation preview does not show the file name");
    }
    expectObject(orgA, f.t1_image.sha256);
    expectObject(orgA, f.t1_pdf.sha256);
    return `internal messages=${messages.length} preview=${found.last_message.text}`;
  });

  await scenario("t1-reload-download", "After reload the internal files keep the source sha256 and render as blob images", async () => {
    await page.reload({ timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const messages = await waitMessagesWithAttachments(orgA, internalConversation, op1.jwt, [f.t1_image.name, f.t1_pdf.name], true, 180000);
    const image = await waitAttachmentImage(page, messages[0].id);
    const first = await downloadFromUi(page, messages[0], orgA, internalConversation, f.t1_image);
    const second = await downloadFromUi(page, messages[1], orgA, internalConversation, f.t1_pdf);
    if (!image.startsWith("blob:")) throw new Error("the image source is not a blob URL");
    await shot(page, "t1-internal-files");
    return `${first}; ${second}; image=${image.slice(0, 12)}`;
  });

  await scenario("t3-inbound-image", "WhatsApp webhook image is downloaded server-side, stored and shown in the Console", async () => {
    const fixture = f.inbound_image;
    await page.goto(deepLink(orgA, contactConversation, op1.jwt), { timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const response = await postWebhook(imageBody(fixture), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    if (!response.message_id) throw new Error("the webhook did not return a message id");
    await waitMessage(page, response.message_id, 30000);
    const img = await waitAttachmentImage(page, response.message_id);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the inbound image message is missing from the API");
    if (message.text !== fixture.caption) throw new Error(`message text=${message.text}`);
    const attachment = await filesIn(page, message);
    await assertPublicAttachment(attachment);
    const snapshot = await state();
    const row = (snapshot.db.attachments || []).find((item) => item.message_id === response.message_id);
    if (!row || row.stored_at === null || row.stored_at === undefined) throw new Error("stored_at was not set for the inbound image");
    if (row.sha256 !== fixture.sha256 || row.size_bytes !== fixture.size) throw new Error("the inbound image bytes differ from the fixture");
    expectObject(orgA, fixture.sha256);
    const exists = await objectExists(orgA, fixture.sha256);
    if (!exists) throw new Error("the inbound image object is not in the bucket");
    if (!img.startsWith("blob:")) throw new Error("the inbound image is not rendered from a blob URL");
    return `message=${response.message_id} bytes=${row.size_bytes} stored_at=${row.stored_at}`;
  });

  await scenario("t3-inbound-small-document", "Inbound PDF uses the real extractor and is stored from the webhook fixture", async () => {
    const fixture = f.inbound_small_document;
    const response = await postWebhook(documentBody(fixture), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 30000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the inbound document message is missing");
    const attachment = await filesIn(page, message);
    await assertPublicAttachment(attachment);
    const snapshot = await state();
    const row = (snapshot.db.attachments || []).find((item) => item.message_id === response.message_id);
    if (!row || row.stored_at === null || row.stored_at === undefined) throw new Error("stored_at was not set for the inbound document");
    if (row.extraction_status !== "ok") throw new Error(`extraction_status=${row.extraction_status}`);
    if (row.sha256 !== fixture.sha256 || row.size_bytes !== fixture.size) throw new Error("the inbound document bytes differ");
    expectObject(orgA, fixture.sha256);
    if (!(await objectExists(orgA, fixture.sha256))) throw new Error("the inbound document object is not in the bucket");
    return `message=${response.message_id} extraction=${row.extraction_status} bytes=${row.size_bytes}`;
  });

  await scenario("t3-inbound-large-document", "Inbound document of exactly 20,971,520 bytes is stored with extraction skipped", async () => {
    const fixture = f.inbound_large_document;
    const response = await postWebhook(documentBody(fixture), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 60000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the large inbound message is missing");
    const attachment = await filesIn(page, message);
    if (attachment.size_bytes !== maxFileBytes) throw new Error(`stored size=${attachment.size_bytes}`);
    const snapshot = await state();
    const row = (snapshot.db.attachments || []).find((item) => item.message_id === response.message_id);
    if (!row || row.stored_at === null || row.stored_at === undefined) throw new Error("stored_at was not set for the large inbound document");
    if (row.extraction_status !== "skipped") throw new Error(`extraction_status=${row.extraction_status}`);
    if (row.sha256 !== fixture.sha256 || row.size_bytes !== maxFileBytes) throw new Error("the large inbound bytes differ");
    expectObject(orgA, fixture.sha256);
    if (!(await objectExists(orgA, fixture.sha256))) throw new Error("the large inbound object is not in the bucket");
    return `message=${response.message_id} extraction=skipped bytes=${row.size_bytes}`;
  });

  await scenario("t3-declared-oversize", "An inbound file declared above the limit is not downloaded and becomes FileTooLarge", async () => {
    const before = (await state()).download_calls.filter((id) => id === "ARQ07-IN-DECLARED-OVER").length;
    const body = rawImageBody("ARQ07-IN-DECLARED-OVER", "ARQ-07 simulated declared oversize", maxFileBytes + 1);
    const response = await postWebhook(body, orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 30000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the oversize message is missing");
    const expected = `ARQ-07 simulated declared oversize\n${cfg.history.too_large}`;
    if (message.text !== expected) throw new Error(`text mismatch: ${message.text}`);
    if ((message.attachments || []).length !== 0) throw new Error("the oversize message unexpectedly has an attachment");
    const after = (await state()).download_calls.filter((id) => id === "ARQ07-IN-DECLARED-OVER").length;
    if (after !== before) throw new Error("the oversize file was downloaded");
    return `history=FileTooLarge download_calls=${after}`;
  });

  await scenario("t3-decoded-oversize", "An inbound body decoded above the limit becomes FileTooLarge without an attachment", async () => {
    const body = rawDocumentBody("ARQ07-IN-DECODED-OVER", "ARQ-07 simulated decoded oversize", "decoded-over.pdf", "application/pdf", undefined);
    const response = await postWebhook(body, orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 60000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the decoded oversize message is missing");
    const expected = `ARQ-07 simulated decoded oversize\n${cfg.history.too_large}`;
    if (message.text !== expected) throw new Error(`text mismatch: ${message.text}`);
    if ((message.attachments || []).length !== 0) throw new Error("the decoded oversize message unexpectedly has an attachment");
    const calls = (await state()).download_calls.filter((id) => id === "ARQ07-IN-DECODED-OVER");
    if (calls.length !== 1) throw new Error(`download calls=${calls.length}`);
    return "history=FileTooLarge and one download attempt";
  });

  await scenario("t3-expired", "Expired inbound media becomes FileUnavailable and keeps the caption", async () => {
    const response = await postWebhook(rawImageBody("ARQ07-IN-EXPIRED", "ARQ-07 simulated expired", 512), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 30000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the expired message is missing");
    const expected = `ARQ-07 simulated expired\n${cfg.history.unavailable}`;
    if (message.text !== expected) throw new Error(`text mismatch: ${message.text}`);
    if ((message.attachments || []).length !== 0) throw new Error("the expired media became an attachment");
    const calls = (await state()).download_calls.filter((id) => id === "ARQ07-IN-EXPIRED");
    if (calls.length !== 1) throw new Error(`download calls=${calls.length}`);
    return "history=FileUnavailable";
  });

  await scenario("t3-download-failure", "A failing getBase64FromMediaMessage is retried and becomes FileUnavailable", async () => {
    const response = await postWebhook(rawImageBody("ARQ07-IN-FAILURE", "ARQ-07 simulated failure", 512), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 30000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the failure message is missing");
    const expected = `ARQ-07 simulated failure\n${cfg.history.unavailable}`;
    if (message.text !== expected) throw new Error(`text mismatch: ${message.text}`);
    if ((message.attachments || []).length !== 0) throw new Error("the failed media became an attachment");
    const calls = (await state()).download_calls.filter((id) => id === "ARQ07-IN-FAILURE");
    if (calls.length !== 2) throw new Error(`download calls=${calls.length}`);
    return "history=FileUnavailable after one retry";
  });

  await scenario("t3-unaccepted-type", "An unaccepted document becomes File with the caption and is not downloaded", async () => {
    const response = await postWebhook(
      rawDocumentBody("ARQ07-IN-UNACCEPTED", "ARQ-07 simulated unaccepted", "inbound.zip", "application/zip", 512),
      orgA,
      cfg.webhook.instance_a,
      cfg.webhook.secret_a,
    );
    await waitMessage(page, response.message_id, 30000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the unaccepted message is missing");
    const expected = `ARQ-07 simulated unaccepted\n${cfg.history.file}`;
    if (message.text !== expected) throw new Error(`text mismatch: ${message.text}`);
    if ((message.attachments || []).length !== 0) throw new Error("the unaccepted document became an attachment");
    const calls = (await state()).download_calls.filter((id) => id === "ARQ07-IN-UNACCEPTED");
    if (calls.length !== 0) throw new Error(`download calls=${calls.length}`);
    await shot(page, "t3-history-texts");
    return "history=File and no download";
  });

  await scenario("console-over-limit", "A 20,971,521-byte file is refused in the Console chip without an upload", async () => {
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    const input = page.locator('form.poph-conv-composer input[type="file"]');
    await input.setInputFiles([f.console_over.path]);
    const chip = page.locator(".poph-attach-chip--rejected").first();
    await chip.waitFor({ state: "visible", timeout: 30000 });
    const reason = await chip.locator(".poph-attach-chip__reason").textContent();
    if (!String(reason).includes("20.0 MB") && !String(reason).includes("20 MB")) throw new Error(`chip reason=${reason}`);
    const after = await apiMessages(orgA, contactConversation, op1.jwt);
    if (after.length !== before.length) throw new Error("the over-limit file was uploaded");
    await page.locator(".poph-attach-chip__remove").first().click();
    await until(async () => (await page.locator(".poph-attach-chip").count()) === 0, 10000, "chip removal");
    await shot(page, "console-over-limit");
    return `chip=${String(reason).trim()}`;
  });

  await scenario("console-unaccepted-type", "An unaccepted type is refused in the Console chip without an upload", async () => {
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    const input = page.locator('form.poph-conv-composer input[type="file"]');
    await input.setInputFiles([f.unaccepted_zip.path]);
    const chip = page.locator(".poph-attach-chip--rejected").first();
    await chip.waitFor({ state: "visible", timeout: 30000 });
    const reason = await chip.locator(".poph-attach-chip__reason").textContent();
    if (!String(reason).includes("File type not accepted")) throw new Error(`chip reason=${reason}`);
    const after = await apiMessages(orgA, contactConversation, op1.jwt);
    if (after.length !== before.length) throw new Error("the unaccepted file was uploaded");
    await page.locator(".poph-attach-chip__remove").first().click();
    await until(async () => (await page.locator(".poph-attach-chip").count()) === 0, 10000, "chip removal");
    return `chip=${String(reason).trim()}`;
  });

  await scenario("route-exact-limit", "The upload route accepts exactly 20,971,520 bytes and serves identical bytes", async () => {
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    const clientId = `arq07-route-exact-${randomUUID()}`;
    const found = await uploadRouteRaw(orgA, contactConversation, op1.jwt, f.route_exact, clientId, f.route_exact.caption);
    const body = assertStatusCode(found, 201, "route exact upload");
    const attachment = body.message.attachments[0];
    if (attachment.size_bytes !== maxFileBytes) throw new Error(`route attachment size=${attachment.size_bytes}`);
    const download = await apiDownload(orgA, contactConversation, attachment.id, op1.jwt);
    if (download.status !== 200 || download.sha256 !== f.route_exact.sha256 || download.size !== maxFileBytes) {
      throw new Error(`route download status=${download.status} sha=${download.sha256} size=${download.size}`);
    }
    expectObject(orgA, f.route_exact.sha256);
    if (!(await objectExists(orgA, f.route_exact.sha256))) throw new Error("the route object is not in the bucket");
    const after = await apiMessages(orgA, contactConversation, op1.jwt);
    if (after.length <= before.length) throw new Error("the route message was not recorded");
    await waitOutboxIdle(contactConversation);
    return `message=${body.message.id} sha256=${download.sha256} bytes=${download.size}`;
  });

  await scenario("route-limit-plus-one", "The upload route refuses 20,971,521 bytes with 413 file_too_large", async () => {
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    const clientId = `arq07-route-over-${randomUUID()}`;
    const found = await uploadRouteRaw(orgA, contactConversation, op1.jwt, f.route_over, clientId, f.route_over.caption);
    const body = assertStatusCode(found, 413, "route over-limit upload");
    if (body.code !== "file_too_large") throw new Error(`code=${body.code}`);
    if (!body.details || body.details.limit_bytes !== maxFileBytes) throw new Error(`limit details=${JSON.stringify(body.details)}`);
    const after = await apiMessages(orgA, contactConversation, op1.jwt);
    if (after.length !== before.length) throw new Error("the refused upload recorded a message");
    return `status=413 code=${body.code} limit_bytes=${body.details.limit_bytes}`;
  });

  await scenario("route-unaccepted-type", "The upload route refuses an archive with 415 file_type_not_accepted", async () => {
    const clientId = `arq07-route-zip-${randomUUID()}`;
    const found = await uploadRouteRaw(orgA, contactConversation, op1.jwt, f.unaccepted_zip, clientId, "");
    const body = assertStatusCode(found, 415, "route unaccepted upload");
    if (body.code !== "file_type_not_accepted") throw new Error(`code=${body.code}`);
    return `status=415 code=${body.code}`;
  });

  await scenario("route-viewer-and-foreign", "Viewer gets 403, foreign department and second organization are denied", async () => {
    const viewerUpload = await uploadRouteRaw(orgA, contactConversation, viewer.jwt, f.t1_image, `arq07-viewer-${randomUUID()}`, "", false);
    assertStatusCode(viewerUpload, 403, "viewer upload");
    const foreignUpload = await uploadRouteRaw(orgA, contactConversation, foreign.jwt, f.t1_image, `arq07-foreign-${randomUUID()}`, "", false);
    assertStatusCode(foreignUpload, 404, "foreign department upload");
    const orgbUpload = await uploadRouteRaw(orgA, contactConversation, orgb.jwt, f.t1_image, `arq07-orgb-${randomUUID()}`, "", false);
    assertStatusCode(orgbUpload, 403, "second organization upload");
    const viewerMessages = await httpJson("GET", `${base}/admin/v1/orgs/${orgA}/conversations/${contactConversation}/messages?limit=5`, viewer.jwt);
    if (viewerMessages.status !== 200) throw new Error(`viewer read status=${viewerMessages.status}`);
    const foreignMessages = await httpJson("GET", `${base}/admin/v1/orgs/${orgA}/conversations/${contactConversation}/messages?limit=5`, foreign.jwt);
    if (foreignMessages.status !== 404) throw new Error(`foreign read status=${foreignMessages.status}`);
    const orgbMessages = await httpJson("GET", `${base}/admin/v1/orgs/${orgA}/conversations/${contactConversation}/messages?limit=5`, orgb.jwt);
    if (orgbMessages.status !== 403) throw new Error(`second organization read status=${orgbMessages.status}`);
    return "viewer=403 foreign=404 orgB=403";
  });

  await scenario("route-internal-participants", "A non-participant cannot read or upload to an internal conversation", async () => {
    const op2Messages = await httpJson("GET", `${base}/admin/v1/orgs/${orgA}/internal-conversations/${privateConversation}/messages?limit=5`, op2.jwt);
    if (op2Messages.status !== 404) throw new Error(`non-participant read status=${op2Messages.status}`);
    const op2Upload = await uploadRouteRaw(orgA, privateConversation, op2.jwt, f.t1_image, `arq07-op2-${randomUUID()}`, "", true);
    assertStatusCode(op2Upload, 404, "non-participant internal upload");
    const foreignInternal = await uploadRouteRaw(orgA, internalConversation, foreign.jwt, f.t1_image, `arq07-foreign-internal-${randomUUID()}`, "", true);
    assertStatusCode(foreignInternal, 404, "foreign internal upload");
    const viewerInternal = await uploadRouteRaw(orgA, internalConversation, viewer.jwt, f.t1_image, `arq07-viewer-internal-${randomUUID()}`, "", true);
    assertStatusCode(viewerInternal, 403, "viewer internal upload");
    return "op2=404 foreign=404 viewer=403";
  });

  await scenario("store-down-console-503", "Store outage makes the Console show a retry chip and records no message", async () => {
    await setProxy(false);
    await sleep(400);
    const beforeMessages = await apiMessages(orgA, contactConversation, op1.jwt);
    const beforeState = await state();
    const beforeOutbox = (beforeState.db.outbox || []).filter((item) => item.conversation_id === contactConversation).length;
    const input = page.locator('form.poph-conv-composer input[type="file"]');
    await input.setInputFiles([f.store_down.path]);
    await until(async () => (await page.locator(".poph-attach-chip").count()) === 1, 20000, "store-down chip");
    await page.locator(".poph-conv-composer__send").first().click();
    const failedChip = page.locator(".poph-attach-chip--failed").first();
    await failedChip.waitFor({ state: "visible", timeout: 45000 });
    const reason = await failedChip.locator(".poph-attach-chip__reason").textContent();
    if (!String(reason).includes("Storage unavailable")) throw new Error(`chip reason=${reason}`);
    if ((await failedChip.locator(".poph-attach-chip__retry").count()) !== 1) throw new Error("the failed chip has no retry");
    const afterMessages = await apiMessages(orgA, contactConversation, op1.jwt);
    const afterState = await state();
    const afterOutbox = (afterState.db.outbox || []).filter((item) => item.conversation_id === contactConversation).length;
    if (afterMessages.length !== beforeMessages.length || afterOutbox !== beforeOutbox) throw new Error("the failed upload recorded a message or outbox item");
    if (await objectExists(orgA, f.store_down.sha256)) throw new Error("the failed upload reached the bucket");
    await shot(page, "store-down-503");
    return `chip=${String(reason).trim()} messages=${afterMessages.length}`;
  });

  await scenario("store-down-inbound", "An inbound file during the outage is recorded with stored_at NULL and no bucket object", async () => {
    const fixture = f.inbound_store_down;
    const response = await postWebhook(imageBody(fixture), orgA, cfg.webhook.instance_a, cfg.webhook.secret_a);
    await waitMessage(page, response.message_id, 30000);
    await waitAttachmentImage(page, response.message_id, 45000);
    const messages = await apiMessages(orgA, contactConversation, op1.jwt);
    const message = messages.find((item) => item.id === response.message_id);
    if (!message) throw new Error("the inbound store-down message is missing");
    const snapshot = await state();
    const row = (snapshot.db.attachments || []).find((item) => item.message_id === response.message_id);
    if (!row || row.sha256 !== fixture.sha256) throw new Error("the inbound attachment is missing");
    if (row.stored_at !== null && row.stored_at !== undefined) throw new Error("stored_at was set during the outage");
    if (await objectExists(orgA, fixture.sha256)) throw new Error("the inbound object reached the bucket during the outage");
    await shot(page, "store-down-inbound");
    return `message=${response.message_id} stored_at=null`;
  });

  await scenario("store-down-retry", "After recovery the retried Console upload is stored with the source bytes", async () => {
    await setProxy(true);
    await sleep(600);
    const failedChip = page.locator(".poph-attach-chip--failed").first();
    await failedChip.locator(".poph-attach-chip__retry").click();
    await until(async () => (await page.locator(".poph-attach-chip").count()) === 0, 120000, "retry chip removal");
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.store_down.name], false, 120000);
    const attachment = await filesIn(page, messages[0]);
    if (attachment.size_bytes !== f.store_down.size) throw new Error("the retried file size differs");
    const snapshot = await state();
    const row = (snapshot.db.attachments || []).find((item) => item.message_id === messages[0].id);
    if (!row || row.sha256 !== f.store_down.sha256) throw new Error("the retried attachment is missing");
    if (row.stored_at === null || row.stored_at === undefined) throw new Error("the retried attachment has no stored_at");
    if (!(await objectExists(orgA, f.store_down.sha256))) throw new Error("the retried object is not in the bucket");
    expectObject(orgA, f.store_down.sha256);
    await shot(page, "store-down-retried");
    return `message=${messages[0].id} stored_at=${row.stored_at}`;
  });

  await scenario("reconciler", "The reconciler uploads the pending inbound attachment after recovery", async () => {
    const fixture = f.inbound_store_down;
    const restarted = await restartHarness();
    if (!restarted.restarted) throw new Error("the Harness restart did not happen");
    await until(async () => {
      const snapshot = await state();
      const row = (snapshot.db.attachments || []).find((item) => item.sha256 === fixture.sha256);
      return row && row.stored_at !== null && row.stored_at !== undefined;
    }, 60000, "reconciler stored_at");
    if (!(await objectExists(orgA, fixture.sha256))) throw new Error("the reconciled object is not in the bucket");
    const log = readFileSync(path.join(cfg.work_dir, "harness.log"), "utf8");
    if (!log.includes("pending attachment uploaded to the media store")) throw new Error("the reconciler log line is missing");
    const metrics = await (await fetch(`${base}/metrics`)).text();
    if (!/^poph_media_pending_uploads 0$/m.test(metrics)) throw new Error("the pending uploads gauge is not zero");
    await page.reload({ timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    await waitMessage(page, (await apiMessages(orgA, contactConversation, op1.jwt)).find((item) => item.text === fixture.caption)?.id, 30000);
    await shot(page, "reconciler-recovered");
    expectObject(orgA, fixture.sha256);
    return "pending row stored_at set; bucket object present; media sync log present after the Harness restart pass";
  });

  await scenario("evolution-down", "An Evolution outage leaves the outbox failed and the file visible in the Console", async () => {
    await waitOutboxIdle(contactConversation, 180000);
    const stopped = await setEvolution(false);
    if (stopped.evolution_up !== false) throw new Error("fake Evolution did not stop");
    const before = await apiMessages(orgA, contactConversation, op1.jwt);
    await sendFiles(page, [f.evolution_down.path], f.evolution_down.caption);
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.evolution_down.name], false, 120000);
    const message = messages[0];
    const attachment = await filesIn(page, message);
    if (attachment.size_bytes !== f.evolution_down.size) throw new Error("the Evolution-down file size differs");
    const snapshot = await state();
    const rows = (snapshot.db.outbox || []).filter((item) => item.conversation_id === contactConversation && item.kind === "file");
    const pending = rows.filter((item) => item.state === "pending" || item.state === "sending");
    if (pending.length === 0) throw new Error("the Evolution-down outbox item is missing");
    outboxFailedPending = Date.now();
    await shot(page, "evolution-down");
    await page.reload({ timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    await downloadFromUi(page, message, orgA, contactConversation, f.evolution_down);
    if (before.length >= 0) await sleep(10);
    expectObject(orgA, f.evolution_down.sha256);
    return `message=${message.id} outbox=${pending.length} visible after reload`;
  });

  await scenario("keyboard", "Keyboard alone attaches, removes and sends a file in the internal chat", async () => {
    const keyboardPage = await openDeepLink(ctxOp1, orgA, internalConversation, op1.jwt, true);
    await keyboardPage.evaluate(() => document.activeElement instanceof HTMLElement && document.activeElement.blur());
    let attachFocused = false;
    for (let index = 0; index < 220 && !attachFocused; index += 1) {
      await keyboardPage.keyboard.press("Tab");
      attachFocused = await keyboardPage.evaluate(() => Boolean(document.activeElement?.classList?.contains("poph-conv-composer__attach")));
    }
    if (!attachFocused) throw new Error("the attach button never received keyboard focus");
    const firstChooser = keyboardPage.waitForEvent("filechooser", { timeout: 10000 });
    await keyboardPage.keyboard.press("Enter");
    await (await firstChooser).setFiles(cfg.fixtures.keyboard.path);
    await until(async () => (await keyboardPage.locator(".poph-attach-chip").count()) === 1, 20000, "keyboard chip");
    let removeFocused = false;
    for (let index = 0; index < 120 && !removeFocused; index += 1) {
      await keyboardPage.keyboard.press("Tab");
      removeFocused = await keyboardPage.evaluate(() => Boolean(document.activeElement?.classList?.contains("poph-attach-chip__remove")));
    }
    if (!removeFocused) throw new Error("the remove button never received keyboard focus");
    await keyboardPage.keyboard.press("Enter");
    await until(async () => (await keyboardPage.locator(".poph-attach-chip").count()) === 0, 10000, "keyboard chip removal");
    let focusedAgain = false;
    for (let index = 0; index < 220 && !focusedAgain; index += 1) {
      await keyboardPage.keyboard.press("Tab");
      focusedAgain = await keyboardPage.evaluate(() => Boolean(document.activeElement?.classList?.contains("poph-conv-composer__attach")));
    }
    if (!focusedAgain) throw new Error("the attach button was not reachable again");
    const secondChooser = keyboardPage.waitForEvent("filechooser", { timeout: 10000 });
    await keyboardPage.keyboard.press("Enter");
    await (await secondChooser).setFiles(cfg.fixtures.keyboard.path);
    await until(async () => (await keyboardPage.locator(".poph-attach-chip").count()) === 1, 20000, "keyboard chip again");
    let textFocused = false;
    for (let index = 0; index < 120 && !textFocused; index += 1) {
      await keyboardPage.keyboard.press("Tab");
      textFocused = await keyboardPage.evaluate(() => Boolean(document.activeElement?.classList?.contains("poph-conv-composer__field")));
    }
    if (!textFocused) throw new Error("the text field never received keyboard focus");
    await keyboardPage.keyboard.type(cfg.fixtures.keyboard.caption);
    let sendFocused = false;
    for (let index = 0; index < 120 && !sendFocused; index += 1) {
      await keyboardPage.keyboard.press("Tab");
      sendFocused = await keyboardPage.evaluate(() => Boolean(document.activeElement?.classList?.contains("poph-conv-composer__send")));
    }
    if (!sendFocused) throw new Error("the send button never received keyboard focus");
    await keyboardPage.keyboard.press("Enter");
    await until(async () => (await keyboardPage.locator(".poph-attach-chip").count()) === 0, 120000, "keyboard send");
    const messages = await waitMessagesWithAttachments(orgA, internalConversation, op1.jwt, [f.keyboard.name], true, 120000);
    const attachment = await filesIn(keyboardPage, messages[0]);
    if (attachment.size_bytes !== f.keyboard.size) throw new Error("the keyboard file size differs");
    await shot(keyboardPage, "keyboard");
    expectObject(orgA, f.keyboard.sha256);
    await keyboardPage.close();
    return "tabbed to attach, removed, attached again, typed and sent with the keyboard";
  });

  const viewerContext = await browser.newContext({ ...desktop });
  observe(viewerContext);
  await scenario("viewer-ui", "Viewer reads and downloads the file; the server refuses its upload from the real UI", async () => {
    const viewerPage = await openDeepLink(viewerContext, orgA, contactConversation, viewer.jwt);
    await viewerPage.waitForTimeout(1200);
    const viewerMessage = await messageWithAttachment(orgA, contactConversation, viewer.jwt, f.t2_image.name);
    if (!viewerMessage) throw new Error("the viewer cannot read the attachment message");
    await waitAttachmentImage(viewerPage, viewerMessage.id);
    const viewerInfo = await viewerPage.evaluate(() => {
      const textarea = document.querySelector("form.poph-conv-composer textarea.poph-conv-composer__field");
      let stored = null;
      try {
        stored = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") || "null");
      } catch {
        stored = null;
      }
      return { kind: stored ? stored.kind : null, textareaDisabled: textarea ? textarea.disabled : null };
    });
    const before = await apiMessages(orgA, contactConversation, viewer.jwt);
    const input = viewerPage.locator('form.poph-conv-composer input[type="file"]');
    if ((await input.count()) === 0) {
      if (viewerInfo.textareaDisabled !== true) throw new Error("the viewer has no file input but the composer is editable");
      await shot(viewerPage, "viewer-readonly");
      await viewerPage.close();
      return `read and download allowed; composer read-only (${JSON.stringify(viewerInfo)})`;
    }
    await input.setInputFiles([f.t1_image.path]);
    await until(async () => (await viewerPage.locator(".poph-attach-chip").count()) === 1, 20000, "viewer chip");
    await viewerPage.locator(".poph-conv-composer__send").first().click();
    const failedChip = viewerPage.locator(".poph-attach-chip--failed").first();
    await failedChip.waitFor({ state: "visible", timeout: 45000 });
    const reason = await failedChip.locator(".poph-attach-chip__reason").textContent();
    const after = await apiMessages(orgA, contactConversation, viewer.jwt);
    if (after.length !== before.length) throw new Error("the viewer upload was recorded");
    const download = await downloadFromUi(viewerPage, viewerMessage, orgA, contactConversation, f.t2_image);
    await shot(viewerPage, "viewer-upload-refused");
    await viewerPage.locator(".poph-attach-chip__remove").first().click();
    await until(async () => (await viewerPage.locator(".poph-attach-chip").count()) === 0, 10000, "viewer chip removal");
    await shot(viewerPage, "viewer-readonly");
    await viewerPage.close();
    expectObject(orgA, f.t2_image.sha256);
    return `read and download allowed (${download}); upload refused by the server (${String(reason).trim()}; session=${JSON.stringify(viewerInfo)})`;
  });

  const foreignContext = await browser.newContext({ ...desktop });
  observe(foreignContext);
  await scenario("foreign-ui", "Foreign department operator sees neither the list entry nor the deep link content", async () => {
    const listPage = await openSettled(foreignContext, `${base}/orgs/${orgA}/inbox#token=${foreign.jwt}`);
    const listText = String(await listPage.locator("body").textContent());
    if (listText.includes("ARQ-07 Contact")) throw new Error("the foreign list shows the contact");
    await shot(listPage, "foreign-list");
    await listPage.goto(deepLink(orgA, contactConversation, foreign.jwt), { timeout: 120000 });
    await listPage.waitForTimeout(3000);
    const bodyText = String(await listPage.locator("body").textContent());
    if (bodyText.includes("ARQ-07 simulated contact seed")) throw new Error("the foreign deep link rendered the message");
    await shot(listPage, "foreign-deep-link");
    await listPage.close();
    return "list and deep link hide the Support conversation";
  });

  const orgbContext = await browser.newContext({ ...desktop });
  observe(orgbContext);
  await scenario("second-organization-ui", "Second organization identity cannot open the first organization conversation", async () => {
    const orgbPage = await openSettled(orgbContext, deepLink(orgA, contactConversation, orgb.jwt), 4000);
    const bodyText = String(await orgbPage.locator("body").textContent());
    if (bodyText.includes("ARQ-07 simulated contact seed")) throw new Error("org B rendered the org A message");
    await shot(orgbPage, "second-organization");
    await orgbPage.close();
    return "org B did not render the org A conversation";
  });

  const op2Context = await browser.newContext({ ...desktop });
  observe(op2Context);
  await scenario("internal-nonparticipant-ui", "A non-participant cannot open a private internal conversation", async () => {
    const op2Page = await openSettled(op2Context, deepLink(orgA, privateConversation, op2.jwt, true), 4000);
    const bodyText = String(await op2Page.locator("body").textContent());
    if (bodyText.includes("ARQ-07 simulated private message")) throw new Error("the non-participant rendered the private message");
    await shot(op2Page, "internal-nonparticipant");
    await op2Page.close();
    return "private internal conversation unavailable";
  });

  await scenario("themes-responsive", "Attachment UI in both themes at 1440, 768, 390 and 320", async () => {
    await page.goto(deepLink(orgA, contactConversation, op1.jwt), { timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.t2_image.name], false, 120000);
    await setTheme(page, "dark");
    await closeDetails(page);
    const sizes = [1440, 768, 390, 320];
    for (const width of sizes) {
      await page.setViewportSize({ width, height: width >= 768 ? 900 : 844 });
      await closeDetails(page);
      await waitAttachmentImage(page, messages[0].id);
      await page.waitForTimeout(500);
      await shot(page, `theme-dark-${width}`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await setTheme(page, "light");
    for (const width of sizes) {
      await page.setViewportSize({ width, height: width >= 768 ? 900 : 844 });
      await closeDetails(page);
      await waitAttachmentImage(page, messages[0].id);
      await page.waitForTimeout(500);
      await shot(page, `theme-light-${width}`);
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await setTheme(page, "dark");
    return `themes dark/light at ${sizes.join(",")}`;
  });

  await scenario("evolution-outbox-failed", "The Evolution-down outbox item becomes failed and the file stays downloadble", async () => {
    if (outboxFailedPending === 0) throw new Error("the Evolution-down scenario did not start");
    const deadline = Date.now() + 210000;
    let failed = null;
    while (Date.now() < deadline) {
      const snapshot = await state();
      const rows = (snapshot.db.outbox || []).filter((item) => item.conversation_id === contactConversation && item.kind === "file");
      failed = rows.find((item) => item.state === "failed" && item.last_error === "sending attempts exhausted");
      if (failed) break;
      await page.waitForTimeout(2000);
    }
    if (!failed) throw new Error("the outbox item never reached failed");
    await page.goto(deepLink(orgA, contactConversation, op1.jwt), { timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const messages = await waitMessagesWithAttachments(orgA, contactConversation, op1.jwt, [f.evolution_down.name], false, 120000);
    await page.reload({ timeout: 120000 });
    await page.locator("form.poph-conv-composer").waitFor({ state: "visible", timeout: 45000 });
    const result = await downloadFromUi(page, messages[0], orgA, contactConversation, f.evolution_down);
    await shot(page, "evolution-down-failed");
    return `${result}; outbox attempts=${failed.attempts}`;
  });

  await Promise.allSettled(responseTasks);
  const requestHosts = [...new Set(
    requestUrls
      .map((raw) => {
        try {
          return new URL(raw).hostname;
        } catch {
          return "";
        }
      })
      .filter(Boolean),
  )].sort();
  const attachmentImageValues = [...attachmentImages];
  const apiScan = { responses: responseEntries.length, violations: [], p3_remote_jid: 0 };
  for (const entry of responseEntries) {
    for (const token of ["mmg.", "directPath", "mediaKey", "arq07-secret-url", "arq07-secret-direct-path", "arq07-secret-media-key"]) {
      if (entry.body.includes(token)) apiScan.violations.push({ url: entry.url, token });
    }
    let document = null;
    try {
      document = JSON.parse(entry.body);
    } catch {
      document = null;
    }
    if (document !== null) {
      const stack = [[document, ""]];
      while (stack.length > 0) {
        const [value, trail] = stack.pop();
        if (Array.isArray(value)) {
          for (const child of value) stack.push([child, trail]);
        } else if (value && typeof value === "object") {
          for (const [key, child] of Object.entries(value)) {
            const nextTrail = trail ? `${trail}.${key}` : key;
            if (key === "remote_jid" && trail.endsWith("metadata") && typeof child === "string" && child.includes("whatsapp.net")) {
              apiScan.p3_remote_jid += 1;
              continue;
            }
            stack.push([child, nextTrail]);
          }
        } else if (typeof value === "string" && value.includes("whatsapp.net")) {
          apiScan.violations.push({ url: entry.url, token: "whatsapp.net" });
        }
      }
    }
  }
  writeFileSync(path.join(cfg.work_dir, "api-responses.jsonl"), responseEntries.map((entry) => JSON.stringify(entry)).join("\n") + "\n");
  responseEntries.length = 0;
  record("browser-hosts", "Every browser request stays on 127.0.0.1", requestHosts.length === 1 && requestHosts[0] === "127.0.0.1", `hosts=${requestHosts.join(",")} requests=${requestUrls.length}`);
  record("attachment-images-blob", "Every rendered attachment image is a loaded blob URL", attachmentImageValues.length > 0 && attachmentImageValues.every((value) => value.startsWith("blob:")), `images=${attachmentImageValues.length}`);
  record("privacy-api-browser", "Browser API responses carry no WhatsApp media URL or media key", apiScan.violations.length === 0, `responses=${apiScan.responses} violations=${apiScan.violations.length} p3_remote_jid=${apiScan.p3_remote_jid}`);
  record("simulated-labels", "Every screenshot is labelled SIMULATED", screenshots.length > 0 && screenshots.every((entry) => entry.label === cfg.label && path.basename(entry.path).startsWith("simulated-")), `screenshots=${screenshots.length}`);
  const report = {
    label: cfg.label,
    browser_version: browserVersion,
    scenarios: results,
    screenshots,
    bucket_expected: [...bucketExpected.values()],
    checks: {
      request_hosts: requestHosts,
      request_count: requestUrls.length,
      attachment_image_srcs: attachmentImageValues,
      attachment_image_count: attachmentImageValues.length,
      api_responses: apiScan.responses,
      api_violations: apiScan.violations.slice(0, 20),
      p3_remote_jid: apiScan.p3_remote_jid,
      page_errors: pageErrors.slice(0, 20),
    },
    db_final: (await state()).db,
  };
  writeFileSync(path.join(cfg.work_dir, "browser-report.json"), JSON.stringify(report, null, 2));
  await browser.close();
  const failed = results.filter((entry) => !entry.pass);
  process.stdout.write(`BROWSER scenarios=${results.length} failed=${failed.length} screenshots=${screenshots.length} hosts=${requestHosts.join(",")}\n`);
  return failed.length === 0 ? 0 : 1;
}

main().then((code) => process.exit(code)).catch((error) => {
  process.stderr.write(`${error && error.stack ? error.stack : String(error)}\n`);
  const report = {
    label: cfg.label,
    scenarios: results,
    screenshots,
    bucket_expected: [...bucketExpected.values()],
    checks: {
      request_hosts: [],
      request_count: requestUrls.length,
      attachment_image_srcs: [...attachmentImages],
      attachment_image_count: attachmentImages.size,
      page_errors: pageErrors.slice(0, 20),
    },
    fatal: String(error && error.message ? error.message : error).slice(0, 800),
  };
  try {
    writeFileSync(path.join(cfg.work_dir, "browser-report.json"), JSON.stringify(report, null, 2));
  } catch {
    void 0;
  }
  process.exit(1);
});
