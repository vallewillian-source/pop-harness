import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import {
    buildTauriConfig,
    collectResources,
    deriveVariant,
    desktopFileName,
    main,
    renderDesktopTemplate,
    tauriCategory,
    variantProfile,
} from "../tauri-config.mjs";

const scriptsDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(scriptsDir, "../../..");
const desktopTauriRoot = path.join(repoRoot, "desktop-tauri");
const variantPath = path.join(desktopTauriRoot, "variant.json");
const baseConfigPath = path.join(desktopTauriRoot, "app", "tauri.conf.json");
const popHarnessDir = path.join(repoRoot, "desktop", "products", "pop-harness");
const testFixedDir = path.join(repoRoot, "desktop", "products", "test-fixed");

function readJson(filePath) {
    return JSON.parse(readFileSync(filePath, "utf8"));
}

const variant = readJson(variantPath);
const baseConfig = readJson(baseConfigPath);

function fixtureProductDir() {
    const dir = mkdtempSync(path.join(tmpdir(), "tauri-config-fixture-"));
    mkdirSync(path.join(dir, "icons"), { recursive: true });
    writeFileSync(path.join(dir, "icons", "tray.png"), "tray-bytes");
    writeFileSync(
        path.join(dir, "product.json"),
        JSON.stringify({
            schema: 1,
            id: "acme-notes",
            productName: "Acme Notes",
            appId: "com.example.acmenotes",
            executableName: "acme-notes",
            description: "Notes client for testing",
            linuxCategory: "Office",
            server: { mode: "fixed", url: "http://127.0.0.1:9" },
        }),
    );
    return dir;
}

function fakeServerBinDir() {
    const dir = mkdtempSync(path.join(tmpdir(), "tauri-config-server-"));
    writeFileSync(path.join(dir, "poph"), "poph-bytes");
    writeFileSync(path.join(dir, "poph-extractor"), "extractor-bytes");
    return dir;
}

test("deriveVariant applies the suffixes to the pop-harness product", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    assert.deepEqual(deriveVariant(product, variant), {
        productName: "POP Harness (Tauri)",
        executableName: "pop-harness-tauri",
        identifier: "io.github.vallewillian-source.popharness.tauri",
        dataDirName: "pop-harness-tauri",
    });
    assert.equal(desktopFileName(product, variant), "pop-harness-tauri.desktop");
});

test("deriveVariant applies the suffixes to the test-fixed product", () => {
    const product = readJson(path.join(testFixedDir, "product.json"));
    assert.deepEqual(deriveVariant(product, variant), {
        productName: "Test Fixed (Tauri)",
        executableName: "test-fixed-tauri",
        identifier: "io.github.vallewillian-source.pop-harness-test-fixed.tauri",
        dataDirName: "test-fixed-tauri",
    });
});

test("deriveVariant applies the suffixes to a product with a non-POP name", () => {
    const dir = fixtureProductDir();
    const product = readJson(path.join(dir, "product.json"));
    assert.deepEqual(deriveVariant(product, variant), {
        productName: "Acme Notes (Tauri)",
        executableName: "acme-notes-tauri",
        identifier: "com.example.acmenotes.tauri",
        dataDirName: "acme-notes-tauri",
    });
});

test("tauriCategory maps freedesktop categories to the bundler enum", () => {
    assert.equal(tauriCategory({ linuxCategory: "Network" }), "Utility");
    assert.equal(tauriCategory({ linuxCategory: "Utility" }), "Utility");
    assert.equal(tauriCategory({ linuxCategory: "Office" }), "Productivity");
    assert.equal(tauriCategory({ linuxCategory: "Development" }), "DeveloperTool");
    assert.equal(tauriCategory({ linuxCategory: "SomethingElse" }), "Utility");
});

test("variantProfile replaces only the identity fields", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const derived = variantProfile(product, variant);
    assert.equal(derived.productName, "POP Harness (Tauri)");
    assert.equal(derived.executableName, "pop-harness-tauri");
    assert.equal(derived.appId, "io.github.vallewillian-source.popharness.tauri");
    assert.equal(derived.description, product.description);
    assert.equal(derived.linuxCategory, product.linuxCategory);
    assert.deepEqual(derived.server, product.server);
    assert.equal(product.productName, "POP Harness");
});

test("renderDesktopTemplate pins Icon and StartupWMClass to the executable name", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const text = renderDesktopTemplate({ product, variant });
    assert.match(text, /^Icon=pop-harness-tauri$/m);
    assert.match(text, /^StartupWMClass=pop-harness-tauri$/m);
    assert.match(text, /^Name=\{\{name\}\}$/m);
    assert.match(text, /^Exec=\{\{exec\}\}\{\{exec_arg\}\}$/m);
    assert.match(text, /^Categories=\{\{categories\}\}$/m);
});

