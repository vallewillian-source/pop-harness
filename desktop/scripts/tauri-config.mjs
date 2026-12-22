#!/usr/bin/env node
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

export const CATEGORY_MAP = {
    Network: "Utility",
    Utility: "Utility",
    Office: "Productivity",
    Development: "DeveloperTool",
    Education: "Education",
    Game: "Game",
    Graphics: "GraphicsAndDesign",
    AudioVideo: "Entertainment",
    Science: "Reference",
    Settings: "Utility",
    System: "Utility",
};

export function tauriCategory(product) {
    return CATEGORY_MAP[product.linuxCategory] ?? "Utility";
}

export function deriveIdentity(product) {
    return {
        productName: product.productName,
        executableName: product.executableName,
        identifier: product.appId,
        dataDirName: product.appId,
    };
}

export function desktopFileName(product) {
    return `${deriveIdentity(product).executableName}.desktop`;
}

export const HOST_PLATFORMS = ["linux", "mac", "win"];

export function platformFromUname(uname) {
    const value = String(uname ?? "");
    if (value.startsWith("Linux")) {
        return "linux";
    }
    if (value.startsWith("Darwin")) {
        return "mac";
    }
    if (/^(MINGW|MSYS|CYGWIN)/.test(value) || value === "Windows_NT") {
        return "win";
    }
    throw new Error(`unsupported host platform: ${value || "unknown"}`);
}

export function platformFromNodePlatform(nodePlatform) {
    if (nodePlatform === "linux") {
        return "linux";
    }
    if (nodePlatform === "darwin") {
        return "mac";
    }
    if (nodePlatform === "win32") {
        return "win";
    }
    throw new Error(`unsupported host platform: ${nodePlatform}`);
}

export function assertKnownPlatform(platform) {
    if (!HOST_PLATFORMS.includes(platform)) {
        throw new Error(`unknown platform: ${platform}`);
    }
    return platform;
}

export function assertHostMatchesTarget(hostPlatform, targetPlatform) {
    assertKnownPlatform(hostPlatform);
    if (targetPlatform === null || targetPlatform === undefined) {
        return hostPlatform;
    }
    assertKnownPlatform(targetPlatform);
    if (targetPlatform !== hostPlatform) {
        throw new Error(
            `refusing to cross-build: target ${targetPlatform} is not the host platform ${hostPlatform}; build on a ${targetPlatform} host`,
        );
    }
    return hostPlatform;
}

export function bundleTargetsForPlatform(platform) {
    assertKnownPlatform(platform);
    if (platform === "linux") {
        return ["appimage"];
    }
    if (platform === "mac") {
        return ["app", "dmg"];
    }
    return ["nsis"];
}

export function validateBundleIcons(platform, icons) {
    assertKnownPlatform(platform);
    const values = [...icons];
    if (platform === "mac" && !values.some((value) => value.endsWith(".icns"))) {
        throw new Error("macOS bundle requires the profile .icns icon");
    }
    if (platform === "win" && !values.some((value) => value.endsWith(".ico"))) {
        throw new Error("Windows bundle requires the profile .ico icon");
    }
    if (platform === "linux" && !values.some((value) => value.endsWith(".png"))) {
        throw new Error("Linux bundle requires generated PNG icons");
    }
    return values;
}

export function bundleIconsForPlatform({ platform, productDir, generatedIcons = [] }) {
    assertKnownPlatform(platform);
    if (platform === "mac") {
        const icns = path.join(productDir, "icons", "icon.icns");
        if (!existsSync(icns)) {
            throw new Error(`macOS bundle icon not found: ${icns}`);
        }
        return [icns];
    }
    if (platform === "win") {
        const ico = path.join(productDir, "icons", "icon.ico");
        if (!existsSync(ico)) {
            throw new Error(`Windows bundle icon not found: ${ico}`);
        }
        return [ico];
    }
    return validateBundleIcons(platform, [...generatedIcons]);
}

export function defaultInfoPlistPath() {
    return path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "app", "Info.plist");
}

export function identityProfile(product) {
    const derived = deriveIdentity(product);
    return {
        ...product,
        productName: derived.productName,
        executableName: derived.executableName,
        appId: derived.identifier,
    };
}

export function renderDesktopTemplate({ product }) {
    const derived = deriveIdentity(product);
    const lines = [
        "[Desktop Entry]",
        "Name={{name}}",
        "Exec={{exec}}{{exec_arg}}",
        `Icon=${derived.executableName}`,
        `StartupWMClass=${derived.executableName}`,
        "Terminal=false",
        "Type=Application",
        "Categories={{categories}}",
        `Comment=${product.description}`,
    ];
    return `${lines.join("\n")}\n`;
}

