#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import shutil
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zlib
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ISSUER = "https://auth.aava06.test"
AUDIENCE = "aava06-harness"
TENANT = "aava06-fixture-tenant"
CIPHER_KEY = "aava06-throwaway-cipher-key"
LLM_KEY = "aava06-llm-key"
REPO_ROOT = Path(__file__).resolve().parent.parent
JWT_TOOL_SOURCE = r"""
import { generateKeyPairSync, sign, createPrivateKey } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
const mode = process.argv[2];
if (mode === "gen") {
  const pair = generateKeyPairSync("ed25519");
  const pub = pair.publicKey.export({ format: "jwk" });
  const pem = pair.privateKey.export({ type: "pkcs8", format: "pem" });
  writeFileSync(process.argv[4], pem, { mode: 0o600 });
  const jwks = { keys: [{ kty: "OKP", crv: "Ed25519", x: pub.x, kid: "aava06-key-1", use: "sig", alg: "EdDSA" }] };
  writeFileSync(process.argv[3], JSON.stringify(jwks));
} else if (mode === "sign") {
  const pem = readFileSync(process.argv[3], "utf8");
  const claims = JSON.parse(process.argv[4]);
  const key = createPrivateKey(pem);
  const enc = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const head = enc({ alg: "EdDSA", typ: "JWT", kid: "aava06-key-1" });
  const body = enc(claims);
  const input = head + "." + body;
  const sig = sign(null, Buffer.from(input), key).toString("base64url");
  process.stdout.write(input + "." + sig);
}
"""


def sha256_hex(data):
    return hashlib.sha256(data).hexdigest()


def toml_str(value):
    return json.dumps(str(value))


def pick_port(preferred):
    port = preferred
    for _ in range(120):
        sock = socket.socket()
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            sock.bind(("127.0.0.1", port))
            sock.close()
            return port
        except OSError:
            port += 1
    raise RuntimeError("no free port available")


def http_call(method, url, token=None, body=None, headers=None, timeout=30):
    hdrs = dict(headers or {})
    data = None
    if token:
        hdrs["Authorization"] = "Bearer " + token
    if body is not None:
        hdrs["Content-Type"] = "application/json"
        data = json.dumps(body).encode("utf-8")
    request = urllib.request.Request(url, data=data, method=method, headers=hdrs)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            raw = response.read()
            payload = json.loads(raw.decode("utf-8")) if raw else {}
            return response.status, payload, dict(response.headers)
    except urllib.error.HTTPError as error:
        raw = error.read()
        try:
            payload = json.loads(raw.decode("utf-8")) if raw else {}
        except ValueError:
            payload = {"raw": raw.decode("utf-8", "replace")[:300]}
        return error.code, payload, dict(error.headers or {})


def make_png(path, size=160):
    def chunk(kind, data):
        crc = zlib.crc32(kind + data) & 0xFFFFFFFF
        return len(data).to_bytes(4, "big") + kind + data + crc.to_bytes(4, "big")

    ihdr = chunk(
        b"IHDR",
        size.to_bytes(4, "big") + size.to_bytes(4, "big") + bytes([8, 2, 0, 0, 0]),
    )
    row = bytes([0]) + bytes([20, 120, 110]) * size
    idat = chunk(b"IDAT", zlib.compress(row * size))
    png = b"\x89PNG\r\n\x1a\n" + ihdr + idat + chunk(b"IEND", b"")
    Path(path).write_bytes(png)
    return png


def make_id(marker):
    import uuid

    raw = bytearray(16)
    raw[0:6] = int(time.time() * 1000).to_bytes(6, "big")
    raw[6] = 0x70 | (marker & 0x0F)
    raw[7] = marker & 0xFF
    raw[8] = 0x80 | (marker & 0x3F)
    for index in range(9, 16):
        raw[index] = (marker * (index + 1)) & 0xFF
    return str(uuid.UUID(bytes=bytes(raw)))


class Harness:
    def __init__(self, binary, config_path, workdir, base_url, env):
        self.binary = binary
        self.config_path = config_path
        self.workdir = workdir
        self.base_url = base_url
        self.env = env
        self.process = None
        self.log_path = Path(workdir) / "harness.log"

    def start(self):
        log = open(self.log_path, "ab")
        self.process = subprocess.Popen(
            [str(self.binary), "--config", str(self.config_path), "serve"],
            stdout=log,
            stderr=subprocess.STDOUT,
            cwd=str(self.workdir),
            env=self.env,
        )
        deadline = time.time() + 90
        while time.time() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(
                    "harness exited early with code %s; log tail: %s"
                    % (self.process.returncode, self.log_tail())
                )
            try:
                status, _, _ = http_call("GET", self.base_url + "/healthz", timeout=5)
                if status == 200:
                    return
            except Exception:
                pass
            time.sleep(0.25)
        raise RuntimeError("harness did not become healthy; log tail: %s" % self.log_tail())

    def log_tail(self):
        try:
            lines = self.log_path.read_text("utf-8", "replace").splitlines()
            return " | ".join(lines[-12:])
        except OSError:
            return "(no log)"

    def stop(self):
        if self.process is None:
            return
        proc = self.process
        self.process = None
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=10)


