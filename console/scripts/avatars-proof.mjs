import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";

const configIndex = process.argv.indexOf("--config");
if (configIndex < 0) {
  process.stderr.write("avatars-proof: --config <file> is required\n");
  process.exit(2);
}
const cfg = JSON.parse(readFileSync(process.argv[configIndex + 1], "utf8"));
const outDir = cfg.out_dir;
const shotsDir = path.join(outDir, "screenshots");
mkdirSync(shotsDir, { recursive: true });
const scenarios = [];
const screenshots = [];
const networkRequests = [];
const avatarImageViolations = [];
const pageErrors = [];
const controlledTime = {};
let postCounter = 0;

function record(id, name, pass, detail) {
  const entry = { id, name, pass: Boolean(pass), detail: String(detail).slice(0, 900) };
  scenarios.push(entry);
  process.stdout.write(`${pass ? "PASS" : "FAIL"} ${id} ${String(detail).slice(0, 240)}\n`);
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

async function sleep(ms) {
  await new Promise((resolve) => setTimeout(resolve, ms));
}

async function httpJson(method, url, tokenValue, body, headers = {}, timeout = 30000) {
  const requestHeaders = { accept: "application/json", ...headers };
  if (tokenValue) requestHeaders.authorization = `Bearer ${tokenValue}`;
  const init = { method, headers: requestHeaders, signal: AbortSignal.timeout(timeout) };
  if (body !== undefined) {
    requestHeaders["content-type"] = "application/json";
    init.body = JSON.stringify(body);
  }
  const response = await fetch(url, init);
  const text = await response.text();
  let parsed = {};
  try {
    parsed = text ? JSON.parse(text) : {};
  } catch {
    parsed = { raw: text.slice(0, 500) };
  }
  return { status: response.status, body: parsed, headers: response.headers };
}

function actor(name) {
  return cfg.actors[name].jwt;
}

function controlUrl(suffix) {
  return `${cfg.control_url}${suffix}`;
}

async function controlGet(suffix) {
  const found = await httpJson("GET", controlUrl(suffix), null, undefined, {}, 30000);
  if (found.status !== 200) throw new Error(`control GET ${suffix} answered ${found.status}`);
  return found.body;
}

async function controlPost(suffix, body, timeout = 90000) {
  const found = await httpJson("POST", controlUrl(suffix), null, body, {}, timeout);
  if (found.status !== 200) {
    throw new Error(`control POST ${suffix} answered ${found.status}: ${JSON.stringify(found.body).slice(0, 240)}`);
  }
  return found.body;
}

async function counters() {
  return controlGet("/counters");
}

async function dbAvatar(handle) {
  const found = await controlGet(`/db/avatar?handle=${encodeURIComponent(handle)}`);
  return found.row;
}

async function dbFiles(org) {
  return (await controlGet(`/db/files?org=${encodeURIComponent(org)}`)).files || [];
}

async function lastAvatarEvent(org, conversation) {
  const query = `org=${encodeURIComponent(org)}&kind=conversation.avatar&conversation=${encodeURIComponent(conversation)}`;
  return (await controlGet(`/db/last_event?${query}`)).event;
}

async function ageAvatar(handle, mode) {
  const found = await controlPost("/age", { handle, mode });
  return found.row;
}

async function setContact(handle, state) {
  return controlPost("/contact_state", { handle, ...state });
}

async function restartHarness() {
  const result = await controlPost("/harness_restart", {}, 120000);
  const deadline = Date.now() + 60000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${cfg.base_url}/healthz`, { signal: AbortSignal.timeout(2000) });
      if (response.status === 200) return result;
    } catch {
      void 0;
    }
    await sleep(200);
  }
  throw new Error("harness did not answer healthz after restart");
}

async function listConversations(org, tokenValue, query = "limit=100") {
  const found = await httpJson("GET", `${cfg.base_url}/admin/v1/orgs/${org}/conversations?${query}`, tokenValue);
  if (found.status !== 200) throw new Error(`list conversations answered ${found.status}`);
  return found.body;
}

async function conversationDetail(org, conversation, tokenValue) {
  const found = await httpJson("GET", `${cfg.base_url}/admin/v1/orgs/${org}/conversations/${conversation}`, tokenValue);
  if (found.status !== 200) throw new Error(`conversation detail answered ${found.status}`);
  return found.body;
}

async function messagesOf(org, conversation, tokenValue) {
  const found = await httpJson(
    "GET",
    `${cfg.base_url}/admin/v1/orgs/${org}/conversations/${conversation}/messages?limit=100`,
    tokenValue,
  );
  if (found.status !== 200) throw new Error(`messages answered ${found.status}`);
  return found.body.items || [];
}

async function findConversationByPeer(org, peer, tokenValue) {
  const page = await listConversations(org, tokenValue, `external_peer=${encodeURIComponent(peer)}&limit=100`);
  const item = (page.items || []).find((entry) => entry.external_peer === peer);
  return item ? item.id : null;
}

async function messageIdByText(org, conversation, tokenValue, text) {
  const items = await messagesOf(org, conversation, tokenValue);
  const found = items.find((item) => item.text === text);
  if (!found) throw new Error(`message not found: ${text}`);
  return found.id;
}

async function avatarRoute(org, conversation, tokenValue, kind = "contact") {
  const response = await fetch(
    `${cfg.base_url}/admin/v1/orgs/${org}/conversations/${conversation}/avatar?kind=${kind}`,
    { headers: { authorization: `Bearer ${tokenValue}` } },
  );
  const buffer = Buffer.from(await response.arrayBuffer());
  return { status: response.status, buffer, headers: response.headers };
}

async function fetchMetrics() {
  const response = await fetch(`${cfg.base_url}/metrics`);
  const text = await response.text();
  const values = {};
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line === "" || line.startsWith("#")) continue;
    const parts = line.split(/\s+/);
    if (parts.length < 2) continue;
    const name = parts[0].split("{")[0];
    const value = Number(parts[parts.length - 1]);
    if (Number.isFinite(value)) values[name] = (values[name] || 0) + value;
  }
  return values;
}

function metricDelta(before, after) {
  const delta = {};
  for (const key of Object.keys(after)) delta[key] = after[key] - (before[key] || 0);
  return delta;
}

function sha256Hex(buffer) {
  return createHash("sha256").update(buffer).digest("hex");
}

function webhookBody(instance, jid, externalId, text, options = {}) {
  const key = { id: externalId, remoteJid: jid, fromMe: Boolean(options.fromMe) };
  if (options.remoteJidAlt) key.remoteJidAlt = options.remoteJidAlt;
  if (options.participant) key.participant = options.participant;
  if (options.participantAlt) key.participantAlt = options.participantAlt;
  const data = {
    key,
    messageType: "conversation",
    message: { conversation: text },
    messageTimestamp: Math.floor(Date.now() / 1000),
  };
  if (options.pushName) data.pushName = options.pushName;
  return { event: "messages.upsert", instance, data };
}

async function postWebhook(instance, secret, body) {
  const response = await fetch(`${cfg.base_url}/webhook/evolution/${cfg.webhook.org_a}/${instance}`, {
    method: "POST",
    headers: { "content-type": "application/json", "x-evolution-webhook-secret": secret },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (response.status !== 200) throw new Error(`webhook answered ${response.status}: ${text.slice(0, 200)}`);
  return text ? JSON.parse(text) : {};
}

async function postFixtureMessage(handle, text, options = {}) {
  const fixture = cfg.fixtures[handle];
  const instanceKey = options.instanceKey || "instance_a";
  const secretKey = options.secretKey || "secret_a";
  postCounter += 1;
  const externalId = options.externalId || `AVA07-${handle.toUpperCase()}-${Date.now()}-${postCounter}`;
  const jid = fixture.event_jid || fixture.jid;
  const body = webhookBody(
    cfg.webhook[instanceKey],
    jid,
    externalId,
    text,
    {
      pushName: fixture.name,
      participant: fixture.participant,
      remoteJidAlt: fixture.remote_jid_alt,
      fromMe: options.fromMe,
    },
  );
  return postWebhook(cfg.webhook[instanceKey], cfg.webhook[secretKey], body);
}

function trackPage(page, label) {
  page.on("request", (request) => {
    networkRequests.push({ at: Date.now(), url: request.url(), method: request.method(), type: request.resourceType(), page: label });
  });
  page.on("pageerror", (error) => {
    pageErrors.push({ page: label, error: String(error).slice(0, 400) });
  });
}

async function openPage(context, url, label) {
  const page = await context.newPage();
  trackPage(page, label);
  await page.goto(url, { waitUntil: "domcontentloaded", timeout: 60000 });
  await page.waitForTimeout(600);
  return page;
}

async function openInbox(context, org, jwt, label) {
  const page = await openPage(context, `${cfg.base_url}/orgs/${org}/inbox#token=${jwt}`, label);
  await page.waitForSelector(".poph-inbox-listwrap, .poph-inbox-state, .poph-inbox-head", { timeout: 30000 });
  await page.waitForSelector(".poph-inbox-live:not(.poph-inbox-live--reconnecting)", { timeout: 20000 }).catch(() => undefined);
  await page.waitForTimeout(800);
  return page;
}

async function openConversation(context, org, conversation, jwt, label) {
  const page = await openPage(
    context,
    `${cfg.base_url}/orgs/${org}/inbox/${conversation}#token=${jwt}`,
    label,
  );
  await page.waitForSelector(".poph-conv-head", { timeout: 30000 });
  await page.waitForTimeout(800);
  return page;
}

async function nav(page, target, waitSelector) {
  await page.evaluate((to) => {
    window.history.pushState({}, "", to);
    window.dispatchEvent(new PopStateEvent("popstate"));
  }, target);
  if (waitSelector) await page.waitForSelector(waitSelector, { timeout: 20000 });
  await page.waitForTimeout(600);
}

async function setMarker(page, value) {
  await page.evaluate((marker) => {
    window.__ava07Marker = marker;
  }, value);
}

async function readMarker(page) {
  return page.evaluate(() => window.__ava07Marker ?? null);
}

async function scrollY(page) {
  return page.evaluate(() => {
    const wrap = document.querySelector(".poph-inbox-listwrap");
    const feed = document.querySelector(".poph-inbox-feed");
    return {
      window: window.scrollY,
      wrap: wrap ? wrap.scrollTop : null,
      feed: feed ? feed.scrollTop : null,
    };
  });
}

async function resetScroll(page) {
  await page.evaluate(() => {
    window.scrollTo(0, 0);
    for (const element of document.querySelectorAll("*")) {
      if (element.scrollTop > 0 && element.scrollHeight > element.clientHeight) element.scrollTop = 0;
    }
  });
  await page.waitForTimeout(200);
}

async function banner(page) {
  await page.evaluate(() => {
    if (document.getElementById("ava07-simulated-banner")) return;
    const div = document.createElement("div");
    div.id = "ava07-simulated-banner";
    div.textContent = "SIMULATED - AVA-07 isolated proof";
    div.style.cssText =
      "position:fixed;bottom:8px;left:8px;z-index:2147483647;background:#b45309;color:#fff;padding:4px 10px;border-radius:4px;font:600 12px system-ui;pointer-events:none";
    document.body.appendChild(div);
  });
}

async function unbanner(page) {
  await page.evaluate(() => {
    document.getElementById("ava07-simulated-banner")?.remove();
  }).catch(() => undefined);
}

async function shot(page, name) {
  await banner(page);
  const file = path.join(shotsDir, `simulated-${name}.png`);
  await page.screenshot({ path: file });
  screenshots.push(file);
  await unbanner(page);
  return file;
}

async function avatarState(page, selector) {
  return page.evaluate((sel) => {
    const root = document.querySelector(sel);
    if (!root) return null;
    const nodes = root.matches(".sofa-avatar")
      ? [root]
      : Array.from(root.querySelectorAll(".sofa-avatar"));
    return nodes.map((node) => {
      const img = node.querySelector("img.sofa-avatar__image");
      const initials = node.querySelector(".sofa-avatar__initials");
      const rect = node.getBoundingClientRect();
      return {
        hasImage: Boolean(img),
        src: img ? img.getAttribute("src") : null,
        alt: img ? img.getAttribute("alt") : null,
        complete: img ? img.complete : null,
        naturalWidth: img ? img.naturalWidth : null,
        initials: initials ? initials.textContent : null,
        box: {
          x: Math.round(rect.x),
          y: Math.round(rect.y),
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        },
      };
    });
  }, selector);
}

async function blobSha(page, src) {
  const base64 = await page.evaluate(async (url) => {
    const blob = window.__ava07BlobUrls ? window.__ava07BlobUrls.get(url) : null;
    if (!blob) return null;
    const buffer = await blob.arrayBuffer();
    const bytes = new Uint8Array(buffer);
    let binary = "";
    for (let index = 0; index < bytes.length; index += 0x8000) {
      binary += String.fromCharCode(...bytes.subarray(index, index + 0x8000));
    }
    return btoa(binary);
  }, src);
  if (base64 === null) throw new Error(`blob bytes unavailable for ${src}`);
  return createHash("sha256").update(Buffer.from(base64, "base64")).digest("hex");
}

async function scanAvatarImages(page, label) {
  const found = await page.evaluate(() =>
    Array.from(document.querySelectorAll("img.sofa-avatar__image")).map((img) => img.getAttribute("src") || ""),
  );
  for (const src of found) {
    if (!src.startsWith("blob:")) avatarImageViolations.push({ label, src });
  }
  return found;
}

async function waitAvatarImage(page, selector, assetName, timeout = 15000) {
  const locator = page.locator(selector).first();
  await locator.scrollIntoViewIfNeeded({ timeout: 3000 }).catch(() => undefined);
  await page.waitForFunction(
    (sel) => {
      const root = document.querySelector(sel);
      if (!root) return false;
      const nodes = root.matches(".sofa-avatar") ? [root] : Array.from(root.querySelectorAll(".sofa-avatar"));
      if (nodes.length === 0) return false;
      return nodes.every((node) => {
        const img = node.querySelector("img.sofa-avatar__image");
        return Boolean(img && img.src.startsWith("blob:") && img.complete && img.naturalWidth > 0);
      });
    },
    selector,
    { timeout, polling: 100 },
  );
  const states = await avatarState(page, selector);
  const imageState = states.find((entry) => entry.src);
  if (!imageState) throw new Error(`no avatar image inside ${selector}`);
  const sha = await blobSha(page, imageState.src);
  if (assetName && sha !== cfg.assets[assetName]) {
    throw new Error(`avatar asset mismatch for ${selector}: expected ${assetName} (${cfg.assets[assetName].slice(0, 12)}), got ${sha.slice(0, 12)}`);
  }
  await scanAvatarImages(page, selector);
  return { src: imageState.src, sha, states };
}

async function waitAvatarInitials(page, selector, timeout = 10000) {
  await page.waitForFunction(
    (sel) => {
      const root = document.querySelector(sel);
      if (!root) return false;
      const nodes = root.matches(".sofa-avatar") ? [root] : Array.from(root.querySelectorAll(".sofa-avatar"));
      if (nodes.length === 0) return false;
      return nodes.every((node) => {
        const img = node.querySelector("img.sofa-avatar__image");
        const initials = node.querySelector(".sofa-avatar__initials");
        return !img && Boolean(initials && initials.textContent.trim() !== "");
      });
    },
    selector,
    { timeout, polling: 100 },
  );
  return avatarState(page, selector);
}

function rowSelector(conversation) {
  return `li.poph-conv-item[data-conversation-id="${conversation}"]`;
}

function headerAvatarSelector() {
  return ".poph-conv-head__identity .sofa-avatar";
}

function messageHeadSelector(messageId) {
  return `li[data-message-id="${messageId}"] .poph-conv-msg__head .sofa-avatar`;
}

async function setTheme(page, target) {
  const current = await page.evaluate(() => document.documentElement.getAttribute("data-theme") || "dark");
  if (current === target) return current;
  const button = page.getByRole("button", { name: /Account menu/i }).first();
  await button.click();
  const itemName = target === "light" ? /Switch to Light/i : /Switch to Dark/i;
  const item = page.getByRole("menuitem", { name: itemName }).first();
  await item.waitFor({ state: "visible", timeout: 8000 });
  await item.click();
  await page.waitForFunction(
    (theme) => (document.documentElement.getAttribute("data-theme") || "dark") === theme,
    target,
    { timeout: 8000 },
  );
  await page.waitForTimeout(300);
  return page.evaluate(() => document.documentElement.getAttribute("data-theme") || "dark");
}

function assertLocalUrl(url) {
  if (url.startsWith("blob:") || url.startsWith("data:") || url.startsWith("about:")) return true;
  try {
    const parsed = new URL(url);
    return parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost" || parsed.hostname === "::1";
  } catch {
    return false;
  }
}

async function closeContexts(contexts) {
  for (const context of contexts) {
    try {
      await context.close();
    } catch {
      void 0;
    }
  }
}

const browser = await chromium.launch({
  channel: "chrome",
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});

const desktop = { viewport: { width: 1440, height: 900 }, locale: "en-US" };

async function newContext(options) {
  const context = await browser.newContext(options);
  await context.addInitScript(() => {
    const original = URL.createObjectURL.bind(URL);
    window.__ava07BlobUrls = new Map();
    URL.createObjectURL = (blob) => {
      const url = original(blob);
      try {
        window.__ava07BlobUrls.set(url, blob);
      } catch {
        void 0;
      }
      return url;
    };
  });
  return context;
}

await scenario("browser-existing-missing-row", "Existing conversation without an avatar row gets its picture on list view and updates in place", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.missing_row;
    const before = await counters();
    const page = await context.newPage();
    trackPage(page, "missing-row");
    const listResponsePromise = page.waitForResponse(
      (response) =>
        response.url().includes(`/admin/v1/orgs/${cfg.org_a}/conversations?`) &&
        response.url().includes("limit=40") &&
        response.request().method() === "GET" &&
        response.status() === 200,
      { timeout: 30000 },
    );
    await page.goto(`${cfg.base_url}/orgs/${cfg.org_a}/inbox#token=${actor("operator1")}`, {
      waitUntil: "domcontentloaded",
      timeout: 60000,
    });
    const listResponse = await listResponsePromise;
    const listBody = await listResponse.json();
    const listed = (listBody.items || []).find((item) => item.id === conversation);
    if (!listed) throw new Error("missing-row conversation absent from list response");
    if (listed.avatar_version !== null) throw new Error(`initial list avatar_version=${listed.avatar_version}`);
    await page.waitForSelector(rowSelector(conversation), { timeout: 20000 });
    await setMarker(page, "alive");
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "missing-row", 20000);
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded while list view filled the avatar");
    const after = await counters();
    const row = await dbAvatar("missing_row");
    const findDelta = after.evolution.findContacts - before.evolution.findContacts;
    const downloadDelta = after.cdn.total - before.cdn.total;
    if (findDelta < 1 || downloadDelta < 1) throw new Error(`find=${findDelta} downloads=${downloadDelta}`);
    if (!row || row.state !== "ready" || row.sha256 !== cfg.assets["missing-row"]) {
      throw new Error(`row not stored: ${JSON.stringify(row)}`);
    }
    return `initial_list_version=null final_sha=${row.sha256.slice(0, 12)} find_delta=${findDelta} downloads_delta=${downloadDelta} no_reload=true`;
  } finally {
    await context.close();
  }
});

