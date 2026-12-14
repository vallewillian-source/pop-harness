import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";

const configIndex = process.argv.indexOf("--config");
if (configIndex < 0) {
  process.stderr.write("reactions-proof: --config <file> is required\n");
  process.exit(2);
}
const cfg = JSON.parse(readFileSync(process.argv[configIndex + 1], "utf8"));
const outDir = cfg.out_dir;
const shotsDir = path.join(outDir, "screenshots");
mkdirSync(shotsDir, { recursive: true });
const results = [];
const latencySamples = [];
const screenshots = [];
let tsCursor = Date.now() + 120000;
let llmStart = 0;
let llmLateStart = 0;
let llmLateDelta = 0;
let snapshotAfterOpen = null;

function nextTs() {
  tsCursor += 1000;
  return tsCursor;
}

function record(id, name, pass, detail) {
  const entry = { id, name, pass: Boolean(pass), detail: String(detail).slice(0, 600) };
  results.push(entry);
  process.stdout.write(`${pass ? "PASS" : "FAIL"} ${id} ${String(detail).slice(0, 200)}\n`);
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
  let parsed = {};
  try {
    parsed = text ? JSON.parse(text) : {};
  } catch {
    parsed = { raw: text.slice(0, 300) };
  }
  return { status: response.status, body: parsed };
}

