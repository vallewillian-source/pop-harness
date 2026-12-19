import { existsSync } from "node:fs";
import { chmod, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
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

function resolveMacIdentity(env) {
    if (typeof env.CSC_LINK === "string" && env.CSC_LINK.trim().length > 0) {
        return undefined;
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
    const macIdentity = resolveMacIdentity(env);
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
        target: MAC_TARGETS,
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
            if (context.electronPlatformName !== "linux") {
                return;
            }
            await writeLinuxAppRun(context.appOutDir, profile.executableName);
        },
        linux: {
            target: ["AppImage", "rpm", "deb"],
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
            target: WIN_TARGETS,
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