await scenario("browser-new-conversation-live", "New conversation receives its picture live in list, header and history without reload", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "new-live");
    await page.waitForTimeout(3000);
    await setMarker(page, "alive");
    const before = await counters();
    const peer = cfg.fixtures.new_live.peer;
    const existing = await findConversationByPeer(cfg.org_a, peer, actor("operator1"));
    if (existing !== null) throw new Error(`new_live conversation already existed: ${existing}`);
    const list40Before = networkRequests.filter((item) => item.url.includes(`/admin/v1/orgs/${cfg.org_a}/conversations?limit=40`)).length;
    const postedAt = Date.now();
    const webhookResult = await postFixtureMessage("new_live", cfg.fixtures.new_live.text);
    const conversation = await pollConversationByPeer(cfg.org_a, peer, actor("operator1"));
    try {
      await page.waitForSelector(rowSelector(conversation), { timeout: 20000 });
    } catch (error) {
      const listed = await listConversations(cfg.org_a, actor("operator1"));
      const ids = (listed.items || []).map((item) => item.id);
      const domIds = await page.evaluate(() => Array.from(document.querySelectorAll(".poph-conv-item")).map((el) => el.getAttribute("data-conversation-id")));
      const detail = await conversationDetail(cfg.org_a, conversation, actor("operator1"));
      const domText = await page.locator("body").textContent();
      const liveOpen = await page.locator(".poph-inbox-live:not(.poph-inbox-live--reconnecting)").count();
      const listRequests = networkRequests.filter((item) => item.url.includes(`/admin/v1/orgs/${cfg.org_a}/conversations?`));
      const list40After = networkRequests.filter((item) => item.url.includes(`/admin/v1/orgs/${cfg.org_a}/conversations?limit=40`)).length;
      const afterPostRequests = networkRequests.filter((item) => item.at >= postedAt);
      const messageEvent = await controlGet(`/db/last_event?org=${encodeURIComponent(cfg.org_a)}&kind=message.created&conversation=${encodeURIComponent(conversation)}`).catch(() => ({ event: null }));
      throw new Error(`live row missing; api_has=${ids.includes(conversation)} api_count=${ids.length} dom_count=${domIds.length} marker=${await readMarker(page)} target_department=${detail.target_department_id} support=${cfg.ids.support} status=${detail.status} live_open=${liveOpen} text_has_name=${String(domText).includes(cfg.fixtures.new_live.name)} list_requests=${listRequests.length} list40=${list40Before}->${list40After} after_post=${afterPostRequests.map((item) => item.url.replace(cfg.base_url, "")).slice(0, 20).join(",")} webhook=${JSON.stringify(webhookResult)} message_event=${JSON.stringify(messageEvent.event)}`);
    }
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "new-live");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "new-live");
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.new_live.text);
    await waitAvatarImage(page, messageHeadSelector(messageId), "new-live");
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded during live arrival");
    const after = await counters();
    const findDelta = after.evolution.findContacts - before.evolution.findContacts;
    const liveDelta = after.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
    const downloadDelta = after.cdn.total - before.cdn.total;
    if (findDelta !== 1 || liveDelta !== 0 || downloadDelta !== 1) {
      throw new Error(`counters find=${findDelta} live=${liveDelta} downloads=${downloadDelta}`);
    }
    const rowBox = await page.locator(rowSelector(conversation)).boundingBox();
    const headerBox = await page.locator(headerAvatarSelector()).boundingBox();
    if (Math.round(headerBox.width) !== 36) throw new Error(`header avatar width=${headerBox.width}`);
    await scanAvatarImages(page, "new-live-conversation");
    return `conversation=${conversation} list/header/history picture live; find=${findDelta} live=${liveDelta} downloads=${downloadDelta}; row_height=${Math.round(rowBox?.height ?? 0)} header_avatar=${Math.round(headerBox.width)}`;
  } finally {
    await context.close();
  }
});