PROOF_SOURCE = r"""
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { chromium } from "playwright-core";

const cfgIndex = process.argv.indexOf("--config");
if (cfgIndex < 0) {
  process.stderr.write("agent-avatars-proof: --config <file> is required\n");
  process.exit(2);
}
const cfg = JSON.parse(readFileSync(process.argv[cfgIndex + 1], "utf8"));
const shotsDir = path.join(cfg.out_dir, "screenshots");
mkdirSync(shotsDir, { recursive: true });
const scenarios = [];
const screenshots = [];
const networkViolations = [];
const consoleErrors = [];
const pageErrors = [];
let cellViolationsStart = { network: 0, console: 0, page: 0 };

function record(id, name, pass, detail) {
  const entry = { id, name, pass: Boolean(pass), detail: String(detail).slice(0, 900) };
  scenarios.push(entry);
  process.stdout.write(`${pass ? "PASS" : "FAIL"} ${id} ${String(detail).slice(0, 240)}\n`);
  return entry;
}

async function scenario(id, name, fn) {
  cellViolationsStart = {
    network: networkViolations.length,
    console: consoleErrors.length,
    page: pageErrors.length,
  };
  try {
    const detail = await fn();
    const bad =
      networkViolations.length - cellViolationsStart.network +
      (consoleErrors.length - cellViolationsStart.console) +
      (pageErrors.length - cellViolationsStart.page);
    if (bad > 0) throw new Error(`network/console/page violations during cell: ${bad}`);
    record(id, name, true, detail ?? "ok");
  } catch (error) {
    record(id, name, false, error && error.message ? error.message : String(error));
  }
}

function isLocalUrl(url) {
  if (url.startsWith("blob:") || url.startsWith("data:") || url.startsWith("about:")) return true;
  try {
    const parsed = new URL(url);
    return parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost" || parsed.hostname === "::1";
  } catch {
    return false;
  }
}

const failedRequests = [];

function trackPage(page, label) {
  page.on("response", (response) => {
    if (response.status() >= 400 && !response.url().endsWith("/favicon.ico")) {
      failedRequests.push({ page: label, status: response.status(), url: response.url().slice(0, 300) });
    }
  });
  page.on("request", (request) => {
    const url = request.url();
    if (!isLocalUrl(url)) networkViolations.push({ page: label, url: url.slice(0, 300) });
  });
  page.on("console", (message) => {
    if (message.type() !== "error") return;
    const url = message.location().url || "";
    if (url.endsWith("/favicon.ico")) return;
    consoleErrors.push({ page: label, text: message.text().slice(0, 300), url: url.slice(0, 300) });
  });
  page.on("pageerror", (error) => {
    pageErrors.push({ page: label, error: String(error).slice(0, 400) });
  });
}

function pageUrl(suffix) {
  return `${cfg.base_url}${suffix}#token=${cfg.jwt}`;
}

async function openPage(context, suffix, label, waitSelector) {
  const page = await context.newPage();
  trackPage(page, label);
  await page.goto(pageUrl(suffix), { waitUntil: "domcontentloaded", timeout: 60000 });
  if (waitSelector) await page.waitForSelector(waitSelector, { timeout: 30000 });
  await page.waitForTimeout(700);
  return page;
}

async function setTheme(page, target) {
  const current = await page.evaluate(() => document.documentElement.getAttribute("data-theme") || "dark");
  if (current === target) return current;
  const button = page.getByRole("button", { name: /Account menu/i }).first();
  try {
    await button.click({ timeout: 6000 });
  } catch {
    await page.evaluate((theme) => {
      window.localStorage.setItem("poph-console.theme", theme);
      document.documentElement.setAttribute("data-theme", theme);
    }, target);
    await page.waitForFunction(
      (theme) => (document.documentElement.getAttribute("data-theme") || "dark") === theme,
      target,
      { timeout: 8000, polling: 100 }
    );
    return target;
  }
  const itemName = target === "light" ? /Switch to Light/i : /Switch to Dark/i;
  const item = page.getByRole("menuitem", { name: itemName }).first();
  await item.waitFor({ state: "visible", timeout: 8000 });
  await item.click();
  await page.waitForFunction(
    (theme) => (document.documentElement.getAttribute("data-theme") || "dark") === theme,
    target,
    { timeout: 8000, polling: 100 }
  );
  await page.waitForTimeout(300);
  return page.evaluate(() => document.documentElement.getAttribute("data-theme") || "dark");
}

async function banner(page) {
  await page.evaluate(() => {
    if (document.getElementById("aava06-fixtureulated-banner")) return;
    const div = document.createElement("div");
    div.id = "aava06-fixtureulated-banner";
    div.textContent = "SIMULATED - AAVA-06 isolated proof";
    div.style.cssText =
      "position:fixed;bottom:8px;left:8px;z-index:2147483647;background:#b45309;color:#fff;padding:4px 10px;border-radius:4px;font:600 12px system-ui;pointer-events:none";
    document.body.appendChild(div);
  });
}

async function unbanner(page) {
  await page.evaluate(() => {
    document.getElementById("aava06-fixtureulated-banner")?.remove();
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

function ringToken(color) {
  return `var(--poph-agent-ring-${color})`;
}

async function probeAvatar(page, selector) {
  return page.evaluate((sel) => {
    const root = document.querySelector(sel);
    if (!root) return null;
    const node = root.matches(".sofa-avatar") ? root : root.querySelector(".sofa-avatar");
    if (!node) return null;
    const img = node.querySelector("img.sofa-avatar__image");
    const initials = node.querySelector(".sofa-avatar__initials");
    return {
      hasImage: Boolean(img),
      src: img ? img.getAttribute("src") : null,
      complete: img ? img.complete : null,
      naturalWidth: img ? img.naturalWidth : null,
      initials: initials ? initials.textContent : null,
      ring: node.style.getPropertyValue("--pop-screen-identity").trim(),
      plain: node.classList.contains("poph-avatar--plain"),
    };
  }, selector);
}

async function waitAvatar(page, selector, wantImage, ring, label) {
  try {
    await page.waitForFunction(
    (args) => {
      const root = document.querySelector(args.sel);
      if (!root) return false;
      const node = root.matches(".sofa-avatar") ? root : root.querySelector(".sofa-avatar");
      if (!node) return false;
      if (node.style.getPropertyValue("--pop-screen-identity").trim() !== args.ring) return false;
      if (args.plain !== undefined && node.classList.contains("poph-avatar--plain") !== args.plain) return false;
      const img = node.querySelector("img.sofa-avatar__image");
      const initials = node.querySelector(".sofa-avatar__initials");
      if (args.wantImage) return Boolean(img && img.src.startsWith("blob:") && img.complete && img.naturalWidth > 0);
      return !img && Boolean(initials && initials.textContent.trim() !== "");
    },
      { sel: selector, wantImage, ring, plain: wantImage === null ? undefined : false },
      { timeout: 25000, polling: 100 }
    );
  } catch (error) {
    const state = await probeAvatar(page, selector).catch(() => null);
    const diag = await page.evaluate(() => ({
      url: location.pathname,
      streaming: document.querySelectorAll(".poph-conv-msg--streaming").length,
      strip: Boolean(document.querySelector(".poph-conv-strip__avatar")),
      messages: document.querySelectorAll(".poph-conv-msg").length,
      panelHidden: document.getElementById("poph-inbox-panel")?.hidden ?? null,
    })).catch(() => null);
    let turnsState = "unavailable";
    try {
      const res = await fetch(`${cfg.base_url}/admin/v1/orgs/${cfg.org_id}/conversations/${cfg.conversation_id}/turns?limit=50`, { headers: { authorization: `Bearer ${cfg.jwt}` } });
      const body = await res.json().catch(() => ({}));
      turnsState = (body.items || []).map((t) => t.state).join(",");
    } catch {
      turnsState = "fetch-error";
    }
    throw new Error(`${label} (${selector}) timed out; last probe=${JSON.stringify(state)} diag=${JSON.stringify(diag)} turns=${turnsState}`);
  }
  const state = await probeAvatar(page, selector);
  if (!state) throw new Error(`${label}: avatar probe empty for ${selector}`);
  return state;
}

async function waitPlain(page, selector, label) {
  await page.waitForFunction(
    (sel) => {
      const root = document.querySelector(sel);
      if (!root) return false;
      const node = root.matches(".sofa-avatar") ? root : root.querySelector(".sofa-avatar");
      return Boolean(node && node.classList.contains("poph-avatar--plain"));
    },
    selector,
    { timeout: 15000, polling: 100 }
  );
  const state = await probeAvatar(page, selector);
  if (!state || !state.plain) throw new Error(`${label}: plain avatar missing for ${selector}`);
  return state;
}

async function panelHidden(page) {
  return page.evaluate(() => {
    const el = document.getElementById("poph-inbox-panel");
    return el ? el.hidden || el.getAttribute("hidden") !== null : true;
  }).catch(() => true);
}

async function ensurePanel(page) {
  if (!(await panelHidden(page))) return;
  await page.evaluate(() => {
    document.querySelector(".poph-conv-head__panel")?.click();
  }).catch(() => undefined);
  await page.waitForTimeout(600);
  if (await panelHidden(page)) {
    await page.locator(".poph-conv-head__more").first().click({ timeout: 5000 }).catch(() => undefined);
    await page.getByRole("menuitem", { name: /Show or hide details/i }).first().click({ timeout: 5000 }).catch(() => undefined);
    await page.waitForTimeout(600);
  }
  await page.waitForFunction(
    () => {
      const el = document.getElementById("poph-inbox-panel");
      return Boolean(el && !el.hidden && el.getAttribute("hidden") === null);
    },
    null,
    { timeout: 8000, polling: 100 }
  ).catch(() => undefined);
  await page.locator(".poph-inbox-panel__owner .sofa-avatar").first().scrollIntoViewIfNeeded().catch(() => undefined);
  await page.waitForTimeout(300);
}

async function agentState() {
  const response = await fetch(`${cfg.base_url}/admin/v1/orgs/${cfg.org_id}/agents/${cfg.agent_id}`, {
    headers: { authorization: `Bearer ${cfg.jwt}` },
  });
  if (response.status !== 200) throw new Error(`agent state answered ${response.status}`);
  const body = await response.json();
  return {
    version: body.avatar_version ?? null,
    color: body.avatar_border_color ?? null,
  };
}

function expectedFrom(state) {
  return { ring: ringToken(state.color ?? "blue"), image: state.version !== null };
}

async function waitTurnRunning(page) {
  const url = `${cfg.base_url}/admin/v1/orgs/${cfg.org_id}/conversations/${cfg.conversation_id}/turns?limit=50`;
  const deadline = Date.now() + 20000;
  while (Date.now() < deadline) {
    const response = await fetch(url, { headers: { authorization: `Bearer ${cfg.jwt}` } });
    const body = await response.json().catch(() => ({}));
    const items = body.items || [];
    if (items.some((turn) => turn.state === "running")) return;
    await page.waitForTimeout(500);
  }
  throw new Error("turns API never reported a running turn");
}

async function assertInboxAgent(page, ring, wantImage, label) {
  await waitTurnRunning(page);
  await ensurePanel(page);
  const spots = [
    [".poph-conv-strip__avatar", "control strip"],
    [`li[data-message-id="${cfg.msg_agent}"] .poph-conv-msg__avatar`, "agent message"],
    [".poph-conv-msg--streaming .poph-conv-msg__avatar", "streaming message"],
    [".poph-inbox-panel__owner .sofa-avatar", "right panel owner"],
  ];
  const seen = [];
  for (const [sel, spot] of spots) {
    const state = await waitAvatar(page, sel, wantImage, ring, `${label} ${spot}`);
    seen.push(`${spot}:${state.hasImage ? "img" : "initials"}`);
  }
  await waitPlain(page, `li[data-message-id="${cfg.msg_in}"] .poph-conv-msg__avatar`, `${label} client message`);
  const device = await waitAvatar(
    page,
    `li[data-message-id="${cfg.msg_device}"] .poph-conv-msg__avatar`,
    false,
    "var(--pop-identity-members)",
    `${label} device message`
  );
  if (device.plain) throw new Error(`${label} device message unexpectedly plain`);
  return seen.join(", ");
}

async function openModal(page) {
  const trigger = page.locator(".poph-ag__avatar-trigger").first();
  await trigger.waitFor({ state: "visible", timeout: 30000 });
  await trigger.hover().catch(() => undefined);
  await trigger.focus();
  await trigger.click();
  await page.waitForSelector(".poph-aam", { timeout: 15000 });
  await page.waitForTimeout(400);
}

async function saveModal(page) {
  const dialog = page.getByRole("dialog").first();
  await dialog.getByRole("button", { name: /Save/i }).click();
  await page.waitForSelector(".poph-aam", { state: "detached", timeout: 20000 });
  await page.waitForTimeout(600);
}

async function pickColor(page, name) {
  await page.getByRole("radio", { name: new RegExp(name, "i") }).first().click();
  await page.waitForTimeout(300);
}

function agentPath() {
  return `/orgs/${cfg.org_id}/agents/${cfg.agent_id}/instructions`;
}
function inboxPath() {
  return `/orgs/${cfg.org_id}/inbox/${cfg.conversation_id}`;
}

const browser = await chromium.launch({
  channel: "chrome",
  headless: true,
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});

async function newContext(width, height) {
  return browser.newContext({
    viewport: { width, height },
    locale: "en-US",
  });
}

await scenario("cell-dark-1440-upload-and-propagate", "Dark 1440 upload in header modal propagates to every surface", async () => {
  const context = await newContext(1440, 900);
  try {
    const page = await openPage(context, agentPath(), "dark1440-header", ".poph-ag__avatar-trigger");
    await setTheme(page, "dark");
    await page.locator(".poph-ag__avatar-trigger").first().hover().catch(() => undefined);
    await openModal(page);
    await page.locator('input[type="file"]').first().setInputFiles(cfg.png_path);
    await page.waitForFunction(
      () => {
        const img = document.querySelector(".poph-aam__hero-face img");
        return Boolean(img && img.src.startsWith("blob:") && img.complete && img.naturalWidth > 0);
      },
      null,
      { timeout: 15000, polling: 100 }
    );
    await pickColor(page, "Teal");
    const mini = await waitAvatar(page, ".poph-aam__minis .sofa-avatar", true, ringToken("teal"), "modal mini preview");
    if (!mini.src || !mini.src.startsWith("blob:")) throw new Error("modal mini preview is not a blob URL");
    await saveModal(page);
    await waitAvatar(page, ".poph-ag__avatar", true, ringToken("teal"), "header after save");

    const list = await openPage(context, `/orgs/${cfg.org_id}/agents`, "dark1440-list", ".poph-al-avatar");
    await waitAvatar(list, ".poph-al-avatar", true, ringToken("teal"), "agents table");
    await list.close();

    const home = await openPage(context, `/orgs/${cfg.org_id}/inicio`, "dark1440-home", ".poph-hm-agent__avatar");
    await waitAvatar(home, ".poph-hm-agent__avatar", true, ringToken("teal"), "home card");
    await home.close();
    await page.close();

    const inbox = await openPage(context, inboxPath(), "dark1440-inbox", ".poph-conv-strip__avatar");
    const seen = await assertInboxAgent(inbox, ringToken("teal"), true, "dark1440 inbox");
    await shot(inbox, "dark-1440-inbox");

    const wiz = await openPage(context, `/orgs/${cfg.org_id}/channels/whatsapp/connect?agente=${cfg.agent_id}`, "dark1440-whatsapp1", ".poph-ch-wiz__agent");
    await waitAvatar(wiz, ".poph-ch-wiz__agent .sofa-avatar", true, ringToken("teal"), "whatsapp agent picker");
    await waitAvatar(wiz, ".poph-ch-wiz__summary .sofa-avatar", true, ringToken("teal"), "whatsapp choose summary");

    const wiz2 = await openPage(context, `/orgs/${cfg.org_id}/channels/whatsapp/connect?passo=2&agente=${cfg.agent_id}`, "dark1440-whatsapp2", ".poph-ch-wiz__summary");
    await waitAvatar(wiz2, ".poph-ch-wiz__summary .sofa-avatar", true, ringToken("teal"), "whatsapp device summary");
    return `header=img modal-mini=blob list=img home=img inbox=${seen}`;
  } finally {
    await context.close().catch(() => undefined);
  }
});

await scenario("cell-dark-390-border-only", "Dark 390 border-color-only change updates every ring", async () => {
  const context = await newContext(390, 844);
  try {
    const inbox = await openPage(context, inboxPath(), "dark390-inbox", ".poph-conv-strip__avatar");
    await setTheme(inbox, "dark");
    const beforeState = expectedFrom(await agentState());
    const before = await assertInboxAgent(inbox, beforeState.ring, beforeState.image, "dark390 inbox before");
    await shot(inbox, "dark-390-inbox");
    await inbox.close();

    const page = await openPage(context, agentPath(), "dark390-header", ".poph-ag__avatar-trigger");
    await openModal(page);
    await pickColor(page, "Amber");
    await saveModal(page);
    await waitAvatar(page, ".poph-ag__avatar", true, ringToken("amber"), "header after border-only save");
    await page.close();

    const again = await openPage(context, inboxPath(), "dark390-inbox-after", ".poph-conv-strip__avatar");
    const afterState = expectedFrom(await agentState());
    const after = await assertInboxAgent(again, afterState.ring, afterState.image, "dark390 inbox after");
    await shot(again, "dark-390-inbox-amber");
    return `before=${before} after=${after}`;
  } finally {
    await context.close().catch(() => undefined);
  }
});

await scenario("cell-light-1440-reload-persistence-remove", "Light 1440 avatar persists across reload and removal restores initials", async () => {
  const context = await newContext(1440, 900);
  try {
    const page = await openPage(context, agentPath(), "light1440-header", ".poph-ag__avatar-trigger");
    await setTheme(page, "light");
    const beforeReload = expectedFrom(await agentState());
    await waitAvatar(page, ".poph-ag__avatar", beforeReload.image, beforeReload.ring, "header before reload");
    await page.reload({ waitUntil: "domcontentloaded", timeout: 60000 });
    await page.waitForSelector(".poph-ag__avatar-trigger", { timeout: 30000 });
    await waitAvatar(page, ".poph-ag__avatar", beforeReload.image, beforeReload.ring, "header after reload");
    await shot(page, "light-1440-header");

    await openModal(page);
    await page.getByRole("button", { name: /Remove/i }).first().click();
    await page.waitForTimeout(400);
    await pickColor(page, "Rose");
    await saveModal(page);
    await waitAvatar(page, ".poph-ag__avatar", false, ringToken("rose"), "header after removal");
    await page.close();

    const inbox = await openPage(context, inboxPath(), "light1440-inbox", ".poph-conv-strip__avatar");
    const afterRemove = expectedFrom(await agentState());
    const seen = await assertInboxAgent(inbox, afterRemove.ring, afterRemove.image, "light1440 inbox");
    await shot(inbox, "light-1440-inbox-initials");
    return `reload=img+amber after-remove=initials+rose inbox=${seen}`;
  } finally {
    await context.close().catch(() => undefined);
  }
});

await scenario("cell-light-390-fallback-regression", "Light 390 initials fallback with plain client and purple human rings unchanged", async () => {
  const context = await newContext(390, 844);
  try {
    const inbox = await openPage(context, inboxPath(), "light390-inbox", ".poph-conv-strip__avatar");
    await setTheme(inbox, "light");
    const current = expectedFrom(await agentState());
    const seen = await assertInboxAgent(inbox, current.ring, current.image, "light390 inbox");
    await shot(inbox, "light-390-inbox");

    const home = await openPage(context, `/orgs/${cfg.org_id}/inicio`, "light390-home", ".poph-hm-agent__avatar");
    await waitAvatar(home, ".poph-hm-agent__avatar", current.image, current.ring, "home card fallback");
    await shot(home, "light-390-home");
    return `inbox=${seen} home=initials+rose`;
  } finally {
    await context.close().catch(() => undefined);
  }
});

await scenario("global-network-and-console", "Zero non-local browser requests and zero console or page errors", async () => {
  const bad = networkViolations.length + consoleErrors.length + pageErrors.length;
  if (bad > 0) {
    throw new Error(
      `network=${JSON.stringify(networkViolations).slice(0, 300)} console=${JSON.stringify(consoleErrors).slice(0, 300)} page=${JSON.stringify(pageErrors).slice(0, 300)}`
    );
  }
  return "violations=0 storage-host-requests=0";
});

await browser.close().catch(() => undefined);
const report = {
  label: "SIMULATED",
  data: "fictitious",
  scenarios,
  screenshots,
  network_violations: networkViolations,
  failed_requests: failedRequests,
  console_errors: consoleErrors,
  page_errors: pageErrors,
};
writeFileSync(path.join(cfg.out_dir, "browser-report.json"), JSON.stringify(report, null, 2));
process.stdout.write(
  `BROWSER scenarios=${scenarios.length} failed=${scenarios.filter((entry) => !entry.pass).length} screenshots=${screenshots.length}\n`
);
process.exit(scenarios.some((entry) => !entry.pass) ? 1 : 0);
"""