test("buildTauriConfig overlays product, version, icons and resources", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const serverBin = fakeServerBinDir();
    const config = buildTauriConfig({
        base: baseConfig,
        product,
        variant,
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: ["/staging/icons/32x32.png", "/staging/icons/128x128.png"],
        resources: collectResources({ productDir: popHarnessDir, serverBin }),
        desktopTemplate: "/staging/pop-harness-tauri.desktop.template",
    });
    assert.equal(config.productName, "POP Harness (Tauri)");
    assert.equal(config.version, "0.3.0");
    assert.equal(config.identifier, "io.github.vallewillian-source.popharness.tauri");
    assert.equal(config.build.frontendDist, "/staging/renderer");
    assert.equal(config.mainBinaryName, "pop-harness-tauri");
    assert.equal(config.bundle.category, "Utility");
    assert.deepEqual(config.bundle.icon, ["/staging/icons/32x32.png", "/staging/icons/128x128.png"]);
    assert.equal(config.bundle.linux.appimage.bundleMediaFramework, true);
    assert.equal(
        config.bundle.linux.deb.desktopTemplate,
        "/staging/pop-harness-tauri.desktop.template",
    );
    const destinations = Object.values(config.bundle.resources);
    assert.ok(destinations.includes("product.json"));
    assert.ok(destinations.includes("server/poph"));
    assert.ok(destinations.includes("server/poph-extractor"));
    assert.ok(destinations.includes("tray.png"));
    assert.equal(baseConfig.productName, "POP Harness (Tauri)");
    assert.equal(baseConfig.mainBinaryName, "pop-harness-tauri");
});

test("buildTauriConfig omits server and tray resources when they are absent", () => {
    const product = readJson(path.join(testFixedDir, "product.json"));
    const config = buildTauriConfig({
        base: baseConfig,
        product,
        variant,
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: ["/staging/icons/128x128.png"],
        resources: collectResources({ productDir: testFixedDir, serverBin: null }),
        desktopTemplate: "/staging/test-fixed-tauri.desktop.template",
    });
    assert.equal(config.productName, "Test Fixed (Tauri)");
    assert.equal(config.mainBinaryName, "test-fixed-tauri");
    assert.equal(config.bundle.category, "Utility");
    const destinations = Object.values(config.bundle.resources);
    assert.deepEqual(destinations, ["product.json"]);
});

test("collectResources picks the tray icon only when the product ships one", () => {
    const withTray = collectResources({ productDir: popHarnessDir, serverBin: null });
    assert.equal(withTray[path.join(popHarnessDir, "icons", "tray.png")], "tray.png");
    const withFixtureTray = collectResources({ productDir: fixtureProductDir(), serverBin: null });
    assert.ok(Object.values(withFixtureTray).includes("tray.png"));
    const withoutTray = collectResources({ productDir: testFixedDir, serverBin: null });
    assert.ok(!Object.values(withoutTray).includes("tray.png"));
});

test("main writes the generated config and the desktop template", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "tauri-config-main-"));
    const serverBin = fakeServerBinDir();
    const output = path.join(dir, "tauri.conf.json");
    const templateOut = path.join(dir, "pop-harness-tauri.desktop.template");
    const result = main([
        "--product",
        popHarnessDir,
        "--variant",
        variantPath,
        "--base-config",
        baseConfigPath,
        "--version",
        "0.3.0",
        "--frontend-dist",
        "/staging/renderer",
        "--icon",
        "/staging/icons/32x32.png",
        "--icon",
        "/staging/icons/128x128.png",
        "--server-bin",
        serverBin,
        "--desktop-template-out",
        templateOut,
        "--output",
        output,
    ]);
    assert.equal(result, 0);
    const config = readJson(output);
    assert.equal(config.productName, "POP Harness (Tauri)");
    assert.equal(config.mainBinaryName, "pop-harness-tauri");
    assert.equal(config.bundle.linux.deb.desktopTemplate, templateOut);
    assert.ok(existsSync(templateOut));
    assert.match(readFileSync(templateOut, "utf8"), /^StartupWMClass=pop-harness-tauri$/m);
});

test("windows resources keep the exe suffix and macOS config carries signing and ATS", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const serverBin = fakeServerBinDir();
    writeFileSync(path.join(serverBin, "poph.exe"), "poph-bytes");
    writeFileSync(path.join(serverBin, "poph-extractor.exe"), "extractor-bytes");
    const resources = collectResources({ productDir: popHarnessDir, serverBin, platform: "win" });
    assert.equal(resources[path.join(serverBin, "poph.exe")], "server/poph.exe");
    assert.equal(resources[path.join(serverBin, "poph-extractor.exe")], "server/poph-extractor.exe");
    const config = buildTauriConfig({
        base: baseConfig,
        product,
        variant,
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: ["/staging/icons/32x32.png"],
        resources,
        desktopTemplate: null,
    });
    assert.equal(config.bundle.macOS.signingIdentity, "-");
    assert.equal(config.bundle.macOS.hardenedRuntime, false);
    assert.ok(existsSync(config.bundle.macOS.infoPlist));
});