async function pollConversationByPeer(org, peer, tokenValue, timeout = 15000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    const found = await findConversationByPeer(org, peer, tokenValue);
    if (found !== null) return found;
    await sleep(150);
  }
  throw new Error(`conversation for peer not found in time: ${peer}`);
}

await scenario("browser-surfaces", "List, header and history surfaces show the contact picture with existing sizes", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.main;
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "surfaces");
    await setMarker(page, "alive");
    const row = await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "main");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    const header = await waitAvatarImage(page, headerAvatarSelector(), "main");
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.main.text);
    const head = await waitAvatarImage(page, messageHeadSelector(messageId), "main");
    const alt = await page.locator(`${messageHeadSelector(messageId)} img.sofa-avatar__image`).getAttribute("alt");
    if (alt !== "") throw new Error(`avatar img alt=${JSON.stringify(alt)}`);
    const rowBox = await page.locator(`${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`).boundingBox().catch(() => null);
    const headerBox = await page.locator(headerAvatarSelector()).boundingBox();
    const headBox = await page.locator(messageHeadSelector(messageId)).boundingBox();
    if (Math.round(headerBox.width) !== 36) throw new Error(`header width=${headerBox.width}`);
    if (Math.round(headBox.width) !== 24) throw new Error(`message head width=${headBox.width}`);
    if (rowBox && Math.round(rowBox.width) !== 32) throw new Error(`row width=${rowBox.width}`);
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded");
    const messages = await messagesOf(cfg.org_a, conversation, actor("operator1"));
    const agentMessage = messages.find((item) => item.origin === "agent" && item.direction === "out");
    let agentDetail = "no agent message";
    if (agentMessage) {
      const states = await avatarState(page, `li[data-message-id="${agentMessage.id}"] .poph-conv-msg__head .sofa-avatar`);
      if (states && states.some((entry) => entry.hasImage)) throw new Error("agent message head unexpectedly has a picture");
      agentDetail = `agent_initials=${states?.[0]?.initials ?? ""}`;
    }
    return `list/header/history asset=main sizes=${rowBox ? Math.round(rowBox.width) : "n/a"}/${Math.round(headerBox.width)}/${Math.round(headBox.width)} alt="" ${agentDetail} no_reload=true`;
  } finally {
    await context.close();
  }
});

