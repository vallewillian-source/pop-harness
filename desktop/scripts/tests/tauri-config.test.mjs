import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

import {
    assertHostMatchesTarget,
    buildTauriConfig,
    bundleIconsForPlatform,
    bundleTargetsForPlatform,
    collectResources,
    defaultInfoPlistPath,
    deriveIdentity,
    desktopFileName,
    identityProfile,
    main,
    platformFromNodePlatform,
    platformFromUname,
    renderDesktopTemplate,
    tauriCategory,
    validateBundleIcons,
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
    writeFileSync(path.join(dir, "icons", "icon.png"), "icon-bytes");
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
    assert.ok(destinations.includes("icons/icon.png"));
    assert.ok(destinations.includes("icons/tray.png"));
    assert.deepEqual(config.bundle.targets, ["appimage"]);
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
    assert.deepEqual(destinations, ["product.json", "icons/icon.png"]);
});

test("collectResources picks the tray icon only when the product ships one", () => {
    const withTray = collectResources({ productDir: popHarnessDir, serverBin: null });
    assert.equal(withTray[path.join(popHarnessDir, "icons", "tray.png")], "icons/tray.png");
    assert.equal(withTray[path.join(popHarnessDir, "icons", "icon.png")], "icons/icon.png");
    const withFixtureTray = collectResources({ productDir: fixtureProductDir(), serverBin: null });
    assert.ok(Object.values(withFixtureTray).includes("icons/tray.png"));
    assert.ok(Object.values(withFixtureTray).includes("icons/icon.png"));
    const withoutTray = collectResources({ productDir: testFixedDir, serverBin: null });
    assert.ok(!Object.values(withoutTray).includes("icons/tray.png"));
    assert.ok(Object.values(withoutTray).includes("icons/icon.png"));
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
    assert.ok(Object.values(config.bundle.resources).includes("icons/icon.png"));
    assert.ok(existsSync(templateOut));
    assert.match(readFileSync(templateOut, "utf8"), /^StartupWMClass=pop-harness$/m);
});

test("host platform detection maps uname and node platform values", () => {
    assert.equal(platformFromUname("Linux"), "linux");
    assert.equal(platformFromUname("Darwin"), "mac");
    assert.equal(platformFromUname("MINGW64_NT-10.0"), "win");
    assert.equal(platformFromUname("MSYS_NT-10.0"), "win");
    assert.equal(platformFromUname("Windows_NT"), "win");
    assert.throws(() => platformFromUname("FreeBSD"), /unsupported host platform/);
    assert.equal(platformFromNodePlatform("linux"), "linux");
    assert.equal(platformFromNodePlatform("darwin"), "mac");
    assert.equal(platformFromNodePlatform("win32"), "win");
    assert.throws(() => platformFromNodePlatform("freebsd"), /unsupported host platform/);
});

test("cross-build targets are refused", () => {
    assert.equal(assertHostMatchesTarget("linux", "linux"), "linux");
    assert.equal(assertHostMatchesTarget("mac", null), "mac");
    assert.throws(() => assertHostMatchesTarget("linux", "mac"), /refusing to cross-build/);
    assert.throws(() => assertHostMatchesTarget("win", "linux"), /refusing to cross-build/);
    assert.throws(() => assertHostMatchesTarget("linux", "plan9"), /unknown platform/);
});

test("bundle targets follow the host platform", () => {
    assert.deepEqual(bundleTargetsForPlatform("linux"), ["appimage"]);
    assert.deepEqual(bundleTargetsForPlatform("mac"), ["app", "dmg"]);
    assert.deepEqual(bundleTargetsForPlatform("win"), ["nsis"]);
    assert.throws(() => bundleTargetsForPlatform("plan9"), /unknown platform/);
});

test("bundle icons follow the host platform", () => {
    assert.deepEqual(
        bundleIconsForPlatform({ platform: "mac", productDir: popHarnessDir }),
        [path.join(popHarnessDir, "icons", "icon.icns")],
    );
    assert.deepEqual(
        bundleIconsForPlatform({ platform: "win", productDir: popHarnessDir }),
        [path.join(popHarnessDir, "icons", "icon.ico")],
    );
    assert.deepEqual(
        bundleIconsForPlatform({
            platform: "linux",
            productDir: popHarnessDir,
            generatedIcons: ["/staging/icons/512x512.png"],
        }),
        ["/staging/icons/512x512.png"],
    );
    assert.throws(
        () => bundleIconsForPlatform({ platform: "mac", productDir: fixtureProductDir() }),
        /icon\.icns/,
    );
    assert.throws(
        () => bundleIconsForPlatform({ platform: "win", productDir: fixtureProductDir() }),
        /icon\.ico/,
    );
    assert.throws(() => validateBundleIcons("mac", ["/staging/icons/512x512.png"]), /requires the profile \.icns/);
    assert.throws(() => validateBundleIcons("win", ["/staging/icons/512x512.png"]), /requires the profile \.ico/);
    assert.throws(() => validateBundleIcons("linux", ["/staging/icons/icon.ico"]), /requires generated PNG/);
});

