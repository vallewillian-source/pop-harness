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

export function deriveVariant(product, variant) {
    return {
        productName: `${product.productName}${variant.nameSuffix}`,
        executableName: `${product.executableName}${variant.executableSuffix}`,
        identifier: `${product.appId}${variant.identifierSuffix}`,
        dataDirName: `${product.executableName}${variant.dataDirSuffix}`,
    };
}

export function desktopFileName(product, variant) {
    return `${deriveVariant(product, variant).executableName}.desktop`;
}

export function variantProfile(product, variant) {
    const derived = deriveVariant(product, variant);
    return {
        ...product,
        productName: derived.productName,
        executableName: derived.executableName,
        appId: derived.identifier,
    };
}

export function renderDesktopTemplate({ product, variant }) {
    const derived = deriveVariant(product, variant);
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
    variant,
    version,
    frontendDist,
    icons,
    resources,
    desktopTemplate,
}) {
    const derived = deriveVariant(product, variant);
    const config = structuredClone(base);
    config.productName = derived.productName;
    config.version = version;
    config.identifier = derived.identifier;
    config.build = { ...config.build, frontendDist };
    config.mainBinaryName = derived.executableName;
    config.bundle = { ...config.bundle };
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
    const infoPlist = path.resolve(
        path.dirname(fileURLToPath(import.meta.url)),
        "..",
        "app",
        "Info.plist",
    );
    if (existsSync(infoPlist)) {
        config.bundle.macOS = {
            ...config.bundle.macOS,
            signingIdentity: "-",
            hardenedRuntime: false,
            infoPlist,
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

export function collectResources({ productDir, serverBin, platform }) {
    const resources = {};
    resources[path.join(productDir, "product.json")] = "product.json";
    const trayIcon = path.join(productDir, "icons", "tray.png");
    if (existsSync(trayIcon)) {
        resources[trayIcon] = "tray.png";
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
    const variantPath = path.resolve(requireValue(argv, "--variant"));
    const basePath = path.resolve(requireValue(argv, "--base-config"));
    const version = requireValue(argv, "--version");
    const frontendDistPath = path.resolve(requireValue(argv, "--frontend-dist"));
    const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "app");
    const frontendDist = path.relative(appDir, frontendDistPath).split(path.sep).join("/");
    const output = path.resolve(requireValue(argv, "--output"));
    const desktopTemplateOut = path.resolve(requireValue(argv, "--desktop-template-out"));
    const serverBinValue = optionalValue(argv, "--server-bin");
    const serverBin = serverBinValue ? path.resolve(serverBinValue) : null;
    const platform = optionalValue(argv, "--platform") ?? "linux";
    const icons = repeatedValues(argv, "--icon").map((value) => path.resolve(value));
    if (icons.length === 0) {
        throw new Error("at least one --icon value is required");
    }
    const product = readJson(path.join(productDir, "product.json"));
    const variant = readJson(variantPath);
    const base = readJson(basePath);
    const templateText = renderDesktopTemplate({ product, variant });
    writeFileSync(desktopTemplateOut, templateText, "utf8");
    const config = buildTauriConfig({
        base,
        product,
        variant,
        version,
        frontendDist,
        icons,
        resources: collectResources({ productDir, serverBin, platform }),
        desktopTemplate: desktopTemplateOut,
    });
    writeFileSync(output, `${JSON.stringify(config, null, 2)}\n`, "utf8");
    const derived = deriveVariant(product, variant);
    process.stdout.write(
        `tauri-config product=${derived.productName} executable=${derived.executableName} identifier=${derived.identifier} version=${version}\n`,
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
