import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const scriptsDir = path.dirname(fileURLToPath(import.meta.url));
const desktopRoot = path.resolve(scriptsDir, "../..");

function readJson(relativePath) {
    return JSON.parse(readFileSync(path.join(desktopRoot, relativePath), "utf8"));
}

function workspaceVersion(cargoToml) {
    const section = cargoToml.match(/\[workspace\.package\]([\s\S]*?)(?:\n\[|$)/);
    assert.ok(section, "desktop/Cargo.toml must contain [workspace.package]");
    const version = section[1].match(/^version\s*=\s*"([^"]+)"/m);
    assert.ok(version, "desktop/Cargo.toml [workspace.package] must set version");
    return version[1];
}

function lockPackageVersion(cargoLock, name) {
    const blocks = cargoLock.split("[[package]]");
    for (const block of blocks) {
        const packageName = block.match(/^name\s*=\s*"([^"]+)"/m);
        if (packageName !== null && packageName[1] === name) {
            const version = block.match(/^version\s*=\s*"([^"]+)"/m);
            assert.ok(version, `desktop/Cargo.lock entry ${name} must set version`);
            return version[1];
        }
    }
    assert.fail(`desktop/Cargo.lock must contain ${name}`);
}

test("desktop version is 0.4.0 in package, Cargo, lockfile and Tauri config", () => {
    const packageVersion = readJson("package.json").version;
    const webPackageVersion = readJson("web/package.json").version;
    const tauriVersion = readJson("app/tauri.conf.json").version;
    const cargoVersion = workspaceVersion(readFileSync(path.join(desktopRoot, "Cargo.toml"), "utf8"));
    const cargoLock = readFileSync(path.join(desktopRoot, "Cargo.lock"), "utf8");
    const appLockVersion = lockPackageVersion(cargoLock, "poph-desktop-tauri-app");
    const coreLockVersion = lockPackageVersion(cargoLock, "poph-desktop-tauri-core");
    assert.equal(packageVersion, "0.4.0");
    assert.equal(webPackageVersion, packageVersion);
    assert.equal(cargoVersion, packageVersion);
    assert.equal(tauriVersion, packageVersion);
    assert.equal(appLockVersion, packageVersion);
    assert.equal(coreLockVersion, packageVersion);
});