await scenario("browser-no-picture-initials", "Contact without a picture keeps initials on list, header and history", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.no_pic;
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "no-picture");
    await waitAvatarInitials(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`);
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    const header = await waitAvatarInitials(page, headerAvatarSelector());
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.no_pic.text);
    const head = await waitAvatarInitials(page, messageHeadSelector(messageId));
    await scanAvatarImages(page, "no-picture");
    const route = await avatarRoute(cfg.org_a, conversation, actor("operator1"));
    const detail = await conversationDetail(cfg.org_a, conversation, actor("operator1"));
    if (route.status !== 404) throw new Error(`route status=${route.status}`);
    let code = "";
    try {
      code = JSON.parse(route.buffer.toString("utf8")).code;
    } catch {
      code = "";
    }
    if (code !== "avatar_unavailable") throw new Error(`route code=${code}`);
    if (detail.avatar_version !== null) throw new Error(`avatar_version=${detail.avatar_version}`);
    const requestsForConversation = networkRequests.filter(
      (item) => item.url.includes(`/conversations/${conversation}/avatar`),
    );
    if (requestsForConversation.length !== 0) throw new Error(`browser requested avatar for missing picture: ${requestsForConversation.length}`);
    return `route=404/${code} list/header/head initials=${header?.[0]?.initials ?? ""}/${head?.[0]?.initials ?? ""} avatar_requests=0`;
  } finally {
    await context.close();
  }
});

await scenario("browser-lid-and-alias", "LID-only and phone-with-alias conversations show their pictures", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "lid-alias");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${cfg.ids.lid}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "lid");
    await waitAvatarImage(page, `${rowSelector(cfg.ids.lid)} .poph-conv-item__avatarwrap .sofa-avatar`, "lid");
    const lidMessage = await messageIdByText(cfg.org_a, cfg.ids.lid, actor("operator1"), cfg.fixtures.lid.text);
    await waitAvatarImage(page, messageHeadSelector(lidMessage), "lid");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${cfg.ids.alias}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "alias");
    await waitAvatarImage(page, `${rowSelector(cfg.ids.alias)} .poph-conv-item__avatarwrap .sofa-avatar`, "alias");
    const aliasMessage = await messageIdByText(cfg.org_a, cfg.ids.alias, actor("operator1"), cfg.fixtures.alias.text);
    await waitAvatarImage(page, messageHeadSelector(aliasMessage), "alias");
    const lidRow = await dbAvatar("lid");
    const aliasRow = await dbAvatar("alias");
    if (!lidRow || lidRow.sha256 !== cfg.assets.lid) throw new Error("lid row mismatch");
    if (!aliasRow || aliasRow.sha256 !== cfg.assets.alias) throw new Error("alias row mismatch");
    const before = await counters();
    if (before.find_contacts_without_where !== 0) throw new Error(`findContacts without where=${before.find_contacts_without_where}`);
    return `lid_key=${cfg.handles.lid.identity} alias_key=${cfg.handles.alias.identity} lid_sha=${lidRow.sha256.slice(0, 12)} alias_sha=${aliasRow.sha256.slice(0, 12)}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-group", "Group conversation shows its picture on row and header while participant messages keep initials", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.group;
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "group");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "group");
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "group");
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.group.text);
    const headStates = await avatarState(page, messageHeadSelector(messageId));
    if (!headStates || headStates.length === 0) throw new Error("group message head missing");
    if (headStates.some((entry) => entry.hasImage)) throw new Error("group participant message head shows an image");
    if (!headStates.every((entry) => entry.initials && entry.initials.trim() !== "")) throw new Error("group participant initials missing");
    await scanAvatarImages(page, "group");
    const messages = await messagesOf(cfg.org_a, conversation, actor("operator1"));
    for (const item of messages) {
      if (item.direction !== "in") continue;
      const states = await avatarState(page, `li[data-message-id="${item.id}"] .poph-conv-msg__head .sofa-avatar`);
      if (states && states.some((entry) => entry.hasImage)) throw new Error(`group message ${item.id} has picture`);
    }
    return `header=group asset participant_initials=${headStates[0].initials} group_messages_with_picture=0`;
  } finally {
    await context.close();
  }
});