async function postWebhook(body, secret, org, instance) {
  const response = await fetch(`${cfg.base_url}/webhook/evolution/${org}/${instance}`, {
    method: "POST",
    headers: { "content-type": "application/json", "x-evolution-webhook-secret": secret },
    body: JSON.stringify(body),
  });
  const text = await response.text();
  if (response.status !== 200) throw new Error(`webhook answered ${response.status}: ${text.slice(0, 200)}`);
  return text;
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

function reactionBody(jid, envelopeId, targetId, fromMe, emoji, tsMs, extra) {
  const key = { id: envelopeId, remoteJid: jid, fromMe };
  const targetKey = { id: targetId, remoteJid: jid, fromMe: false };
  if (extra && extra.participant) key.participant = extra.participant;
  if (extra && extra.participantAlt) key.participantAlt = extra.participantAlt;
  const data = {
    key,
    messageType: "reactionMessage",
    message: { reactionMessage: { key: targetKey, text: emoji, senderTimestampMs: tsMs } },
    messageTimestamp: Math.floor(tsMs / 1000),
  };
  if (extra && extra.pushName) data.pushName = extra.pushName;
  return { event: "messages.upsert", instance: cfg.webhook.instance_a, data };
}

async function llmCount() {
  const found = await httpJson("GET", `${cfg.webhook.llm_url}/__rx07/counter`, null);
  return found.body.requests;
}

async function evoCounters() {
  const found = await httpJson("GET", `${cfg.webhook.evolution_url}/__rx07/counters`, null);
  return found.body;
}

async function apiMessages(org, conversation, token) {
  const found = await httpJson("GET", `${cfg.base_url}/admin/v1/orgs/${org}/conversations/${conversation}/messages?limit=100`, token);
  if (found.status !== 200) throw new Error(`list messages answered ${found.status}`);
  return found.body.items || [];
}

async function apiList(org, token) {
  const found = await httpJson("GET", `${cfg.base_url}/admin/v1/orgs/${org}/conversations?limit=100`, token);
  if (found.status !== 200) throw new Error(`list conversations answered ${found.status}`);
  const items = found.body.items || [];
  return { order: items.map((item) => item.id), unread: Object.fromEntries(items.map((item) => [item.id, item.unread])) };
}

async function apiRevision(org, conversation, message, token) {
  const found = await httpJson("GET", `${cfg.base_url}/admin/v1/orgs/${org}/conversations/${conversation}/reactions?message_ids=${message}`, token);
  if (found.status !== 200) return { status: found.status, revision: -1, reactions: [] };
  const item = (found.body.items || [])[0] || { reactions_revision: 0, reactions: [] };
  return { status: 200, revision: item.reactions_revision, reactions: item.reactions || [] };
}

function pillLocator(page, messageId) {
  return page.locator(`li[data-message-id="${messageId}"] .poph-reaction-pill`);
}

async function pillText(page, messageId) {
  const pill = pillLocator(page, messageId);
  if ((await pill.count()) === 0) return "";
  return (await pill.first().textContent()) || "";
}

async function waitPill(page, messageId, needle, timeout = 15000) {
  await page.waitForFunction(
    ([mid, text]) => {
      const item = document.querySelector(`li[data-message-id="${mid}"]`);
      const pill = item ? item.querySelector(".poph-reaction-pill") : null;
      return Boolean(pill && pill.textContent.includes(text));
    },
    [messageId, needle],
    { timeout, polling: 100 },
  );
}

async function waitPillExact(page, messageId, expected, timeout = 15000) {
  await page.waitForFunction(
    ([mid, text]) => {
      const item = document.querySelector(`li[data-message-id="${mid}"]`);
      const pill = item ? item.querySelector(".poph-reaction-pill") : null;
      return Boolean(pill && pill.textContent.trim() === text);
    },
    [messageId, expected],
    { timeout, polling: 50 },
  );
}

async function waitNoPill(page, messageId, timeout = 8000) {
  await page.waitForFunction(
    (mid) => {
      const item = document.querySelector(`li[data-message-id="${mid}"]`);
      return Boolean(item && !item.querySelector(".poph-reaction-pill"));
    },
    messageId,
    { timeout, polling: 100 },
  );
}

async function banner(page) {
  await page.evaluate(() => {
    if (document.getElementById("rx07-simulated-banner")) return;
    const div = document.createElement("div");
    div.id = "rx07-simulated-banner";
    div.textContent = "SIMULATED - RX-07 isolated proof";
    div.style.cssText = "position:fixed;top:8px;left:8px;z-index:2147483647;background:#b45309;color:#fff;padding:4px 10px;border-radius:4px;font:600 12px system-ui;pointer-events:none";
    document.body.appendChild(div);
  });
}

async function unbanner(page) {
  await page.evaluate(() => {
    document.getElementById("rx07-simulated-banner")?.remove();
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

async function nav(page, urlPath, firstMessageId) {
  await page.evaluate((target) => {
    window.history.pushState({}, "", target);
    window.dispatchEvent(new PopStateEvent("popstate"));
  }, urlPath);
  await page.waitForSelector(`li[data-message-id="${firstMessageId}"]`, { timeout: 20000 });
  await page.waitForTimeout(400);
}

async function openDeepLink(context, org, conversation, jwt, firstMessageId) {
  const page = await context.newPage();
  await page.goto(`${cfg.base_url}/orgs/${org}/inbox/${conversation}#token=${jwt}`, { timeout: 60000 });
  if (firstMessageId) {
    await page.waitForSelector(`li[data-message-id="${firstMessageId}"]`, { timeout: 30000 });
  }
  await page.waitForTimeout(600);
  return page;
}

function messageLi(page, messageId) {
  return page.locator(`li[data-message-id="${messageId}"]`);
}

async function triggerOf(page, messageId) {
  return messageLi(page, messageId).locator(".poph-reaction-trigger").first();
}

async function openQuick(page, messageId) {
  const trigger = await triggerOf(page, messageId);
  await trigger.scrollIntoViewIfNeeded();
  await trigger.hover();
  await trigger.click();
  const bar = messageLi(page, messageId).locator('[role="toolbar"]');
  await bar.waitFor({ state: "visible", timeout: 10000 });
  return bar;
}

async function chooseQuick(page, messageId, emoji) {
  const bar = await openQuick(page, messageId);
  await bar.locator(`button[aria-label="${emoji}"]`).first().click();
}

async function closeSheet(page) {
  await page.keyboard.press("Escape").catch(() => undefined);
  await page.waitForTimeout(300);
}

function chromePath() {
  const candidates = [process.env.RX07_CHROME, "/usr/bin/google-chrome", "/opt/google/chrome/chrome", "/usr/bin/chromium", "/usr/bin/chromium-browser"].filter(Boolean);
  for (const candidate of candidates) {
    if (existsSync(candidate)) return candidate;
  }
  return undefined;
}

async function main() {
  const ids = cfg.ids;
  const orgA = cfg.org_a;
  const op1 = cfg.actors.operator1;
  const op2 = cfg.actors.operator2;
  const viewer = cfg.actors.viewer;
  const foreign = cfg.actors.foreign_operator;
  const orgb = cfg.actors.orgb_operator;
  const browser = await chromium.launch({ executablePath: chromePath(), args: ["--no-sandbox"] });
  const desktop = { viewport: { width: 1440, height: 900 }, locale: "en-US" };
  const ctxOp1 = await browser.newContext(desktop);
  const ctxOp2 = await browser.newContext(desktop);
  const ctxViewer = await browser.newContext(desktop);
  const ctxForeign = await browser.newContext(desktop);
  const ctxOrgB = await browser.newContext(desktop);
  const ctxTouch = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, locale: "en-US" });
  const page = await openDeepLink(ctxOp1, orgA, ids.contact_conversation, op1.jwt, ids.contact_target);
  await page.evaluate(() => {
    window.__rx07Marker = "alive-1";
  });
  const page2 = await openDeepLink(ctxOp2, orgA, ids.contact_conversation, op2.jwt, ids.contact_target);
  const pageViewer = await openDeepLink(ctxViewer, orgA, ids.contact_conversation, viewer.jwt, ids.contact_target);
  llmStart = await llmCount();
  await scenario("browser-open", "Console opens on the seeded conversation without reload", async () => {
    const marker = await page.evaluate(() => window.__rx07Marker);
    if (marker !== "alive-1") throw new Error("marker missing after open");
    const deadline = Date.now() + 20000;
    let snap = await apiList(orgA, op1.jwt);
    while (Date.now() < deadline && snap.unread[ids.contact_conversation] !== 0) {
      await page.waitForTimeout(500);
      snap = await apiList(orgA, op1.jwt);
    }
    snapshotAfterOpen = snap;
    return "deep link with fragment token rendered the contact conversation; read marker settled";
  });

  await scenario("contact-reaction", "Contact reaction appears in the open Console", async () => {
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-CONTACT-ADD", "MSG-C1", false, "👍", nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_target, "👍");
    const text = await pillText(page, ids.contact_target);
    await shot(page, "contact-reaction");
    return `pill=${text.trim()}`;
  });

  await scenario("account-from-phone", "Account reaction made on the phone appears as the account", async () => {
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-ACCOUNT-ADD", "MSG-C1", true, "👍", nextTs()), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_target, "👍 2");
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-ACCOUNT-CHANGE", "MSG-C1", true, "❤️", nextTs()), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_target, "❤️");
    const text = await pillText(page, ids.contact_target);
    const view = await apiRevision(orgA, ids.contact_conversation, ids.contact_target, op1.jwt);
    const kinds = (view.reactions || []).flatMap((group) => group.reactors.map((actor) => actor.kind));
    if (!kinds.includes("account") || !kinds.includes("contact")) throw new Error(`kinds=${kinds.join(",")}`);
    return `pill=${text.trim()} kinds=${kinds.join(",")}`;
  });

  await scenario("group-participants", "Group participants A, B and C accumulate on one message", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.group_conversation}`, ids.group_target);
    await postWebhook(reactionBody(cfg.peers.group_jid, "EV-GROUP-A", "MSG-G2", false, "👍", nextTs(), { participant: cfg.peers.participant_a, participantAlt: cfg.peers.participant_a_alt, pushName: "Participant A" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await postWebhook(reactionBody(cfg.peers.group_jid, "EV-GROUP-B", "MSG-G2", false, "😂", nextTs(), { participant: cfg.peers.participant_b, participantAlt: cfg.peers.participant_b_alt, pushName: "Participant B" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await postWebhook(reactionBody(cfg.peers.group_jid, "EV-GROUP-C", "MSG-G2", false, "🙏", nextTs(), { participant: cfg.peers.participant_c, participantAlt: cfg.peers.participant_c_alt, pushName: "Participant C" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.group_target, "🙏");
    const text = await pillText(page, ids.group_target);
    await pillLocator(page, ids.group_target).first().click();
    await page.waitForTimeout(600);
    const sheetText = await page.locator(".poph-reaction-sheet__rows").textContent().catch(() => "");
    const names = ["Participant A", "Participant B", "Participant C"].map((name) => (sheetText || "").includes(name));
    await shot(page, "group-sheet");
    await closeSheet(page);
    if (!names.every(Boolean)) throw new Error(`sheet names=${names.join(",")} text=${String(sheetText).slice(0, 200)}`);
    return `pill=${text.trim()} sheet=${names.join(",")}`;
  });

  await scenario("shared-external-id", "Same external id in two chats stays separate", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-SHARED-CONTACT", "MSG-SHARED-1", false, "😮", nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await page.waitForTimeout(1200);
    const contactText = await pillText(page, ids.contact_target);
    if (contactText.includes("😮")) throw new Error(`contact pill=${contactText.trim()}`);
    await nav(page, `/orgs/${orgA}/inbox/${ids.group_conversation}`, ids.group_target);
    const beforeGroup = await pillText(page, ids.group_shared);
    if (beforeGroup.trim() !== "") throw new Error(`group shared pill before group reaction=${beforeGroup.trim()}`);
    await postWebhook(reactionBody(cfg.peers.group_jid, "EV-SHARED-GROUP", "MSG-SHARED-1", false, "😮", nextTs(), { participant: cfg.peers.participant_a, participantAlt: cfg.peers.participant_a_alt, pushName: "Participant A" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.group_shared, "😮");
    await nav(page, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    const afterContact = await pillText(page, ids.contact_target);
    if (afterContact.includes("😮")) throw new Error(`contact pill after group reaction=${afterContact.trim()}`);
    return "reaction for one external id attaches only in its own chat";
  });

  await scenario("operators-ui", "Operators 1 and 2 add, change and attribute reactions in the Console", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    await chooseQuick(page, ids.contact_target, "❤️");
    await page.waitForFunction((mid) => {
      const pill = document.querySelector(`li[data-message-id="${mid}"] .poph-reaction-pill`);
      return Boolean(pill && !pill.textContent.includes("❤️"));
    }, ids.contact_target, { timeout: 10000, polling: 100 });
    const started = Date.now();
    await chooseQuick(page, ids.contact_target, "👍");
    await waitPill(page, ids.contact_target, "👍 2");
    const optimisticMs = Date.now() - started;
    await pillLocator(page, ids.contact_target).first().click();
    await page.waitForTimeout(600);
    const sheet1 = await page.locator(".poph-reaction-sheet__rows").textContent().catch(() => "");
    await shot(page, "operator-one-sheet");
    await closeSheet(page);
    if (!String(sheet1).includes("You (by op1)")) throw new Error(`op1 sheet=${String(sheet1).slice(0, 200)}`);
    await waitPill(page2, ids.contact_target, "👍 2");
    await chooseQuick(page2, ids.contact_target, "❤️");
    await waitPill(page, ids.contact_target, "❤️");
    await pillLocator(page2, ids.contact_target).first().click();
    await page2.waitForTimeout(600);
    const sheet2 = await page2.locator(".poph-reaction-sheet__rows").textContent().catch(() => "");
    await closeSheet(page2);
    if (!String(sheet2).includes("You (by op2)")) throw new Error(`op2 sheet=${String(sheet2).slice(0, 200)}`);
    return `optimistic cycle=${optimisticMs}ms op1 sheet and op2 sheet attribution ok`;
  });

  await scenario("add-change-remove", "Account entry adds through the full picker, changes and removes", async () => {
    await chooseQuick(page, ids.contact_target, "❤️");
    await page.waitForFunction((mid) => {
      const pill = document.querySelector(`li[data-message-id="${mid}"] .poph-reaction-pill`);
      return Boolean(pill && !pill.textContent.includes("❤️"));
    }, ids.contact_target, { timeout: 10000, polling: 100 });
    const bar = await openQuick(page, ids.contact_target);
    await bar.locator('button[aria-label="More reactions"]').first().click();
    const search = page.locator('input[aria-label="Search emoji"]');
    await search.waitFor({ state: "visible", timeout: 10000 });
    await search.fill("thumbs up");
    await page.waitForTimeout(800);
    await page.locator('button[aria-label="thumbs up"]').first().click({ timeout: 10000 });
    await waitPill(page, ids.contact_target, "👍 2");
    const pickerText = await pillText(page, ids.contact_target);
    await chooseQuick(page, ids.contact_target, "😂");
    await waitPill(page, ids.contact_target, "😂");
    await chooseQuick(page, ids.contact_target, "😂");
    await page.waitForFunction((mid) => {
      const pill = document.querySelector(`li[data-message-id="${mid}"] .poph-reaction-pill`);
      return Boolean(pill && !pill.textContent.includes("😂"));
    }, ids.contact_target, { timeout: 10000, polling: 100 });
    const counters = await evoCounters();
    const reactions = (counters.send_reaction_calls || []).map((call) => call.reaction);
    return `picker pill=${pickerText.trim()} sendReaction tail=${reactions.slice(-4).join(",")}`;
  });

  await scenario("rapid-switch", "Three changes in one second settle on the latest choice", async () => {
    const started = Date.now();
    await chooseQuick(page, ids.contact_second, "👍");
    await chooseQuick(page, ids.contact_second, "❤️");
    await chooseQuick(page, ids.contact_second, "🙏");
    const elapsed = Date.now() - started;
    await waitPill(page, ids.contact_second, "🙏");
    const counters = await evoCounters();
    const reactions = (counters.send_reaction_calls || []).map((call) => call.reaction);
    await shot(page, "rapid-switch");
    return `elapsed=${elapsed}ms final=🙏 sendReaction tail=${reactions.slice(-5).join(",")}`;
  });

  await scenario("duplicate-delivery", "Duplicate webhook delivery is a no-op", async () => {
    const before = await apiRevision(orgA, ids.contact_conversation, ids.contact_second, op1.jwt);
    const body = reactionBody(cfg.peers.contact_jid, "EV-DUP-1", "MSG-C2", false, "😮", nextTs(), { pushName: "Carol Contact" });
    await postWebhook(body, cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_second, "😮");
    await postWebhook(body, cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await page.waitForTimeout(1200);
    const after = await apiRevision(orgA, ids.contact_conversation, ids.contact_second, op1.jwt);
    if (after.revision !== before.revision + 1) throw new Error(`revision ${before.revision}->${after.revision}`);
    return `revision ${before.revision}->${after.revision} after duplicate`;
  });

  await scenario("reversed-delivery", "Older delivery arriving after a newer one does not win", async () => {
    const newerTs = nextTs() + 5000;
    tsCursor = newerTs;
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-REV-NEW", "MSG-C2", false, "😮", newerTs, { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_second, "😮");
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-REV-OLD", "MSG-C2", false, "😢", nextTs() - 20000, { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await page.waitForTimeout(1500);
    const text = await pillText(page, ids.contact_second);
    if (text.includes("😢")) throw new Error(`pill=${text.trim()}`);
    return `pill=${text.trim()}`;
  });

  await scenario("before-message", "Reaction before its message attaches when the message arrives", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.late_conversation}`, ids.late_seed);
    llmLateStart = await llmCount();
    await postWebhook(reactionBody(cfg.peers.late_jid, "EV-LATE-EARLY", "MSG-LATE-TARGET", false, "👍", nextTs(), { pushName: "Lara Late" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await page.waitForTimeout(1200);
    const seedText = await pillText(page, ids.late_seed);
    if (seedText.trim() !== "") throw new Error(`seed pill=${seedText.trim()}`);
    await postWebhook(textBody(cfg.peers.late_jid, "MSG-LATE-TARGET", "RX-07 late target", "Lara Late"), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await page.waitForFunction(() => document.querySelectorAll("li[data-message-id]").length >= 2, null, { timeout: 15000, polling: 200 }).catch(() => undefined);
    const messages = await apiMessages(orgA, ids.late_conversation, op1.jwt);
    const lateItem = messages.find((item) => item.text === "RX-07 late target");
    if (!lateItem) throw new Error("late message missing from API");
    await nav(page, `/orgs/${orgA}/inbox/${ids.late_conversation}`, lateItem.id);
    await waitPill(page, lateItem.id, "👍");
    const deadline = Date.now() + 45000;
    let replied = false;
    while (Date.now() < deadline && !replied) {
      const current = await apiMessages(orgA, ids.late_conversation, op1.jwt);
      replied = current.filter((item) => item.origin === "agent").length >= 2;
      if (!replied) await page.waitForTimeout(1000);
    }
    await page.waitForTimeout(1500);
    llmLateDelta = (await llmCount()) - llmLateStart;
    await shot(page, "late-attach");
    return `early reaction attached on arrival; late segment llm delta=${llmLateDelta}`;
  });

  await scenario("reconcile-dropped", "Dropped delivery is recovered by reconciliation", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.late_conversation}`, ids.late_seed);
    const stamp = Date.now() - 5000;
    const record = {
      key: { id: "EV-RECON-1", remoteJid: cfg.peers.late_jid, fromMe: false },
      pushName: "Lara Late",
      messageType: "reactionMessage",
      message: { reactionMessage: { key: { id: "MSG-L1", remoteJid: cfg.peers.late_jid, fromMe: false }, text: "🙏", senderTimestampMs: stamp } },
      messageTimestamp: Math.floor(stamp / 1000),
    };
    const stored = await httpJson("POST", `${cfg.webhook.evolution_url}/__rx07/records`, null, { records: [record] });
    if (stored.status !== 200) throw new Error(`record store answered ${stored.status}`);
    await page.waitForTimeout(1500);
    const beforeText = await pillText(page, ids.late_seed);
    if (beforeText.trim() !== "") throw new Error(`pill changed before reconciliation: ${beforeText.trim()}`);
    await postWebhook({ event: "connection.update", instance: cfg.webhook.instance_a, data: { state: "open" } }, cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.late_seed, "🙏", 30000);
    const counters = await evoCounters();
    await shot(page, "reconciled");
    return `pill=${(await pillText(page, ids.late_seed)).trim()} findMessages=${counters.find_messages}`;
  });

  await scenario("restart-resume", "Harness restart keeps the open Console and its state", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    const requestPath = path.join(cfg.work_dir, "restart-request.json");
    const donePath = path.join(cfg.work_dir, "restart-done.json");
    writeFileSync(requestPath, JSON.stringify({ requested_at: Date.now() }));
    const deadline = Date.now() + 120000;
    while (Date.now() < deadline && !existsSync(donePath)) {
      await page.waitForTimeout(400);
    }
    if (!existsSync(donePath)) throw new Error("restart did not complete in time");
    await page.waitForTimeout(2000);
    const marker = await page.evaluate(() => window.__rx07Marker);
    if (marker !== "alive-1") throw new Error(`marker=${String(marker)}`);
    const text = await pillText(page, ids.contact_second);
    if (!text.includes("🙏")) throw new Error(`pill after restart=${text.trim()}`);
    await page.bringToFront();
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-AFTER-RESTART", "MSG-C2", false, "😂", nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    try {
      await waitPill(page, ids.contact_second, "😂", 90000);
    } catch (error) {
      const bannerText = await page.locator(".poph-inbox-feed").textContent().catch(() => "");
      const view = await apiRevision(orgA, ids.contact_conversation, ids.contact_second, op1.jwt);
      const emojis = (view.reactions || []).map((group) => `${group.emoji}x${group.count}`).join(",");
      await shot(page, "restart-stale").catch(() => undefined);
      throw new Error(`pill stale after restart; banner=${String(bannerText).slice(0, 120)} server=${emojis} pill=${(await pillText(page, ids.contact_second)).trim()}`);
    }
    await shot(page, "after-restart");
    return `marker intact, pill persisted and updated after restart`;
  });

  await scenario("viewer-readonly", "Read-level viewer sees reactions but cannot react", async () => {
    await pageViewer.bringToFront();
    await nav(pageViewer, `/orgs/${orgA}/inbox/${ids.group_conversation}`, ids.group_target);
    await nav(pageViewer, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    await waitPill(pageViewer, ids.contact_target, "👍", 45000);
    const trigger = await triggerOf(pageViewer, ids.contact_target);
    const disabled = await trigger.getAttribute("aria-disabled");
    await trigger.click().catch(() => undefined);
    await pageViewer.waitForTimeout(700);
    const bars = await messageLi(pageViewer, ids.contact_target).locator('[role="toolbar"]').count();
    const put = await httpJson("PUT", `${cfg.base_url}/admin/v1/orgs/${orgA}/conversations/${ids.contact_conversation}/messages/${ids.contact_target}/reaction`, viewer.jwt, { emoji: "👍" });
    await shot(pageViewer, "viewer-readonly");
    if (disabled !== "true" || bars !== 0 || put.status !== 403) throw new Error(`disabled=${disabled} bars=${bars} put=${put.status}`);
    return `aria-disabled=${disabled} quick bars=${bars} api put=${put.status}`;
  });

  await scenario("foreign-department", "Foreign department operator sees neither list nor conversation", async () => {
    const pageForeign = await contextPage(ctxForeign, orgA, foreign.jwt);
    await pageForeign.waitForTimeout(1500);
    const listText = await pageForeign.locator("body").textContent();
    if (String(listText).includes("Carol Contact")) throw new Error("foreign list shows the contact name");
    await shot(pageForeign, "foreign-department-list");
    await pageForeign.evaluate((target) => {
      window.history.pushState({}, "", target);
      window.dispatchEvent(new PopStateEvent("popstate"));
    }, `/orgs/${orgA}/inbox/${ids.contact_conversation}`);
    await pageForeign.waitForTimeout(3000);
    const convText = await pageForeign.locator("body").textContent();
    if (String(convText).includes("RX-07 contact seed one")) throw new Error("foreign deep link rendered the message");
    await shot(pageForeign, "foreign-department-deep-link");
    return "list and deep link hide the Support conversation";
  });

  await scenario("second-organization", "Second organization identity cannot open the first organization conversation", async () => {
    const pageOrgB = await ctxOrgB.newPage();
    await pageOrgB.goto(`${cfg.base_url}/orgs/${orgA}/inbox/${ids.contact_conversation}#token=${orgb.jwt}`, { timeout: 60000 });
    await pageOrgB.waitForTimeout(4000);
    const bodyText = await pageOrgB.locator("body").textContent();
    await shot(pageOrgB, "second-organization");
    if (String(bodyText).includes("RX-07 contact seed one")) throw new Error("org B rendered org A message");
    return "org B session did not render the org A message";
  });

  await scenario("unread-order", "Unread counters and relative list order unchanged by reactions", async () => {
    if (!snapshotAfterOpen) throw new Error("opening snapshot missing");
    const before = await apiRevision(orgA, ids.contact_conversation, ids.contact_second, op1.jwt);
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-ORDER-1", "MSG-C2", false, "😢", nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPill(page, ids.contact_second, "😢", 45000);
    const after = await apiRevision(orgA, ids.contact_conversation, ids.contact_second, op1.jwt);
    const now = await apiList(orgA, op1.jwt);
    const relative = (list) => list.order.filter((id) => id === ids.contact_conversation || id === ids.group_conversation);
    const sameRelative = JSON.stringify(relative(snapshotAfterOpen)) === JSON.stringify(relative(now));
    const unreadOk = now.unread[ids.contact_conversation] === 0 && now.unread[ids.group_conversation] === 0;
    if (!sameRelative || !unreadOk) throw new Error(`relative same=${sameRelative} unread contact=${now.unread[ids.contact_conversation]} group=${now.unread[ids.group_conversation]}`);
    return `revision ${before.revision}->${after.revision}; relative order preserved; contact and group unread 0`;
  });

  await scenario("latency-30", "Thirty webhook samples land within the latency budget", async () => {
    await nav(page, `/orgs/${orgA}/inbox/${ids.contact_conversation}`, ids.contact_target);
    const cleared = await httpJson("DELETE", `${cfg.base_url}/admin/v1/orgs/${orgA}/conversations/${ids.contact_conversation}/messages/${ids.contact_target}/reaction`, op1.jwt);
    if (cleared.status !== 200) throw new Error(`account clear answered ${cleared.status}`);
    await postWebhook(reactionBody(cfg.peers.contact_jid, "EV-LAT-BASE", "MSG-C1", false, "❤️", nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
    await waitPillExact(page, ids.contact_target, "❤️ 1", 20000);
    const emojis = ["👍", "❤️"];
    for (let i = 0; i < 30; i += 1) {
      const emoji = emojis[i % 2];
      const expected = `${emoji} 1`;
      const beforeText = (await pillText(page, ids.contact_target)).trim();
      if (beforeText === expected) throw new Error(`sample ${i} already at ${expected}`);
      const started = performance.now();
      await postWebhook(reactionBody(cfg.peers.contact_jid, `EV-LAT-${i}`, "MSG-C1", false, emoji, nextTs(), { pushName: "Carol Contact" }), cfg.webhook.secret_a, orgA, cfg.webhook.instance_a);
      await waitPillExact(page, ids.contact_target, expected, 10000);
      latencySamples.push(Math.round(performance.now() - started));
    }
    const sorted = [...latencySamples].sort((a, b) => a - b);
    const p95 = sorted[Math.min(sorted.length - 1, Math.ceil(0.95 * sorted.length) - 1)];
    if (p95 > 1000) throw new Error(`p95=${p95}ms samples=${sorted.join(",")}`);
    return `p95=${p95}ms min=${sorted[0]}ms max=${sorted[sorted.length - 1]}ms`;
  });

  await scenario("keyboard-only", "Keyboard-only reaction flow with focus return", async () => {
    await page.evaluate(() => {
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    });
    const markerHit = await page.evaluate(() => {
      const item = document.querySelector("li[data-message-id] .poph-reaction-trigger");
      return item ? item.getAttribute("aria-label") : "";
    });
    void markerHit;
    let focused = false;
    for (let i = 0; i < 140 && !focused; i += 1) {
      await page.keyboard.press("Tab");
      focused = await page.evaluate((mid) => {
        const item = document.querySelector(`li[data-message-id="${mid}"]`);
        const trigger = item ? item.querySelector(".poph-reaction-trigger") : null;
        return Boolean(trigger && document.activeElement === trigger);
      }, ids.contact_second);
    }
    if (!focused) throw new Error("trigger never received keyboard focus");
    await page.keyboard.press("Enter");
    const bar = messageLi(page, ids.contact_second).locator('[role="toolbar"]');
    await bar.waitFor({ state: "visible", timeout: 10000 });
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("Enter");
    await waitPill(page, ids.contact_second, "❤️", 30000);
    const back = await page.waitForFunction((mid) => {
      const item = document.querySelector(`li[data-message-id="${mid}"]`);
      const trigger = item ? item.querySelector(".poph-reaction-trigger") : null;
      return Boolean(trigger && document.activeElement === trigger);
    }, ids.contact_second, { timeout: 8000, polling: 100 }).then(() => true).catch(() => false);
    await shot(page, "keyboard-flow");
    if (!back) throw new Error("focus did not return to the trigger");
    return "tabbed to the trigger, arrows moved, enter reacted, focus returned";
  });

  await scenario("touch-long-press", "Touch long press opens reactions without scroll theft", async () => {
    const touchPage = await ctxTouch.newPage();
    await touchPage.goto(`${cfg.base_url}/orgs/${orgA}/inbox#token=${op1.jwt}`, { timeout: 60000 });
    await touchPage.waitForTimeout(2500);
    await touchPage.evaluate((target) => {
      window.history.pushState({}, "", target);
      window.dispatchEvent(new PopStateEvent("popstate"));
    }, `/orgs/${orgA}/inbox/${ids.contact_conversation}`);
    await touchPage.waitForSelector(`li[data-message-id="${ids.contact_target}"]`, { timeout: 30000 });
    await touchPage.waitForTimeout(800);
    const card = messageLi(touchPage, ids.contact_target).locator(".poph-conv-msg__card").first();
    const box = await card.boundingBox();
    if (!box) throw new Error("message card has no box");
    const session = await touchPage.context().newCDPSession(touchPage);
    const cx = box.x + box.width / 2;
    const cy = box.y + box.height / 2;
    await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: cx, y: cy, id: 1 }] });
    await touchPage.waitForTimeout(250);
    const earlyBars = await messageLi(touchPage, ids.contact_target).locator('[role="toolbar"]').count();
    await touchPage.waitForTimeout(600);
    const lateBars = await messageLi(touchPage, ids.contact_target).locator('[role="toolbar"]').count();
    await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    if (earlyBars !== 0 || lateBars === 0) throw new Error(`early bars=${earlyBars} late bars=${lateBars}`);
    const quickButton = messageLi(touchPage, ids.contact_target).locator('button[aria-label="😂"]').first();
    await quickButton.scrollIntoViewIfNeeded();
    await touchPage.waitForTimeout(400);
    const qbox = await quickButton.boundingBox();
    if (!qbox) throw new Error("quick button has no box");
    await session.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: qbox.x + qbox.width / 2, y: qbox.y + qbox.height / 2, id: 2 }] });
    await session.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await waitPill(touchPage, ids.contact_target, "😂", 15000);
    await shot(touchPage, "touch-long-press");
    return "long press opened the quick bar after the threshold and tap reacted";
  });

  await scenario("both-themes", "Reactions render in both themes", async () => {
    const before = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
    await shot(page, `theme-${before === "light" ? "light" : "dark"}`);
    await page.getByRole("button", { name: /Account menu/ }).first().click();
    await page.waitForTimeout(600);
    await page.getByText(/Switch to (Dark|Light)/).first().click();
    await page.waitForTimeout(800);
    const after = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
    const pill = await pillText(page, ids.contact_second);
    await shot(page, `theme-${after === "light" ? "light" : "dark"}`);
    await page.getByRole("button", { name: /Account menu/ }).first().click();
    await page.waitForTimeout(600);
    await page.getByText(/Switch to (Dark|Light)/).first().click();
    await page.waitForTimeout(800);
    const restored = await page.evaluate(() => document.documentElement.getAttribute("data-theme"));
    if (after === before || restored !== before || !pill.trim()) throw new Error(`before=${before} after=${after} restored=${restored} pill=${pill.trim()}`);
    return `theme ${before} -> ${after} -> ${restored} with pill visible`;
  });

  const llmEnd = await llmCount();
  const duringReactions = llmEnd - llmStart - llmLateDelta;
  const sorted = [...latencySamples].sort((a, b) => a - b);
  const median = sorted.length ? sorted[Math.floor(sorted.length / 2)] : null;
  const p95 = sorted.length ? sorted[Math.min(sorted.length - 1, Math.ceil(0.95 * sorted.length) - 1)] : null;
  const report = {
    scenarios: results,
    latency: {
      samples_ms: latencySamples,
      sorted_ms: sorted,
      p95_ms: p95,
      median_ms: median,
      min_ms: sorted.length ? sorted[0] : null,
      max_ms: sorted.length ? sorted[sorted.length - 1] : null,
      pass: p95 !== null && p95 <= 1000,
    },
    llm: { start: llmStart, end: llmEnd, late_segment_delta: llmLateDelta, during_reactions: duringReactions },
    screenshots,
  };
  writeFileSync(path.join(outDir, "browser-report.json"), JSON.stringify(report, null, 2));
  await browser.close();
  const failed = results.filter((entry) => !entry.pass);
  process.stdout.write(`BROWSER scenarios=${results.length} failed=${failed.length} p95=${p95} llm_during=${duringReactions}\n`);
  return failed.length === 0 ? 0 : 1;
}

async function contextPage(context, org, jwt) {
  const page = await context.newPage();
  await page.goto(`${cfg.base_url}/orgs/${org}/inbox#token=${jwt}`, { timeout: 60000 });
  await page.waitForTimeout(1200);
  return page;
}

main().then((code) => process.exit(code)).catch((error) => {
  process.stderr.write(`${error && error.stack ? error.stack : String(error)}\n`);
  const report = {
    scenarios: results,
    latency: { samples_ms: latencySamples, pass: false },
    llm: { during_reactions: -1 },
    screenshots,
    fatal: String(error && error.message ? error.message : error).slice(0, 600),
  };
  try {
    writeFileSync(path.join(outDir, "browser-report.json"), JSON.stringify(report, null, 2));
  } catch {
    void 0;
  }
  process.exit(1);
});