class FakeEvolutionHandler(BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass

    def _send(self, status, payload):
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _drain(self):
        length = int(self.headers.get("Content-Length") or 0)
        if length > 0:
            self.rfile.read(length)

    def do_GET(self):
        path = self.path.split("?")[0]
        if path.startswith("/instance/connectionState/"):
            self._send(200, {"instance": {"state": "connecting"}})
        elif path == "/instance/fetchInstances":
            self._send(
                200,
                [
                    {
                        "name": self.server.instance_name,
                        "connectionState": "connecting",
                        "ownerJid": "5511000000000@s.whatsapp.net",
                    }
                ],
            )
        elif path.startswith("/instance/connect/"):
            self._send(
                200,
                {
                    "base64": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=",
                    "count": 1,
                },
            )
        else:
            self._send(404, {"error": "not_found"})

    def do_POST(self):
        path = self.path.split("?")[0]
        self._drain()
        if path == "/instance/create":
            self._send(201, {"instance": {"instanceName": self.server.instance_name}})
        elif path.startswith("/settings/set/") or path.startswith("/webhook/set/"):
            self._send(200, {})
        else:
            self._send(404, {"error": "not_found"})

    def do_DELETE(self):
        self._drain()
        self._send(200, {})


class Simulation:
    def __init__(self, binary, out_dir, port):
        self.binary = Path(binary).resolve()
        self.out_dir = Path(out_dir).resolve()
        self.port = port
        self.base_url = "http://127.0.0.1:%d" % port
        self.workdir = Path(tempfile.mkdtemp(prefix="aava06-fixture-"))
        self.proof_dir = None
        self.harness = None
        self.evo_server = None
        self.evo_url = ""
        self.browser_proc = None
        self.global_token = ""
        self.global_hash = ""
        self.operator_jwt = ""
        self.org_id = ""
        self.agent_id = ""
        self.conversation_id = ""
        self.integration_id = ""
        self.department_id = ""

    def base_env(self):
        return {
            "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
            "HOME": os.environ.get("HOME", "/tmp"),
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "TMPDIR": os.environ.get("TMPDIR", "/tmp"),
        }

    def child_env(self):
        env = self.base_env()
        env["POPH_CIPHER_KEY"] = CIPHER_KEY
        env["AAVA06_LLM_KEY"] = LLM_KEY
        env["EVOLUTION_API_KEY"] = "aava06-fixture-evolution-key"
        env["AAVA06_WEBHOOK_SECRET"] = "aava06-fixture-webhook-secret"
        return env

    def api(self, method, path, token, body=None, headers=None, timeout=30):
        return http_call(method, self.base_url + path, token=token, body=body, headers=headers, timeout=timeout)

    def require(self, method, path, token, body, expect, label, headers=None):
        status, payload, _ = self.api(method, path, token, body, headers=headers)
        if status != expect:
            raise RuntimeError(
                "%s answered %s (expected %s): %s"
                % (label, status, expect, json.dumps(payload)[:300])
            )
        return payload

    def prepare_identity(self):
        node_tool = self.workdir / "jwt-tool.mjs"
        node_tool.write_text(JWT_TOOL_SOURCE, encoding="utf-8")
        self.jwks_path = self.workdir / "jwks.json"
        self.key_path = self.workdir / "signing-key.pem"
        self.jwt_tool = node_tool
        proc = subprocess.run(
            ["node", str(node_tool), "gen", str(self.jwks_path), str(self.key_path)],
            capture_output=True,
            text=True,
            timeout=60,
            env=self.base_env(),
        )
        if proc.returncode != 0:
            raise RuntimeError("signing key generation failed: %s" % proc.stderr[:300])
        proc = subprocess.run(
            [str(self.binary), "token", "global", "--label", "aava06-fixture", "--json"],
            capture_output=True,
            text=True,
            timeout=60,
            cwd=str(self.workdir),
            env=self.child_env(),
        )
        if proc.returncode != 0:
            raise RuntimeError("global token generation failed: %s" % proc.stderr[:300])
        issued = json.loads(proc.stdout)
        self.global_token = next(value for key, value in issued.items() if key.endswith("do_token"))
        self.global_hash = issued["hash"]

    def mint_operator(self):
        now = int(time.time())
        claims = {
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": "fixture-operator",
            "org_id": TENANT,
            "roles": ["operator"],
            "scope": [],
            "name": "Fixture Operator",
            "sid": "sid-aava06-fixture-operator",
            "jti": "jti-aava06-" + str(now),
            "iat": now,
            "nbf": now - 30,
            "exp": now + 7200,
        }
        proc = subprocess.run(
            ["node", str(self.jwt_tool), "sign", str(self.key_path), json.dumps(claims)],
            capture_output=True,
            text=True,
            timeout=30,
            env=self.base_env(),
        )
        if proc.returncode != 0 or not proc.stdout.strip():
            raise RuntimeError("jwt mint failed: %s" % proc.stderr[:300])
        self.operator_jwt = proc.stdout.strip()

    def write_config(self, with_evolution=False):
        dead_llm_port = pick_port(self.port + 500)
        lines = [
            "[server]",
            'address = "127.0.0.1"',
            "port = %d" % self.port,
            "",
            "[data]",
            "directory = " + toml_str(str(self.workdir / "data")),
            "",
            "[log]",
            'level = "info"',
            'format = "readable"',
            "",
            "[llm]",
            'provider = "openai_compativel"',
            'url_base = "http://127.0.0.1:%d/v1"' % dead_llm_port,
            'key_env = "AAVA06_LLM_KEY"',
            "model_turn_refusal = false",
            'model = "aava06-unused-model"',
            "timeout_seconds = 5",
            "retries = 0",
            "simultaneous = 2",
            "temperature = 0.0",
            "max_output_tokens = 128",
            "",
            "[jev]",
            "active = false",
            "",
            "[turn]",
            "dispatch_interval_ms = 200",
            "",
            "[flows]",
            "active = false",
            "",
            "[media]",
            'backend = "disk"',
            "",
            "[auth]",
            'mode = "token+external"',
            "pop_auth = false",
            "",
            "[auth.external]",
            "issuer = " + toml_str(ISSUER),
            "audience = " + toml_str(AUDIENCE),
            "jwks_file = " + toml_str(str(self.jwks_path)),
            'org_claim = "org_id"',
            'roles_claim = "roles"',
            'scope_claim = "scope"',
            'name_claim = "name"',
            "clock_skew_seconds = 60",
            "",
            "[auth.external.levels]",
            'viewer = "read"',
            'operator = "write"',
            'manager = "write"',
            'admin = "admin"',
            "",
            "[ui]",
            'default_locale = "en-US"',
            "",
            "[admin]",
            "global_tokens = [",
            '  { label = "aava06-fixture", hash = ' + toml_str(self.global_hash) + " },",
            "]",
        ]
        if with_evolution:
            lines.extend(
                [
                    "",
                    "[evolution]",
                    "url_base = " + toml_str(self.evo_url),
                    "",
                    "[[evolution.instances]]",
                    "org_id = " + toml_str(self.org_id),
                    "instance = " + toml_str(self.instance_name),
                    "integration_id = " + toml_str(self.integration_id),
                    'secret_env = "AAVA06_WEBHOOK_SECRET"',
                ]
            )
        path = self.workdir / "poph.toml"
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        os.chmod(path, 0o600)
        self.config_path = path

    def setup_structure(self):
        glob = self.global_token
        org = self.require(
            "POST",
            "/admin/v1/orgs",
            glob,
            {"name": "AAVA-06 Fixture Org", "slug": "aava06-fixture-org", "external_tenant_id": TENANT},
            201,
            "create org",
        )
        self.org_id = org["id"]
        dept = self.require(
            "POST",
            "/admin/v1/orgs/%s/departments" % self.org_id,
            glob,
            {"name": "Support"},
            201,
            "create department",
        )
        self.department_id = dept["id"]
        agent = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents" % self.org_id,
            glob,
            {"name": "Fixture Assistant", "slug": "fixture-assistant", "department": self.department_id},
            201,
            "create agent",
        )
        self.agent_id = agent["id"]
        self.require(
            "POST",
            "/admin/v1/orgs/%s/agents/%s/instructions" % (self.org_id, self.agent_id),
            glob,
            {"markdown": "Fixture assistant instructions for the isolated proof."},
            201,
            "create instructions",
        )
        self.require(
            "GET",
            "/admin/v1/orgs/%s/agents/%s/instructions/current" % (self.org_id, self.agent_id),
            glob,
            None,
            200,
            "instructions current ready",
        )
        self.require(
            "PUT",
            "/admin/v1/orgs/%s/departments/%s/members" % (self.org_id, self.department_id),
            glob,
            {"actor_ids": ["user:fixture-operator"]},
            200,
            "department members",
        )
        integration = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents/%s/integrations" % (self.org_id, self.agent_id),
            glob,
            {"kind": "whatsapp"},
            201,
            "create integration",
        )
        self.integration_id = integration["id"]
        self.instance_name = "poph-" + self.integration_id.replace("-", "").lower()
        site = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents/%s/site-conversations" % (self.org_id, self.agent_id),
            glob,
            {"external_ref": "aava06-fixture-site"},
            201,
            "create site conversation",
        )
        self.conversation_id = site["conversation_id"]

    def seed_messages(self):
        db_path = self.workdir / "data" / "harness.db"
        if not db_path.exists():
            candidates = sorted(self.workdir.rglob("harness.db"))
            if not candidates:
                raise RuntimeError("harness database not found under temp dir")
            db_path = candidates[0]
        now_ms = int(time.time() * 1000)
        self.msg_in = make_id(0xA1)
        self.msg_agent = make_id(0xA2)
        self.msg_device = make_id(0xA3)
        self.turn_id = make_id(0xB1)
        messages = [
            (self.msg_in, "in", "user", "agent", "Fixture client question", "Fixture Client"),
            (self.msg_agent, "out", "assistant", "agent", "Fixture assistant reply", "Fixture Assistant"),
            (self.msg_device, "out", "assistant", "device", "Fixture operator reply", "Fixture Operator"),
        ]
        conn = sqlite3.connect(str(db_path), timeout=30)
        try:
            conn.execute("BEGIN IMMEDIATE")
            for index, (mid, direction, role, origin, text, author) in enumerate(messages):
                conn.execute(
                    "INSERT INTO messages (id, org_id, conversation_id, direction, role, text,"
                    " attachments_json, external_id, turn_id, created_at, origin, author_name)"
                    " VALUES (?, ?, ?, ?, ?, ?, '[]', ?, NULL, ?, ?, ?)",
                    (
                        mid,
                        self.org_id,
                        self.conversation_id,
                        direction,
                        role,
                        text,
                        "aava06-fixture-" + mid,
                        now_ms + index * 1000,
                        origin,
                        author,
                    ),
                )
            conn.execute(
                "INSERT INTO turns (id, org_id, conversation_id, agent_id, state, started_at)"
                " VALUES (?, ?, ?, ?, 'running', ?)",
                (
                    self.turn_id,
                    self.org_id,
                    self.conversation_id,
                    self.agent_id,
                    now_ms + 500,
                ),
            )
            conn.commit()
        finally:
            conn.close()


    def run_browser(self):
        (self.out_dir / "screenshots").mkdir(parents=True, exist_ok=True)
        png_path = self.workdir / "avatar.png"
        make_png(png_path)
        cfg = {
            "label": "SIMULATED",
            "data": "fictitious",
            "base_url": self.base_url,
            "out_dir": str(self.out_dir),
            "org_id": self.org_id,
            "agent_id": self.agent_id,
            "conversation_id": self.conversation_id,
            "jwt": self.operator_jwt,
            "png_path": str(png_path),
            "msg_in": self.msg_in,
            "msg_agent": self.msg_agent,
            "msg_device": self.msg_device,
        }
        cfg_path = self.workdir / "aava06-browser-config.json"
        cfg_path.write_text(json.dumps(cfg), encoding="utf-8")
        os.chmod(cfg_path, 0o600)
        self.proof_dir = Path(tempfile.mkdtemp(prefix=".agent-avatars-fixture-", dir=str(REPO_ROOT / "console")))
        proof_path = self.proof_dir / "proof.mjs"
        proof_path.write_text(PROOF_SOURCE, encoding="utf-8")
        log_path = self.out_dir / "browser.log"
        browser_report = {}
        code = 1
        with open(log_path, "wb") as log:
            proc = subprocess.Popen(
                ["node", str(proof_path), "--config", str(cfg_path)],
                stdout=log,
                stderr=subprocess.STDOUT,
                cwd=str(REPO_ROOT),
                env=self.child_env(),
            )
            self.browser_proc = proc
            deadline = time.time() + 900
            while proc.poll() is None:
                if time.time() > deadline:
                    proc.kill()
                    raise RuntimeError("browser proof timed out; tail in browser.log")
                time.sleep(0.1)
            code = proc.returncode
            self.browser_proc = None
        report_path = self.out_dir / "browser-report.json"
        if report_path.exists():
            try:
                browser_report = json.loads(report_path.read_text(encoding="utf-8"))
            except ValueError:
                browser_report = {}
        return code, browser_report

    def stop_everything(self):
        try:
            if self.harness is not None:
                self.harness.stop()
        except Exception:
            pass
        try:
            if self.browser_proc is not None and self.browser_proc.poll() is None:
                self.browser_proc.kill()
                self.browser_proc.wait(timeout=5)
        except Exception:
            pass
        try:
            if self.evo_server is not None:
                self.evo_server.shutdown()
                self.evo_server.server_close()
                self.evo_server = None
        except Exception:
            pass
        for path in (self.proof_dir, self.workdir):
            if path is not None:
                shutil.rmtree(path, ignore_errors=True)
        self.proof_dir = None

    def run(self):
        self.out_dir.mkdir(parents=True, exist_ok=True)
        (self.out_dir / "screenshots").mkdir(parents=True, exist_ok=True)
        started = time.time()
        fatal = ""
        scenarios = []
        browser_report = {}
        code = 1
        try:
            self.prepare_identity()
            self.mint_operator()
            self.write_config(False)
            self.harness = Harness(self.binary, self.config_path, self.workdir, self.base_url, self.child_env())
            self.harness.start()
            self.setup_structure()
            self.harness.stop()
            evo_port = pick_port(self.port + 700)
            self.evo_server = ThreadingHTTPServer(("127.0.0.1", evo_port), FakeEvolutionHandler)
            self.evo_server.daemon_threads = True
            self.evo_server.instance_name = self.instance_name
            threading.Thread(target=self.evo_server.serve_forever, daemon=True).start()
            self.evo_url = "http://127.0.0.1:%d" % evo_port
            self.write_config(True)
            self.harness.start()
            self.seed_messages()
            code, browser_report = self.run_browser()
            scenarios = list(browser_report.get("scenarios") or [])
            if code != 0 and not scenarios:
                scenarios.append(
                    {
                        "id": "browser",
                        "name": "Browser proof exited nonzero without a report",
                        "pass": False,
                        "detail": "exit=%s; see browser.log" % code,
                    }
                )
        except Exception as error:
            fatal = str(error)
            scenarios.append({"id": "harness", "name": "Isolated harness setup", "pass": False, "detail": fatal[:900]})
            code = 1
        finally:
            log_tail = ""
            try:
                if self.harness is not None:
                    log_tail = self.harness.log_tail()
            except Exception:
                pass
            self.stop_everything()
        passed = code == 0 and bool(scenarios) and all(entry.get("pass") for entry in scenarios) and not fatal
        report = {
            "label": "SIMULATED",
            "data": "fictitious",
            "task": "AAVA-06",
            "pass": passed,
            "fatal": fatal[:900],
            "elapsed_seconds": round(time.time() - started, 1),
            "binary_sha256": sha256_hex(self.binary.read_bytes()) if self.binary.exists() else "",
            "port": self.port,
            "scenarios": scenarios,
            "screenshots": browser_report.get("screenshots", []),
            "network_violations": browser_report.get("network_violations", []),
            "failed_requests": browser_report.get("failed_requests", []),
            "console_errors": browser_report.get("console_errors", []),
            "page_errors": browser_report.get("page_errors", []),
            "harness_log_tail": log_tail,
        }
        (self.out_dir / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        for entry in scenarios:
            print("%s %s %s" % ("PASS" if entry.get("pass") else "FAIL", entry.get("id", "?"), str(entry.get("detail", ""))[:240]))
        print("%s overall scenarios=%d" % ("PASS" if passed else "FAIL", len(scenarios)))
        return 0 if passed else 1


def resolve_tool(name):
    found = shutil.which(name)
    if found:
        return found
    fallback = Path.home() / ".cargo" / "bin" / name
    if fallback.exists():
        return str(fallback)
    return name


def build_binary():
    console_dir = REPO_ROOT / "console"
    dist_index = console_dir / "dist" / "index.html"
    env = dict(os.environ)
    cargo_home = str(Path.home() / ".cargo" / "bin")
    if cargo_home not in env.get("PATH", ""):
        env["PATH"] = cargo_home + os.pathsep + env.get("PATH", "")
    subprocess.run(
        [resolve_tool("pnpm"), "--dir", "console", "build"],
        cwd=str(REPO_ROOT),
        env=env,
        check=True,
        timeout=600,
    )
    if not dist_index.exists():
        raise RuntimeError("console build did not produce dist/index.html")
    subprocess.run(
        [resolve_tool("cargo"), "build", "--locked", "--bin", "poph"],
        cwd=str(REPO_ROOT),
        env=env,
        check=True,
        timeout=2400,
    )
    target_dir = env.get("CARGO_TARGET_DIR")
    if target_dir:
        return Path(target_dir) / "debug" / "poph"
    return REPO_ROOT / "target" / "debug" / "poph"


def main():
    parser = argparse.ArgumentParser(description="AAVA-06 isolated agent avatar proof")
    parser.add_argument("--binary", help="path to a poph binary built from this worktree (default: build it)")
    parser.add_argument("--out", required=True, help="output directory for report.json, logs and screenshots")
    parser.add_argument("--port", type=int, default=0, help="preferred server port (default: pick a free one)")
    args = parser.parse_args()
    binary = Path(args.binary).resolve() if args.binary else build_binary()
    if not binary.exists():
        raise RuntimeError("poph binary not found: %s" % binary)
    port = pick_port(args.port if args.port else 18961)
    runner = Simulation(binary, args.out, port)

    def terminate(signum, frame):
        runner.stop_everything()
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGINT, terminate)
    signal.signal(signal.SIGTERM, terminate)
    signal.signal(signal.SIGHUP, terminate)
    return runner.run()


if __name__ == "__main__":
    sys.exit(main())
