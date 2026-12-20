import { execFile } from "node:child_process";
import { closeSync, existsSync, openSync, readSync } from "node:fs";
import { chmod, readdir, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { promisify } from "node:util";
import { fileURLToPath } from "node:url";
import { loadProductProfile } from "./scripts/product-check.mjs";

const DESKTOP_DIR = path.dirname(fileURLToPath(import.meta.url));

export const ELECTRON_FUSES = Object.freeze({
    runAsNode: false,
    enableCookieEncryption: true,
    enableNodeOptionsEnvironmentVariable: false,
    enableNodeCliInspectArguments: false,
    enableEmbeddedAsarIntegrityValidation: true,
    onlyLoadAppFromAsar: true,
});

const MAC_TARGETS = [
    { target: "dmg", arch: ["x64", "arm64"] },
    { target: "zip", arch: ["x64", "arm64"] },
];

const WIN_TARGETS = [{ target: "nsis", arch: ["x64", "arm64"] }];

const LOCAL_LINUX_TARGETS = [
    { target: "AppImage", arch: ["x64"] },
    { target: "rpm", arch: ["x64"] },
    { target: "deb", arch: ["x64"] },
];

const LOCAL_MAC_TARGETS = [
    { target: "dmg", arch: ["arm64"] },
    { target: "zip", arch: ["arm64"] },
];

const LOCAL_WIN_TARGETS = [{ target: "nsis", arch: ["x64"] }];

const SERVER_BIN_NAMES = ["poph", "poph-extractor"];

export function isLocalServerProfile(profile) {
    return profile?.server?.mode === "prompt" && profile?.server?.local === true;
}

export function serverBinaryNames(platform) {
    if (platform === "win") {
        return SERVER_BIN_NAMES.map((name) => `${name}.exe`);
    }
    return [...SERVER_BIN_NAMES];
}

export function expectedBinaryFormat(platform) {
    if (platform === "linux") {
        return "elf-x86-64";
    }
    if (platform === "mac") {
        return "mach-o-arm64";
    }
    if (platform === "win") {
        return "pe32plus-x64";
    }
    throw new Error(`unknown server binary platform: ${platform}`);
}

export function detectBinaryFormat(input) {
    const buffer = Buffer.isBuffer(input) ? input : Buffer.from(input);
    if (buffer.length >= 20 && buffer[0] === 0x7f && buffer.toString("latin1", 1, 4) === "ELF") {
        const machine = buffer.readUInt16LE(18);
        if (buffer[4] === 2 && machine === 0x3e) {
            return "elf-x86-64";
        }
        if (buffer[4] === 2 && machine === 0xb7) {
            return "elf-aarch64";
        }
        return "elf-other";
    }
    if (buffer.length >= 8) {
        const magicBE = buffer.readUInt32BE(0);
        const magicLE = buffer.readUInt32LE(0);
        if (magicBE === 0xcafebabe || magicLE === 0xbebafeca) {
            return "mach-o-fat";
        }
        if (magicLE === 0xfeedfacf || magicBE === 0xfeedfacf) {
            const cpuType = magicLE === 0xfeedfacf ? buffer.readUInt32LE(4) : buffer.readUInt32BE(4);
            if (cpuType === 0x0100000c) {
                return "mach-o-arm64";
            }
            if (cpuType === 0x01000007) {
                return "mach-o-x86-64";
            }
            return "mach-o-other";
        }
        if (magicLE === 0xfeedface || magicBE === 0xfeedface) {
            return "mach-o-32-other";
        }
    }
    if (buffer.length >= 0x40 && buffer.toString("latin1", 0, 2) === "MZ") {
        const peOffset = buffer.readUInt32LE(0x3c);
        if (peOffset + 6 <= buffer.length && buffer.toString("latin1", peOffset, peOffset + 4) === "PE\0\0") {
            const machine = buffer.readUInt16LE(peOffset + 4);
            if (machine === 0x8664) {
                return "pe32plus-x64";
            }
            if (machine === 0xaa64) {
                return "pe32plus-arm64";
            }
            if (machine === 0x014c) {
                return "pe-x86";
            }
            return "pe-other";
        }
        return "pe-truncated";
    }
    return null;
}

export function validateServerBinaryBuffer(input, platform) {
    const expected = expectedBinaryFormat(platform);
    const detected = detectBinaryFormat(input);
    if (detected !== expected) {
        throw new Error(
            `server binary format mismatch for ${platform} build: expected ${expected}, found ${detected ?? "unknown"}`,
        );
    }
    return detected;
}

function readExactAt(fd, length, position) {
    const buffer = Buffer.alloc(length);
    let offset = 0;
    while (offset < length) {
        const read = readSync(fd, buffer, offset, length - offset, position + offset);
        if (read === 0) {
            break;
        }
        offset += read;
    }
    return buffer.subarray(0, offset);
}

export function detectServerBinaryFile(filePath) {
    const fd = openSync(filePath, "r");
    try {
        const head = readExactAt(fd, 0x40, 0);
        if (head.length >= 2 && head.toString("latin1", 0, 2) === "MZ" && head.length >= 0x40) {
            const peOffset = head.readUInt32LE(0x3c);
            const segment = readExactAt(fd, 6, peOffset);
            const combined = Buffer.alloc(peOffset + segment.length);
            head.copy(combined);
            segment.copy(combined, peOffset);
            return detectBinaryFormat(combined);
        }
        const chunk = readExactAt(fd, 8192, 0);
        return detectBinaryFormat(chunk);
    } finally {
        closeSync(fd);
    }
}

export function checkServerBinaryFile(filePath, platform) {
    const expected = expectedBinaryFormat(platform);
    const detected = detectServerBinaryFile(filePath);
    if (detected !== expected) {
        throw new Error(
            `server binary format mismatch for ${platform} build: expected ${expected}, found ${detected ?? "unknown"}: ${filePath}`,
        );
    }
    return detected;
}

export function validateServerBinDir(dir, platform) {
    let names;
    if (platform !== undefined && platform !== null) {
        expectedBinaryFormat(platform);
        names = serverBinaryNames(platform);
    } else if (
        existsSync(path.join(dir, "poph.exe")) &&
        existsSync(path.join(dir, "poph-extractor.exe"))
    ) {
        names = serverBinaryNames("win");
    } else {
        names = serverBinaryNames("linux");
    }
    return names.map((name) => {
        const filePath = path.join(dir, name);
        if (!existsSync(filePath)) {
            throw new Error(`server binary not found: ${filePath}`);
        }
        const format =
            platform !== undefined && platform !== null
                ? checkServerBinaryFile(filePath, platform)
                : detectServerBinaryFile(filePath);
        if (format === null) {
            throw new Error(`server binary format mismatch: unknown format: ${filePath}`);
        }
        return { name, path: filePath, format };
    });
}

function resolveServerBinaries(env, localServer) {
    const dir = env.POP_DESKTOP_SERVER_BIN;
    if (typeof dir !== "string" || dir.length === 0) {
        return [];
    }
    if (!localServer) {
        throw new Error(
            "--server-bin is refused for profiles without server.local = true (POP_DESKTOP_SERVER_BIN is set)",
        );
    }
    if (!path.isAbsolute(dir)) {
        throw new Error(`POP_DESKTOP_SERVER_BIN must be an absolute path: ${dir}`);
    }
    const platform = env.POP_DESKTOP_SERVER_PLATFORM;
    if (typeof platform === "string" && platform.length > 0) {
        return validateServerBinDir(dir, platform);
    }
    return validateServerBinDir(dir, undefined);
}

export function buildAppRunScript(executableName) {
    return `#!/usr/bin/env bash
set -euo pipefail

THIS="$0"

if [ -z "\${APPDIR:-}" ]; then
  resolved="$(dirname "$(readlink -f "$THIS")")"
  while [ -n "$resolved" ] && [ ! -e "$resolved/AppRun" ]; do
    resolved="\${resolved%/*}"
  done
  APPDIR="$resolved"
fi

if [ -z "\${APPDIR:-}" ]; then
  echo "error: could not locate the AppDir (AppRun not found)" >&2
  exit 1
fi

export PATH="\${APPDIR}:\${APPDIR}/usr/sbin\${PATH:+:\${PATH}}"
export XDG_DATA_DIRS="\${APPDIR}/usr/share\${XDG_DATA_DIRS:+:\${XDG_DATA_DIRS}}:/usr/share/gnome:/usr/local/share/:/usr/share/"
export LD_LIBRARY_PATH="\${APPDIR}/usr/lib\${LD_LIBRARY_PATH:+:\${LD_LIBRARY_PATH}}"
export GSETTINGS_SCHEMA_DIR="\${APPDIR}/usr/share/glib-2.0/schemas\${GSETTINGS_SCHEMA_DIR:+:\${GSETTINGS_SCHEMA_DIR}}"

if ! command -v unshare >/dev/null 2>&1 || ! unshare -Ur true 2>/dev/null; then
  echo "error: unprivileged user namespaces are unavailable; the application requires the Chromium sandbox" >&2
  exit 1
fi

BIN="\${APPDIR}/${executableName}"
if [ ! -x "$BIN" ]; then
  echo "error: executable not found: $BIN" >&2
  exit 1
fi

exec "$BIN" "$@"
`;
}

const execFileAsync = promisify(execFile);

export async function signMacServerBinaries(appOutDir) {
    const entries = await readdir(appOutDir, { withFileTypes: true });
    const appEntry = entries.find((entry) => entry.isDirectory() && entry.name.endsWith(".app"));
    if (!appEntry) {
        return [];
    }
    const serverDir = path.join(appOutDir, appEntry.name, "Contents", "Resources", "server");
    if (!existsSync(serverDir)) {
        return [];
    }
    const names = (await readdir(serverDir, { withFileTypes: true }))
        .filter((entry) => entry.isFile())
        .map((entry) => entry.name)
        .sort();
    const signed = [];
    for (const name of names) {
        const filePath = path.join(serverDir, name);
        await execFileAsync("codesign", ["--force", "--sign", "-", "--timestamp=none", filePath]);
        signed.push(filePath);
    }
    return signed;
}

export async function writeLinuxAppRun(appOutDir, executableName) {
    const appRunPath = path.join(appOutDir, "AppRun");
    await writeFile(appRunPath, buildAppRunScript(executableName), { mode: 0o755 });
    await chmod(appRunPath, 0o755);
    return appRunPath;
}

function resolveNotarize(env) {
    if (!env.APPLE_TEAM_ID) {
        return false;
    }
    const missing = [];
    if (!env.APPLE_ID) {
        missing.push("APPLE_ID");
    }
    if (!env.APPLE_APP_SPECIFIC_PASSWORD) {
        missing.push("APPLE_APP_SPECIFIC_PASSWORD");
    }
    if (missing.length > 0) {
        throw new Error(`APPLE_TEAM_ID is set; notarization requires ${missing.join(" and ")}`);
    }
    return true;
}

function resolveMacIdentity(env, localServer) {
    if (typeof env.CSC_LINK === "string" && env.CSC_LINK.trim().length > 0) {
        return undefined;
    }
    if (localServer) {
        return "-";
    }
    return null;
}

function requireProductDir(env) {
    const productDir = env.POP_DESKTOP_PRODUCT;
    if (typeof productDir !== "string" || productDir.length === 0) {
        throw new Error("POP_DESKTOP_PRODUCT must be set to the absolute path of a product profile directory");
    }
    if (!path.isAbsolute(productDir)) {
        throw new Error(`POP_DESKTOP_PRODUCT must be an absolute path: ${productDir}`);
    }
    return productDir;
}

function resolveOutputDir(env, desktopDir, profileId) {
    if (env.POP_DESKTOP_OUTPUT) {
        return path.resolve(env.POP_DESKTOP_OUTPUT);
    }
    return path.join(desktopDir, "release", profileId);
}

export function createConfig({ env = process.env, desktopDir = DESKTOP_DIR } = {}) {
    const productDir = requireProductDir(env);
    const profile = loadProductProfile(productDir);
    const entitlements = path.join(desktopDir, "build", "entitlements.mac.plist");
    const outputDir = resolveOutputDir(env, desktopDir, profile.id);
    const iconsDir = path.join(productDir, "icons");
    const maintainer = `${profile.productName} <${profile.id}@users.noreply.github.com>`;
    const localServer = isLocalServerProfile(profile);
    const serverBinaries = resolveServerBinaries(env, localServer);
    const macIdentity = resolveMacIdentity(env, localServer);
    const iconResources = [
        {
            from: path.join(iconsDir, "icon.png"),
            to: "icons/icon.png",
        },
    ];
    if (existsSync(path.join(iconsDir, "icon.svg"))) {
        iconResources.push({
            from: path.join(iconsDir, "icon.svg"),
            to: "icons/icon.svg",
        });
    }

    const mac = {
        target: localServer ? LOCAL_MAC_TARGETS : MAC_TARGETS,
        icon: path.join(iconsDir, "icon.icns"),
        hardenedRuntime: true,
        entitlements,
        entitlementsInherit: entitlements,
        notarize: resolveNotarize(env),
    };
    if (macIdentity !== undefined) {
        mac.identity = macIdentity;
    }

    return {
        appId: profile.appId,
        productName: profile.productName,
        executableName: profile.executableName,
        extraMetadata: {
            name: profile.id,
            productName: profile.productName,
            desktopName: `${profile.executableName}.desktop`,
            homepage: "https://github.com/vallewillian-source/pop-harness",
        },
        extraResources: [
            {
                from: path.join(productDir, "product.json"),
                to: "product.json",
            },
            ...iconResources,
            ...serverBinaries.map((binary) => ({
                from: binary.path,
                to: `server/${binary.name}`,
            })),
        ],
        files: ["out/**", "package.json"],
        asar: true,
        directories: {
            output: outputDir,
            buildResources: path.join(desktopDir, "build"),
        },
        electronFuses: { ...ELECTRON_FUSES },
        publish: null,
        afterPack: async (context) => {
            if (context.electronPlatformName === "linux") {
                await writeLinuxAppRun(context.appOutDir, profile.executableName);
                return;
            }
            if (context.electronPlatformName === "darwin" && macIdentity === "-") {
                await signMacServerBinaries(context.appOutDir);
            }
        },
        linux: {
            target: localServer ? LOCAL_LINUX_TARGETS : ["AppImage", "rpm", "deb"],
            category: profile.linuxCategory,
            executableName: profile.executableName,
            icon: path.join(iconsDir, "icon.png"),
            synopsis: profile.description,
            description: profile.description,
            maintainer,
            vendor: profile.productName,
            syncDesktopName: true,
            executableArgs: [],
            desktop: {
                entry: {
                    Name: profile.productName,
                    Comment: profile.description,
                    StartupWMClass: profile.executableName,
                },
            },
        },
        mac,
        win: {
            target: localServer ? LOCAL_WIN_TARGETS : WIN_TARGETS,
            appId: profile.appId,
            icon: path.join(iconsDir, "icon.ico"),
        },
        nsis: {
            oneClick: false,
            perMachine: false,
            allowToChangeInstallationDirectory: true,
        },
    };
}

export default function config() {
    return createConfig({ env: process.env });
}