test("macOS config carries ad-hoc signing and narrow ATS keys", () => {
    const product = readJson(path.join(popHarnessDir, "product.json"));
    const config = buildTauriConfig({
        base: baseConfig,
        product,
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: bundleIconsForPlatform({ platform: "mac", productDir: popHarnessDir }),
        resources: collectResources({ productDir: popHarnessDir, serverBin: null, platform: "mac" }),
        desktopTemplate: null,
        platform: "mac",
    });
    assert.deepEqual(config.bundle.targets, ["app", "dmg"]);
    assert.equal(config.bundle.macOS.signingIdentity, "-");
    assert.equal(config.bundle.macOS.hardenedRuntime, false);
    assert.equal(config.bundle.macOS.infoPlist, defaultInfoPlistPath());
    const plist = readFileSync(config.bundle.macOS.infoPlist, "utf8");
    assert.match(plist, /<key>NSAllowsArbitraryLoadsInWebContent<\/key>/);
    assert.match(plist, /<key>NSAllowsLocalNetworking<\/key>/);
    assert.ok(!plist.includes("<key>NSAllowsArbitraryLoads</key>"));
});

test("Windows config is per-user NSIS with the WebView2 bootstrapper", () => {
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
        version: "0.3.0",
        frontendDist: "/staging/renderer",
        icons: bundleIconsForPlatform({ platform: "win", productDir: popHarnessDir }),
        resources,
        desktopTemplate: null,
        platform: "win",
    });
    assert.deepEqual(config.bundle.targets, ["nsis"]);
    assert.equal(config.bundle.windows.nsis.installMode, "currentUser");
    assert.deepEqual(config.bundle.windows.webviewInstallMode, { type: "downloadBootstrapper" });
});

test("base config carries the per-system packaging defaults", () => {
    assert.equal(baseConfig.bundle.macOS.signingIdentity, "-");
    assert.equal(baseConfig.bundle.windows.nsis.installMode, "currentUser");
    assert.deepEqual(baseConfig.bundle.windows.webviewInstallMode, { type: "downloadBootstrapper" });
    assert.ok(existsSync(defaultInfoPlistPath()));
    assert.ok(existsSync(path.join(desktopRoot, "app", "icons", "icon.icns")));
    assert.ok(existsSync(path.join(desktopRoot, "app", "icons", "icon.ico")));
});

test("main refuses a cross-build target", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "tauri-config-cross-"));
    assert.throws(
        () =>
            main([
                "--product",
                popHarnessDir,
                "--base-config",
                baseConfigPath,
                "--version",
                "0.3.0",
                "--frontend-dist",
                "/staging/renderer",
                "--icon",
                "/staging/icons/512x512.png",
                "--desktop-template-out",
                path.join(dir, "pop-harness.desktop.template"),
                "--output",
                path.join(dir, "tauri.conf.json"),
                "--platform",
                "linux",
                "--target",
                "mac",
            ]),
        /refusing to cross-build/,
    );
});

test("main writes a Windows config for a Windows platform", () => {
    const dir = mkdtempSync(path.join(tmpdir(), "tauri-config-win-"));
    const serverBin = fakeServerBinDir();
    writeFileSync(path.join(serverBin, "poph.exe"), "poph-bytes");
    writeFileSync(path.join(serverBin, "poph-extractor.exe"), "extractor-bytes");
    const output = path.join(dir, "tauri.conf.json");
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
        path.join(popHarnessDir, "icons", "icon.ico"),
        "--server-bin",
        serverBin,
        "--desktop-template-out",
        path.join(dir, "pop-harness.desktop.template"),
        "--output",
        output,
        "--platform",
        "win",
    ]);
    assert.equal(result, 0);
    const config = readJson(output);
    assert.deepEqual(config.bundle.targets, ["nsis"]);
    assert.equal(config.bundle.windows.nsis.installMode, "currentUser");
    assert.ok(Object.values(config.bundle.resources).includes("server/poph.exe"));
    assert.ok(Object.values(config.bundle.resources).includes("icons/icon.png"));
});