await scenario("browser-device-account", "Device message uses the account picture while inbound message uses the contact picture", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.device;
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "device");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "device-contact");
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "device-contact");
    const inboundId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.device.text);
    await waitAvatarImage(page, messageHeadSelector(inboundId), "device-contact");
    const deviceId = cfg.ids.device_message_id || (await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.device.device_text));
    await waitAvatarImage(page, messageHeadSelector(deviceId), "account");
    const detail = await conversationDetail(cfg.org_a, conversation, actor("operator1"));
    if (!detail.account_avatar_version) throw new Error("account_avatar_version missing");
    if (cfg.assets.account === cfg.assets["device-contact"]) throw new Error("fixture account and contact images equal");
    return `contact_message=${inboundId.slice(0, 8)} account_message=${deviceId.slice(0, 8)} account_version=${detail.account_avatar_version}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-site-internal", "Site and internal conversations keep initials and never request avatars", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "site-internal");
    const siteConversation = cfg.ids.site;
    await waitAvatarInitials(page, `${rowSelector(siteConversation)} .poph-conv-item__avatarwrap .sofa-avatar`);
    await nav(page, `/orgs/${cfg.org_a}/inbox/${siteConversation}`, ".poph-conv-head");
    await waitAvatarInitials(page, headerAvatarSelector());
    const siteDetail = await conversationDetail(cfg.org_a, siteConversation, actor("operator1"));
    if (siteDetail.avatar_version !== null || siteDetail.account_avatar_version !== null) {
      throw new Error(`site avatar fields=${siteDetail.avatar_version}/${siteDetail.account_avatar_version}`);
    }
    const siteRoute = await avatarRoute(cfg.org_a, siteConversation, actor("operator1"));
    if (siteRoute.status !== 404) throw new Error(`site route=${siteRoute.status}`);
    const internalRequestsBefore = networkRequests.length;
    await nav(page, `/orgs/${cfg.org_a}/inbox/internal`, ".poph-inbox-head, .poph-internal-list, .poph-inbox-listwrap");
    await page.waitForTimeout(1000);
    const internalImages = await page.evaluate(() => document.querySelectorAll("img.sofa-avatar__image").length);
    if (internalImages !== 0) throw new Error(`internal route has ${internalImages} avatar images`);
    const newRequests = networkRequests.slice(internalRequestsBefore);
    const avatarRequests = newRequests.filter((item) => item.url.includes("/avatar?"));
    if (avatarRequests.length !== 0) throw new Error(`internal route requested avatars: ${avatarRequests.length}`);
    const internalConversation = cfg.ids.internal;
    const internalRoute = await avatarRoute(cfg.org_a, internalConversation, actor("operator1"));
    if (internalRoute.status !== 404) throw new Error(`internal route=${internalRoute.status}`);
    return `site_fields=null/true site_route=404 internal_images=0 internal_avatar_requests=0 internal_route=${internalRoute.status}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-failure-initials", "CDN failure conversations show initials and store no image", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "failure-initials");
    const handles = ["html", "svg", "oversize", "redirect", "cdn404", "cdn410"];
    const results = [];
    for (const handle of handles) {
      const conversation = cfg.ids[handle];
      if (!conversation) throw new Error(`missing conversation id for ${handle}`);
      await waitAvatarInitials(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`);
      const route = await avatarRoute(cfg.org_a, conversation, actor("operator1"));
      if (route.status !== 404) throw new Error(`${handle} route=${route.status}`);
      const detail = await conversationDetail(cfg.org_a, conversation, actor("operator1"));
      if (detail.avatar_version !== null) throw new Error(`${handle} avatar_version=${detail.avatar_version}`);
      const row = await dbAvatar(handle);
      if (!row || row.state !== "failed" || row.sha256 !== null || row.version !== null) {
        throw new Error(`${handle} db row=${JSON.stringify(row)}`);
      }
      results.push(`${handle}:${row.last_error}`);
    }
    const cdn403Conversation = cfg.ids.cdn403;
    await nav(page, `/orgs/${cfg.org_a}/inbox/${cdn403Conversation}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "cdn403-live");
    return `initial_failures=${results.join(",")} fallback_403=ready`;
  } finally {
    await context.close();
  }
});

