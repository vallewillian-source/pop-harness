import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import {
    buildTauriConfig,
    collectResources,
    deriveIdentity,
    desktopFileName,
    identityProfile,
    main,
    renderDesktopTemplate,
    tauriCategory,
} from "../tauri-config.mjs";

const scriptsDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(scriptsDir, "../../..");
const desktopRoot = path.join(repoRoot, "desktop");
const baseConfigPath = path.join(desktopRoot, "app", "tauri.conf.json");
const popHarnessDir = path.join(repoRoot, "desktop", "products", "pop-harness");
const testFixedDir = path.join(repoRoot, "desktop", "products", "test-fixed");

function readJson(filePath) {
    return JSON.parse(readFileSync(filePath, "utf8"));
}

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

test("deriveIdentity reads the pop-harness product directly", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    assert.deepEqual(deriveIdentity(product), {
        productName: "POP Harness",
        executableName: "pop-harness",
        identifier: "io.github.vallewillian-source.popharness",
        dataDirName: "io.github.vallewillian-source.popharness",
    });
    assert.equal(desktopFileName(product), "pop-harness.desktop");
});

test("deriveIdentity reads the test-fixed product directly", () => {
    const product = readJson(path.join(testFixedDir, "product.json"));
    assert.deepEqual(deriveIdentity(product), {
        productName: "Test Fixed",
        executableName: "test-fixed",
        identifier: "io.github.vallewillian-source.pop-harness-test-fixed",
        dataDirName: "io.github.vallewillian-source.pop-harness-test-fixed",
    });
});

test("deriveIdentity reads a product with a non-POP name directly", () => {
    const dir = fixtureProductDir();
    const product = readJson(path.join(dir, "product.json"));
    assert.deepEqual(deriveIdentity(product), {
        productName: "Acme Notes",
        executableName: "acme-notes",
        identifier: "com.example.acmenotes",
        dataDirName: "com.example.acmenotes",
    });
});

test("tauriCategory maps freedesktop categories to the bundler enum", () => {
    assert.equal(tauriCategory({ linuxCategory: "Network" }), "Utility");
    assert.equal(tauriCategory({ linuxCategory: "Utility" }), "Utility");
    assert.equal(tauriCategory({ linuxCategory: "Office" }), "Productivity");
    assert.equal(tauriCategory({ linuxCategory: "Development" }), "DeveloperTool");
    assert.equal(tauriCategory({ linuxCategory: "SomethingElse" }), "Utility");
});

test("identityProfile keeps only the product identity fields", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const derived = identityProfile(product);
    assert.equal(derived.productName, "POP Harness");
    assert.equal(derived.executableName, "pop-harness");
    assert.equal(derived.appId, "io.github.vallewillian-source.popharness");
    assert.equal(derived.description, product.description);
    assert.equal(derived.linuxCategory, product.linuxCategory);
    assert.deepEqual(derived.server, product.server);
    assert.equal(product.productName, "POP Harness");
});

test("renderDesktopTemplate pins Icon and StartupWMClass to the executable name", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const text = renderDesktopTemplate({ product });
    assert.match(text, /^Icon=pop-harness$/m);
    assert.match(text, /^StartupWMClass=pop-harness$/m);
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
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: ["/staging/icons/32x32.png", "/staging/icons/128x128.png"],
        resources: collectResources({ productDir: popHarnessDir, serverBin }),
        desktopTemplate: "/staging/pop-harness.desktop.template",
    });
    assert.equal(config.productName, "POP Harness");
    assert.equal(config.version, "0.3.0");
    assert.equal(config.identifier, "io.github.vallewillian-source.popharness");
    assert.equal(config.build.frontendDist, "/staging/renderer");
    assert.equal(config.mainBinaryName, "pop-harness");
    assert.equal(config.bundle.category, "Utility");
    assert.deepEqual(config.bundle.icon, ["/staging/icons/32x32.png", "/staging/icons/128x128.png"]);
    assert.equal(config.bundle.linux.appimage.bundleMediaFramework, true);
    assert.equal(
        config.bundle.linux.deb.desktopTemplate,
        "/staging/pop-harness.desktop.template",
    );
    const destinations = Object.values(config.bundle.resources);
    assert.ok(destinations.includes("product.json"));
    assert.ok(destinations.includes("server/poph"));
    assert.ok(destinations.includes("server/poph-extractor"));
    assert.ok(destinations.includes("tray.png"));
    assert.equal(baseConfig.productName, "POP Harness");
    assert.equal(baseConfig.mainBinaryName, "pop-harness");
});

test("buildTauriConfig omits server and tray resources when they are absent", () => {
    const product = readJson(path.join(testFixedDir, "product.json"));
    const config = buildTauriConfig({
        base: baseConfig,
        product,
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: ["/staging/icons/128x128.png"],
        resources: collectResources({ productDir: testFixedDir, serverBin: null }),
        desktopTemplate: "/staging/test-fixed.desktop.template",
    });
    assert.equal(config.productName, "Test Fixed");
    assert.equal(config.mainBinaryName, "test-fixed");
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
    const templateOut = path.join(dir, "pop-harness.desktop.template");
    const result = main([
        "--product",
        popHarnessDir,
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
    assert.equal(config.productName, "POP Harness");
    assert.equal(config.mainBinaryName, "pop-harness");
    assert.equal(config.bundle.linux.deb.desktopTemplate, templateOut);
    assert.ok(existsSync(templateOut));
    assert.match(readFileSync(templateOut, "utf8"), /^StartupWMClass=pop-harness$/m);
});