export function buildTauriConfig({
    base,
    product,
    version,
    frontendDist,
    icons,
    resources,
    desktopTemplate,
    platform = "linux",
    infoPlist,
}) {
    assertKnownPlatform(platform);
    validateBundleIcons(platform, icons);
    const derived = deriveIdentity(product);
    const config = structuredClone(base);
    config.productName = derived.productName;
    config.version = version;
    config.identifier = derived.identifier;
    config.build = { ...config.build, frontendDist };
    config.mainBinaryName = derived.executableName;
    config.bundle = { ...config.bundle };
    config.bundle.targets = bundleTargetsForPlatform(platform);
    config.bundle.category = tauriCategory(product);
    config.bundle.icon = [...icons];
    config.bundle.resources = { ...resources };
    config.bundle.linux = { ...config.bundle.linux };
    config.bundle.linux.appimage = {
        ...config.bundle.linux.appimage,
        bundleMediaFramework: true,
    };
    if (desktopTemplate) {
        config.bundle.linux.deb = {
            ...config.bundle.linux.deb,
            desktopTemplate,
        };
    }
    if (platform === "mac") {
        const resolvedInfoPlist = infoPlist ? path.resolve(infoPlist) : defaultInfoPlistPath();
        if (!existsSync(resolvedInfoPlist)) {
            throw new Error(`macOS Info.plist not found: ${resolvedInfoPlist}`);
        }
        config.bundle.macOS = {
            ...config.bundle.macOS,
            signingIdentity: "-",
            hardenedRuntime: false,
            infoPlist: resolvedInfoPlist,
        };
    }
    if (platform === "win") {
        config.bundle.windows = {
            ...config.bundle.windows,
            webviewInstallMode: { type: "downloadBootstrapper" },
            nsis: {
                ...config.bundle.windows?.nsis,
                installMode: "currentUser",
            },
        };
    }
    return config;
}

function requireValue(argv, flag) {
    const index = argv.indexOf(flag);
    if (index === -1 || index + 1 >= argv.length) {
        throw new Error(`${flag} requires a value`);
    }
    return argv[index + 1];
}

function optionalValue(argv, flag) {
    const index = argv.indexOf(flag);
    if (index === -1) {
        return null;
    }
    if (index + 1 >= argv.length) {
        throw new Error(`${flag} requires a value`);
    }
    return argv[index + 1];
}

function repeatedValues(argv, flag) {
    const values = [];
    for (let index = 0; index < argv.length; index += 1) {
        if (argv[index] === flag) {
            if (index + 1 >= argv.length) {
                throw new Error(`${flag} requires a value`);
            }
            values.push(argv[index + 1]);
        }
    }
    return values;
}

function readJson(filePath) {
    return JSON.parse(readFileSync(filePath, "utf8"));
}

export function collectResources({ productDir, serverBin, platform = "linux" }) {
    assertKnownPlatform(platform);
    const resources = {};
    resources[path.join(productDir, "product.json")] = "product.json";
    const productIcon = path.join(productDir, "icons", "icon.png");
    if (existsSync(productIcon)) {
        resources[productIcon] = "icons/icon.png";
    }
    const trayIcon = path.join(productDir, "icons", "tray.png");
    if (existsSync(trayIcon)) {
        resources[trayIcon] = "icons/tray.png";
    }
    if (serverBin) {
        const suffix = platform === "win" ? ".exe" : "";
        const pophName = `poph${suffix}`;
        const extractorName = `poph-extractor${suffix}`;
        resources[path.join(serverBin, pophName)] = `server/${pophName}`;
        resources[path.join(serverBin, extractorName)] = `server/${extractorName}`;
    }
    return resources;
}

export function main(argv) {
    const productDir = path.resolve(requireValue(argv, "--product"));
    const basePath = path.resolve(requireValue(argv, "--base-config"));
    const version = requireValue(argv, "--version");
    const frontendDistPath = path.resolve(requireValue(argv, "--frontend-dist"));
    const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "app");
    const desktopDir = path.dirname(appDir);
    const frontendDist =
        frontendDistPath === desktopDir || frontendDistPath.startsWith(`${desktopDir}${path.sep}`)
            ? path.relative(appDir, frontendDistPath).split(path.sep).join("/")
            : frontendDistPath;
    const output = path.resolve(requireValue(argv, "--output"));
    const desktopTemplateOut = path.resolve(requireValue(argv, "--desktop-template-out"));
    const serverBinValue = optionalValue(argv, "--server-bin");
    const serverBin = serverBinValue ? path.resolve(serverBinValue) : null;
    const hostPlatform = platformFromNodePlatform(process.platform);
    const platformValue = optionalValue(argv, "--platform");
    const platform = platformValue ? assertKnownPlatform(platformValue) : hostPlatform;
    const targetValue = optionalValue(argv, "--target");
    const target = targetValue ? assertKnownPlatform(targetValue) : null;
    assertHostMatchesTarget(platform, target);
    const icons = repeatedValues(argv, "--icon").map((value) => path.resolve(value));
    if (icons.length === 0) {
        throw new Error("at least one --icon value is required");
    }
    const product = readJson(path.join(productDir, "product.json"));
    const base = readJson(basePath);
    const templateText = renderDesktopTemplate({ product });
    writeFileSync(desktopTemplateOut, templateText, "utf8");
    const config = buildTauriConfig({
        base,
        product,
        version,
        frontendDist,
        icons,
        resources: collectResources({ productDir, serverBin, platform }),
        desktopTemplate: desktopTemplateOut,
        platform,
    });
    writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`, "utf8");
    const derived = deriveIdentity(product);
    process.stdout.write(
        `tauri-config product=${derived.productName} executable=${derived.executableName} identifier=${derived.identifier} version=${version} platform=${platform}\n`,
    );
    return 0;
}

const invokedPath = process.argv[1] === undefined ? null : path.resolve(process.argv[1]);
if (invokedPath !== null && invokedPath === fileURLToPath(import.meta.url)) {
    try {
        process.exitCode = main(process.argv.slice(2));
    } catch (error) {
        process.stderr.write(`error: ${error.message}\n`);
        process.exitCode = 1;
    }
}