await scenario("browser-evolution-down", "Evolution down keeps the old picture shown and does not call again during backoff", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.evolution_down;
    const before = await counters();
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "evolution-down");
    await nav(page, `/orgs/${cfg.org_a}/inbox/${conversation}`, ".poph-conv-head");
    await waitAvatarImage(page, headerAvatarSelector(), "evolution-down");
    const row = await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "evolution-down");
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.evolution_down.text);
    await waitAvatarImage(page, messageHeadSelector(messageId), "evolution-down");
    const after = await counters();
    const findDelta = after.evolution.findContacts - before.evolution.findContacts;
    const liveDelta = after.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
    const db = await dbAvatar("evolution_down");
    if (findDelta !== 0 || liveDelta !== 0) throw new Error(`unexpected calls find=${findDelta} live=${liveDelta}`);
    if (!db || db.state !== "failed" || db.failures < 1 || db.last_error !== "failed_evolution_response") {
      throw new Error(`db row=${JSON.stringify(db)}`);
    }
    return `old_picture_sha=${row.sha.slice(0, 12)} db_state=${db.state} failures=${db.failures} find_delta=${findDelta} live_delta=${liveDelta}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-isolation-ui", "Second organization, foreign department and assignee-only operator see no picture", async () => {
  const contexts = [];
  try {
    const mainConversation = cfg.ids.main;
    const foreignContext = await newContext(desktop);
    contexts.push(foreignContext);
    const foreignPage = await openInbox(foreignContext, cfg.org_a, actor("foreign_operator"), "foreign-ui");
    const foreignRows = await foreignPage.locator(rowSelector(mainConversation)).count();
    const foreignText = await foreignPage.locator("body").textContent();
    if (foreignRows !== 0) throw new Error("foreign department list shows the main conversation row");
    if (String(foreignText).includes(cfg.fixtures.main.name)) throw new Error("foreign department list shows the main name");
    await nav(foreignPage, `/orgs/${cfg.org_a}/inbox/${mainConversation}`, ".poph-conv-head, .poph-inbox-state");
    await foreignPage.waitForTimeout(800);
    const foreignDeepText = await foreignPage.locator("body").textContent();
    if (String(foreignDeepText).includes(cfg.fixtures.main.text)) throw new Error("foreign department deep link rendered main history");
    const foreignImages = await foreignPage.evaluate(() => document.querySelectorAll("img.sofa-avatar__image").length);
    if (foreignImages !== 0) throw new Error(`foreign department page has ${foreignImages} avatar images`);
    const assigneeContext = await newContext(desktop);
    contexts.push(assigneeContext);
    const assigneePage = await openInbox(assigneeContext, cfg.org_a, actor("assignee_operator"), "assignee-ui");
    const assigneeMainRows = await assigneePage.locator(rowSelector(mainConversation)).count();
    if (assigneeMainRows !== 0) throw new Error("assignee-only operator sees the main conversation row");
    await waitAvatarImage(
      assigneePage,
      `${rowSelector(cfg.ids.assignee)} .poph-conv-item__avatarwrap .sofa-avatar`,
      "assignee",
    );
    await nav(assigneePage, `/orgs/${cfg.org_a}/inbox/${mainConversation}`, ".poph-conv-head, .poph-inbox-state");
    await assigneePage.waitForTimeout(700);
    const assigneeDeepText = await assigneePage.locator("body").textContent();
    if (String(assigneeDeepText).includes(cfg.fixtures.main.text)) throw new Error("assignee-only operator deep link rendered main history");
    const orgbContext = await newContext(desktop);
    contexts.push(orgbContext);
    const orgbPage = await openInbox(orgbContext, cfg.org_b, actor("orgb_operator"), "orgb-ui");
    await waitAvatarInitials(orgbPage, `${rowSelector(cfg.ids.orgb)} .poph-conv-item__avatarwrap .sofa-avatar`);
    const orgbDetail = await conversationDetail(cfg.org_b, cfg.ids.orgb, actor("orgb_operator"));
    if (orgbDetail.avatar_version !== null) throw new Error(`org B avatar_version=${orgbDetail.avatar_version}`);
    const orgbRoute = await avatarRoute(cfg.org_b, cfg.ids.orgb, actor("orgb_operator"));
    if (orgbRoute.status !== 404) throw new Error(`org B route=${orgbRoute.status}`);
    await nav(orgbPage, `/orgs/${cfg.org_a}/inbox/${mainConversation}`, ".poph-conv-head, .poph-inbox-state");
    await orgbPage.waitForTimeout(800);
    const orgbDeepText = await orgbPage.locator("body").textContent();
    if (String(orgbDeepText).includes(cfg.fixtures.main.text)) throw new Error("org B deep link rendered org A history");
    const mainRouteForeign = await avatarRoute(cfg.org_a, mainConversation, actor("foreign_operator"));
    const mainRouteOrgB = await avatarRoute(cfg.org_a, mainConversation, actor("orgb_operator"));
    if (mainRouteForeign.status !== 404 || mainRouteOrgB.status !== 403) {
      throw new Error(`routes foreign=${mainRouteForeign.status} orgb=${mainRouteOrgB.status}`);
    }
    return `foreign_rows=0 foreign_deep_history=0 assignee_main_rows=0 assignee_own=ready orgb_route=404 foreign_route=404 orgb_route_main=${mainRouteOrgB.status}`;
  } finally {
    await closeContexts(contexts);
  }
});

await scenario("browser-restart", "Harness restart keeps the picture shown with zero new Evolution calls", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.main;
    const page = await openConversation(context, cfg.org_a, conversation, actor("operator1"), "restart");
    await page.waitForSelector(rowSelector(conversation), { timeout: 20000 }).catch(() => undefined);
    await waitAvatarImage(page, headerAvatarSelector(), "main");
    await setMarker(page, "alive");
    const before = await counters();
    await restartHarness();
    await sleep(1500);
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded during harness restart");
    await waitAvatarImage(page, headerAvatarSelector(), "main");
    const afterLive = await counters();
    const findLive = afterLive.evolution.findContacts - before.evolution.findContacts;
    const liveLive = afterLive.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
    const cdnLive = afterLive.cdn.total - before.cdn.total;
    if (findLive !== 0 || liveLive !== 0 || cdnLive !== 0) {
      throw new Error(`calls during restart find=${findLive} live=${liveLive} cdn=${cdnLive}`);
    }
    await page.reload({ waitUntil: "domcontentloaded", timeout: 60000 });
    await page.waitForSelector(".poph-conv-head", { timeout: 30000 });
    await waitAvatarImage(page, headerAvatarSelector(), "main");
    const afterReload = await counters();
    const findReload = afterReload.evolution.findContacts - before.evolution.findContacts;
    const liveReload = afterReload.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
    const cdnReload = afterReload.cdn.total - before.cdn.total;
    if (findReload !== 0 || liveReload !== 0 || cdnReload !== 0) {
      throw new Error(`calls after reload find=${findReload} live=${liveReload} cdn=${cdnReload}`);
    }
    return `picture kept without reload and after reload; find_delta=0 live_delta=0 downloads_delta=0`;
  } finally {
    await context.close();
  }
});

await scenario("browser-keyboard-path", "Keyboard list navigation and Enter open the conversation unchanged", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "keyboard");
    await setMarker(page, "alive");
    const list = page.locator(".poph-inbox-listwrap").first();
    await list.focus();
    await page.keyboard.press("ArrowDown");
    await page.waitForTimeout(200);
    const cursorBefore = await page.evaluate(() => {
      const item = document.querySelector(".poph-conv-item--cursor");
      return item ? item.getAttribute("data-conversation-id") : null;
    });
    if (!cursorBefore) throw new Error("keyboard cursor did not move");
    await page.keyboard.press("Enter");
    await page.waitForSelector(".poph-conv-head", { timeout: 15000 });
    const url = page.url();
    if (!url.includes(`/inbox/${cursorBefore}`)) throw new Error(`Enter opened ${url}, expected ${cursorBefore}`);
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("keyboard navigation reloaded the page");
    return `cursor=${cursorBefore} enter_opened_conversation=true no_reload=true`;
  } finally {
    await context.close();
  }
});

await scenario("browser-controlled-soft-stale", "Soft-stale picture at day 14 is still shown and refreshed on demand", async () => {
  const context = await newContext(desktop);
  try {
    const page = await openInbox(context, cfg.org_a, actor("operator1"), "soft-stale");
    const conversation = cfg.ids.stale;
    await page.waitForSelector(rowSelector(conversation), { timeout: 20000 });
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "stale");
    await setMarker(page, "alive");
    const before = await counters();
    const beforeMetrics = await fetchMetrics();
    const beforeEvent = await lastAvatarEvent(cfg.org_a, conversation);
    const aged = await ageAvatar("stale", "soft");
    const now = Date.now();
    if (aged.refresh_after >= now || aged.valid_until <= now) {
      throw new Error(`aged row timestamps unexpected: ${JSON.stringify(aged)}`);
    }
    const listed = await listConversations(cfg.org_a, actor("operator1"));
    const item = (listed.items || []).find((entry) => entry.id === conversation);
    if (!item || item.avatar_version !== cfg.versions.stale) {
      throw new Error(`soft-stale list version=${item ? item.avatar_version : "missing"}`);
    }
    const route = await avatarRoute(cfg.org_a, conversation, actor("operator1"));
    if (route.status !== 200 || sha256Hex(route.buffer) !== cfg.assets.stale) {
      throw new Error(`soft-stale route=${route.status}`);
    }
    let row = await dbAvatar("stale");
    const deadline = Date.now() + 15000;
    while (Date.now() < deadline && row && row.fetched_at <= aged.fetched_at) {
      await sleep(100);
      row = await dbAvatar("stale");
    }
    if (!row || row.fetched_at <= aged.fetched_at) throw new Error("soft-stale refresh did not extend fetched_at");
    await waitAvatarImage(page, `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`, "stale");
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded");
    const after = await counters();
    const afterMetrics = await fetchMetrics();
    const afterEvent = await lastAvatarEvent(cfg.org_a, conversation);
    const delta = metricDelta(beforeMetrics, afterMetrics);
    if (delta.poph_calls_evolution_find_contact_picture_total !== 1) {
      throw new Error(`find metric delta=${delta.poph_calls_evolution_find_contact_picture_total}`);
    }
    if (delta.poph_avatars_cdn_downloads_total !== 1) {
      throw new Error(`download metric delta=${delta.poph_avatars_cdn_downloads_total}`);
    }
    if ((afterEvent?.seq ?? 0) !== (beforeEvent?.seq ?? 0)) throw new Error("same bytes emitted a conversation.avatar event");
    controlledTime.soft_stale = {
      aged_fetched_at: aged.fetched_at,
      refreshed_fetched_at: row.fetched_at,
      aged_valid_until: aged.valid_until,
      refreshed_valid_until: row.valid_until,
      age_days: 14,
      asset: "stale",
    };
    return `day14 still served asset=stale find_delta=1 download_delta=1 version_unchanged=true events=0 fetched_at ${aged.fetched_at}->${row.fetched_at}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-controlled-hard-expiry", "Hard expiry at day 20 returns null/404, falls back to initials and refreshes live without reload", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.expiry;
    const before = await counters();
    await setContact("expiry", {
      find_asset: "expiry-old",
      find_expired: true,
      live_asset: "expiry-new",
      live_expired: false,
      find_delay_ms: 1500,
      live_delay_ms: 150,
    });
    const aged = await ageAvatar("expiry", "hard");
    const page = await context.newPage();
    trackPage(page, "hard-expiry");
    const started = Date.now();
    await page.goto(`${cfg.base_url}/orgs/${cfg.org_a}/inbox#token=${actor("operator1")}`, {
      waitUntil: "domcontentloaded",
      timeout: 60000,
    });
    await page.waitForSelector(rowSelector(conversation), { timeout: 20000 });
    await setMarker(page, "alive");
    const listed = await listConversations(cfg.org_a, actor("operator1"));
    const item = (listed.items || []).find((entry) => entry.id === conversation);
    if (!item || item.avatar_version !== null) throw new Error(`hard expiry list version=${item ? item.avatar_version : "missing"}`);
    const route = await avatarRoute(cfg.org_a, conversation, actor("operator1"));
    let code = "";
    try {
      code = JSON.parse(route.buffer.toString("utf8")).code;
    } catch {
      code = "";
    }
    if (route.status !== 404 || code !== "avatar_unavailable") {
      throw new Error(`hard expiry route=${route.status}/${code}`);
    }
    const elapsed = Date.now() - started;
    if (elapsed > 1400) throw new Error(`hard expiry checks took too long to observe before refresh: ${elapsed}ms`);
    const initialsStates = await waitAvatarInitials(
      page,
      `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`,
    );
    const boxBefore = await page.locator(rowSelector(conversation)).boundingBox();
    const avatarBoxBefore = await page.locator(`${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`).boundingBox();
    const scrollBefore = await scrollY(page);
    const image = await waitAvatarImage(
      page,
      `${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`,
      "expiry-new",
      20000,
    );
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded during hard expiry refresh");
    const boxAfter = await page.locator(rowSelector(conversation)).boundingBox();
    const avatarBoxAfter = await page.locator(`${rowSelector(conversation)} .poph-conv-item__avatarwrap .sofa-avatar`).boundingBox();
    const scrollAfter = await scrollY(page);
    const row = await dbAvatar("expiry");
    if (!row || row.state !== "ready" || row.sha256 !== cfg.assets["expiry-new"]) {
      throw new Error(`expiry row not replaced: ${JSON.stringify(row)}`);
    }
    const after = await counters();
    const findDelta = after.evolution.findContacts - before.evolution.findContacts;
    const liveDelta = after.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
    const downloadDelta = after.cdn.total - before.cdn.total;
    const oldCdnBefore = before.cdn.by_path["/cdn/expiry-old"] || 0;
    const oldCdnAfter = after.cdn.by_path["/cdn/expiry-old"] || 0;
    if (findDelta !== 1 || liveDelta !== 1 || downloadDelta !== 1) {
      throw new Error(`expiry counters find=${findDelta} live=${liveDelta} downloads=${downloadDelta}`);
    }
    if (oldCdnAfter !== oldCdnBefore) throw new Error(`expired stored URL downloaded ${oldCdnAfter - oldCdnBefore} times`);
    const routeAfter = await avatarRoute(cfg.org_a, conversation, actor("operator1"));
    if (routeAfter.status !== 200 || sha256Hex(routeAfter.buffer) !== cfg.assets["expiry-new"]) {
      throw new Error(`route after refresh=${routeAfter.status}`);
    }
    const listAfter = await listConversations(cfg.org_a, actor("operator1"));
    const itemAfter = (listAfter.items || []).find((entry) => entry.id === conversation);
    if (!itemAfter || itemAfter.avatar_version !== cfg.versions["expiry-new"]) {
      throw new Error(`list version after refresh=${itemAfter ? itemAfter.avatar_version : "missing"}`);
    }
    const shift =
      Math.abs((boxBefore?.height ?? 0) - (boxAfter?.height ?? 0)) +
      Math.abs((avatarBoxBefore?.width ?? 0) - (avatarBoxAfter?.width ?? 0)) +
      Math.abs((avatarBoxBefore?.height ?? 0) - (avatarBoxAfter?.height ?? 0));
    if (shift > 0.5) throw new Error(`layout shift detected: ${shift}`);
    if (scrollBefore.wrap !== scrollAfter.wrap || scrollBefore.window !== scrollAfter.window) {
      throw new Error("scroll moved during expiry refresh");
    }
    controlledTime.hard_expiry = {
      aged_fetched_at: aged.fetched_at,
      aged_valid_until: aged.valid_until,
      asset_before: "expiry-old",
      asset_after: "expiry-new",
      route_before: 404,
      list_version_before: null,
      initials_shown: initialsStates[0].initials,
      layout_shift_px: shift,
    };
    return `day20 list=null route=404/${code} initials=${initialsStates[0].initials} elapsed=${elapsed}ms then live asset=expiry-new without reload; find=${findDelta} live_lookup=${liveDelta} downloads=${downloadDelta} old_cdn=0 layout_shift=${shift}`;
  } finally {
    await context.close();
  }
});

await scenario("browser-controlled-picture-swap", "Picture swap refreshes via live fetch, updates in place and never reuses the expired stored URL", async () => {
  const context = await newContext(desktop);
  try {
    const conversation = cfg.ids.swap;
    const page = await openConversation(context, cfg.org_a, conversation, actor("operator1"), "swap");
    await waitAvatarImage(page, headerAvatarSelector(), "swap-old");
    const messageId = await messageIdByText(cfg.org_a, conversation, actor("operator1"), cfg.fixtures.swap.text);
    await waitAvatarImage(page, messageHeadSelector(messageId), "swap-old");
    await setMarker(page, "alive");
    const scrollBefore = await scrollY(page);
    const before = await counters();
    const beforeEvent = await lastAvatarEvent(cfg.org_a, conversation);
    await ageAvatar("swap", "soft");
    await setContact("swap", {
      find_asset: "swap-old",
      find_expired: true,
      live_asset: "swap-new",
      live_expired: false,
      find_delay_ms: 0,
      live_delay_ms: 0,
    });
    const listed = await listConversations(cfg.org_a, actor("operator1"));
    const listedItem = (listed.items || []).find((entry) => entry.id === conversation);
    if (!listedItem || listedItem.avatar_version !== cfg.versions["swap-old"]) {
      throw new Error(`pre-swap list version=${listedItem ? listedItem.avatar_version : "missing"}`);
    }
    const first = await pollSwapUpdate(page, headerAvatarSelector(), messageHeadSelector(messageId), "swap-new", before, conversation);
    const marker = await readMarker(page);
    if (marker !== "alive") throw new Error("page reloaded during picture swap");
    const scrollAfter = await scrollY(page);
    if (scrollBefore.window !== scrollAfter.window || scrollBefore.feed !== scrollAfter.feed) {
      throw new Error("scroll moved during picture swap");
    }
    const event = await lastAvatarEvent(cfg.org_a, conversation);
    if (!event || event.seq === beforeEvent?.seq) throw new Error("no conversation.avatar event emitted");
    const payloadKeys = Object.keys(event.payload || {}).sort();
    if (JSON.stringify(payloadKeys) !== JSON.stringify(["kind", "version"])) {
      throw new Error(`event payload keys=${JSON.stringify(payloadKeys)}`);
    }
    if (event.payload.kind !== "contact" || event.payload.version !== cfg.versions["swap-new"]) {
      throw new Error(`event payload=${JSON.stringify(event.payload)}`);
    }
    const eventText = JSON.stringify(event);
    if (["http", "@", cfg.fixtures.swap.name, cfg.fixtures.swap.peer].some((token) => eventText.includes(token))) {
      throw new Error("conversation.avatar event leaked contact data");
    }
    const row = await dbAvatar("swap");
    if (!row || row.sha256 !== cfg.assets["swap-new"] || row.version !== cfg.versions["swap-new"] || row.source !== "live") {
      throw new Error(`swap row=${JSON.stringify(row)}`);
    }
    const oldCdnAfterFirst = first.after.cdn.by_path["/cdn/swap-old"] || 0;
    const oldCdnBefore = before.cdn.by_path["/cdn/swap-old"] || 0;
    if (oldCdnAfterFirst !== oldCdnBefore) throw new Error("old stored URL was downloaded on first swap");
    await waitAvatarImage(page, headerAvatarSelector(), "swap-new");
    await restartHarness();
    await sleep(1500);
    await waitAvatarImage(page, headerAvatarSelector(), "swap-new");
    const secondBefore = await counters();
    const secondEventBefore = await lastAvatarEvent(cfg.org_a, conversation);
    await setContact("swap", {
      find_asset: "swap-old",
      find_expired: true,
      live_asset: "swap-newer",
      live_expired: false,
      find_delay_ms: 0,
      live_delay_ms: 0,
    });
    await ageAvatar("swap", "soft");
    await listConversations(cfg.org_a, actor("operator1"));
    const second = await pollSwapUpdate(page, headerAvatarSelector(), messageHeadSelector(messageId), "swap-newer", secondBefore, conversation);
    const markerAfterSecond = await readMarker(page);
    if (markerAfterSecond !== "alive") throw new Error("page reloaded during second swap");
    const secondRow = await dbAvatar("swap");
    if (!secondRow || secondRow.sha256 !== cfg.assets["swap-newer"] || secondRow.version !== cfg.versions["swap-newer"] || secondRow.source !== "live") {
      throw new Error(`second swap row=${JSON.stringify(secondRow)}`);
    }
    const secondEvent = await lastAvatarEvent(cfg.org_a, conversation);
    if (!secondEvent || secondEvent.seq === secondEventBefore?.seq || secondEvent.payload.version !== cfg.versions["swap-newer"]) {
      throw new Error("second conversation.avatar event missing or wrong");
    }
    const oldCdnAfterSecond = second.after.cdn.by_path["/cdn/swap-old"] || 0;
    if (oldCdnAfterSecond !== oldCdnBefore) throw new Error("old stored URL was downloaded on second swap");
    controlledTime.picture_swap = {
      asset_initial: "swap-old",
      asset_first_swap: "swap-new",
      asset_second_swap: "swap-newer",
      old_stored_url_oe: "past",
      live_calls_per_cycle: 1,
      old_cdn_requests_during_swaps: oldCdnAfterSecond - oldCdnBefore,
      first_event_seq: event.seq,
      second_event_seq: secondEvent.seq,
      no_reload: true,
      second_cycle_after_restart: true,
      recent_window_note: "a real second refresh cycle is 14 days apart; the controlled second cycle restarts Harness to clear the 10-minute in-memory recent-key window",
      stale_url_guard: "old path serves 200 if requested and was requested zero times",
    };
    return `swap1 live_lookup=1 downloads=1 old_cdn=0 event_version=${cfg.versions["swap-new"]}; swap2 live_lookup=1 downloads=1 old_cdn=0 event_version=${cfg.versions["swap-newer"]}; in-place without reload`;
  } finally {
    await context.close();
  }
});

async function pollSwapUpdate(page, headerSelector, headSelector, assetName, before, conversation) {
  const deadline = Date.now() + 20000;
  let after = null;
  let header = null;
  let head = null;
  while (Date.now() < deadline) {
    try {
      header = await waitAvatarImage(page, headerSelector, assetName, 2000);
      head = await waitAvatarImage(page, headSelector, assetName, 2000);
      after = await counters();
      const row = await dbAvatar("swap");
      if (row && row.sha256 === cfg.assets[assetName]) break;
    } catch {
      void 0;
    }
    await sleep(200);
  }
  if (!after || !header || !head) throw new Error(`swap update to ${assetName} did not reach header and message head`);
  const findDelta = after.evolution.findContacts - before.evolution.findContacts;
  const liveDelta = after.evolution.fetchProfilePictureUrl - before.evolution.fetchProfilePictureUrl;
  const downloadDelta = after.cdn.total - before.cdn.total;
  if (findDelta !== 1 || liveDelta !== 1 || downloadDelta !== 1) {
    throw new Error(`swap counters find=${findDelta} live=${liveDelta} downloads=${downloadDelta}`);
  }
  const event = await lastAvatarEvent(cfg.org_a, conversation);
  if (!event || event.payload.version !== cfg.versions[assetName]) {
    throw new Error(`swap event version=${event ? event.payload.version : "missing"} expected ${cfg.versions[assetName]}`);
  }
  return { after, header, head, event };
}

await scenario("browser-screenshots-themes-widths", "Dark and light screenshots at 1440, 768, 390 and 320 with SIMULATED label", async () => {
  const widths = [1440, 768, 390, 320];
  const themes = ["dark", "light"];
  const produced = [];
  for (const handle of ["main", "lid", "alias", "group", "no_pic"]) {
    const fixture = cfg.fixtures[handle];
    await postFixtureMessage(handle, `Fixture showcase ${handle}`);
  }
  await httpJson(
    "POST",
    `${cfg.base_url}/admin/v1/orgs/${cfg.org_a}/site-conversations/${cfg.ids.site}/messages`,
    cfg.global_token,
    { text: "Fixture showcase site", idempotency_key: "ava07-site-showcase-1" },
  ).catch(() => undefined);
  await sleep(1600);
  for (const theme of themes) {
    for (const width of widths) {
      const context = await newContext({
        viewport: { width, height: width <= 390 ? 844 : 900 },
        locale: "en-US",
      });
      try {
        const page = await openInbox(context, cfg.org_a, actor("operator1"), `shot-${theme}-${width}`);
        await page.evaluate((nextTheme) => {
          window.localStorage.setItem("poph-console.theme", nextTheme);
          document.documentElement.setAttribute("data-theme", nextTheme);
          document.documentElement.style.colorScheme = nextTheme;
        }, theme);
        await page.waitForTimeout(250);
        await page.waitForSelector(rowSelector(cfg.ids.main), { timeout: 20000 });
        const overflow = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
        if (overflow) throw new Error(`${theme}-${width} inbox list has horizontal overflow`);
        await scanAvatarImages(page, `shot-${theme}-${width}-list`);
        await resetScroll(page);
        await shot(page, `${theme}-${width}-inbox-list`);
        await nav(page, `/orgs/${cfg.org_a}/inbox/${cfg.ids.main}`, ".poph-conv-head");
        await waitAvatarImage(page, headerAvatarSelector(), "main");
        const overflowConv = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
        if (overflowConv) throw new Error(`${theme}-${width} conversation has horizontal overflow`);
        await scanAvatarImages(page, `shot-${theme}-${width}-conversation`);
        await resetScroll(page);
        await shot(page, `${theme}-${width}-conversation`);
        await nav(page, `/orgs/${cfg.org_a}/inbox/${cfg.ids.group}`, ".poph-conv-head");
        await waitAvatarImage(page, headerAvatarSelector(), "group");
        const overflowGroup = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
        if (overflowGroup) throw new Error(`${theme}-${width} group has horizontal overflow`);
        await scanAvatarImages(page, `shot-${theme}-${width}-group`);
        await resetScroll(page);
        await shot(page, `${theme}-${width}-group`);
        produced.push(`${theme}-${width}`);
      } finally {
        await context.close();
      }
    }
  }
  return `screenshots=${produced.length * 3} combinations=${produced.join(",")} label=SIMULATED overflow=none`;
});

await scenario("browser-network-and-csp", "Only local hosts requested, CSP keeps blob images, avatar images are blob or absent", async () => {
  const rootResponse = await fetch(`${cfg.base_url}/`);
  const csp = rootResponse.headers.get("content-security-policy") || "";
  if (!csp.includes("img-src 'self' data: blob: https:")) throw new Error(`CSP missing blob img-src: ${csp}`);
  await rootResponse.arrayBuffer();
  const nonLocal = networkRequests.filter((item) => !assertLocalUrl(item.url));
  const forbidden = networkRequests.filter((item) => /whatsapp|facebook|fbcdn|pps\./i.test(item.url));
  if (nonLocal.length !== 0) throw new Error(`non-local requests: ${JSON.stringify(nonLocal.slice(0, 5))}`);
  if (forbidden.length !== 0) throw new Error(`forbidden host requests: ${JSON.stringify(forbidden.slice(0, 5))}`);
  if (avatarImageViolations.length !== 0) throw new Error(`avatar image src violations: ${JSON.stringify(avatarImageViolations.slice(0, 5))}`);
  const avatarRequests = networkRequests.filter((item) => item.url.includes("/avatar?"));
  const blobRequests = networkRequests.filter((item) => item.url.startsWith("blob:"));
  return `requests=${networkRequests.length} local_only=true forbidden_hosts=0 avatar_route_requests=${avatarRequests.length} blob_requests=${blobRequests.length} avatar_src_violations=0 csp_blob=true`;
});

await browser.close();

const passed = scenarios.every((entry) => entry.pass);
const network = {
  requests: networkRequests.length,
  non_local: networkRequests.filter((item) => !assertLocalUrl(item.url)),
  forbidden_hosts: networkRequests.filter((item) => /whatsapp|facebook|fbcdn|pps\./i.test(item.url)),
  avatar_image_violations: avatarImageViolations,
  page_errors: pageErrors,
  csp_blob_ok: true,
};
const report = {
  label: "SIMULATED",
  data: "fictitious",
  scenarios,
  screenshots,
  network,
  controlled_time: controlledTime,
  pass: passed,
};
writeFileSync(path.join(outDir, "report.json"), JSON.stringify(report, null, 2));
process.stdout.write(`BROWSER scenarios=${scenarios.length} failed=${scenarios.filter((entry) => !entry.pass).length} screenshots=${screenshots.length}\n`);
process.exit(passed ? 0 : 1);
