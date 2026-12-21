import test from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmod, mkdir, mkdtemp, readFile, rm, stat, symlink, utimes, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const testDir = path.dirname(fileURLToPath(import.meta.url));
const scriptsDir = path.resolve(testDir, "..");
const desktopDir = path.resolve(scriptsDir, "..");
const scriptPath = path.join(scriptsDir, "install-appimage.sh");

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function crc32(buffer) {
    let crc = 0xffffffff;
    for (const byte of buffer) {
        crc ^= byte;
        for (let bit = 0; bit < 8; bit += 1) {
            crc = (crc & 1) === 1 ? 0xedb88320 ^ (crc >>> 1) : crc >>> 1;
        }
    }
    return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(data.length, 0);
    const typeBuffer = Buffer.from(type, "latin1");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([typeBuffer, data])), 0);
    return Buffer.concat([length, typeBuffer, data, crc]);
}

function makePng(size) {
    const header = Buffer.alloc(13);
    header.writeUInt32BE(size, 0);
    header.writeUInt32BE(size, 4);
    header[8] = 8;
    header[9] = 6;
    header[10] = 0;
    header[11] = 0;
    header[12] = 0;
    const raw = Buffer.alloc((size * 4 + 1) * size);
    const data = zlib.deflateSync(raw, { level: 9 });
    return Buffer.concat([
        PNG_SIGNATURE,
        pngChunk("IHDR", header),
        pngChunk("IDAT", data),
        pngChunk("IEND", Buffer.alloc(0)),
    ]);
}

function pngSize(buffer) {
    assert.equal(Buffer.compare(buffer.subarray(0, 8), PNG_SIGNATURE), 0);
    return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

function hasScaler() {
    return (
        spawnSync("bash", ["-c", "command -v magick"], { encoding: "utf8" }).status === 0 ||
        spawnSync("bash", ["-c", "command -v convert"], { encoding: "utf8" }).status === 0
    );
}

function hasIconCacheTool() {
    return spawnSync("bash", ["-c", "command -v gtk-update-icon-cache"], { encoding: "utf8" }).status === 0;
}

function runInstaller(args, home, options = {}) {
    const env = { ...process.env, HOME: home };
    if (options.xdgDataHome === undefined) {
        delete env.XDG_DATA_HOME;
    } else {
        env.XDG_DATA_HOME = options.xdgDataHome;
    }
    if (options.path !== undefined) {
        env.PATH = options.path;
    }
    return spawnSync("bash", [scriptPath, ...args], {
        cwd: desktopDir,
        encoding: "utf8",
        env,
    });
}

async function exists(filePath) {
    try {
        await stat(filePath);
        return true;
    } catch (error) {
        if (error && error.code === "ENOENT") {
            return false;
        }
        throw error;
    }
}

function desktopEntryBody(profile) {
    return [
        "[Desktop Entry]",
        `Name=${profile.name}`,
        "Exec=AppRun %U",
        "Terminal=false",
        "Type=Application",
        `Icon=${profile.icon}`,
        `StartupWMClass=${profile.executable}`,
        "X-AppImage-Version=0.1.0",
        `Comment=${profile.comment}`,
        `Categories=${profile.categories}`,
    ].join("\n");
}

async function makeFakeAppImage(root, profile) {
    const fixtures = path.join(root, "fixtures");
    await mkdir(fixtures, { recursive: true });
    const copies = [];
    for (const icon of profile.icons) {
        const fixturePath = path.join(fixtures, `${profile.executable}-${icon.dir}.png`);
        await writeFile(fixturePath, icon.data);
        copies.push({
            dir: icon.dir,
            fixturePath,
        });
    }
    const lines = [
        "#!/usr/bin/env bash",
        "set -euo pipefail",
        'if [ "${1:-}" != "--appimage-extract" ]; then',
        '  echo "unexpected arguments" >&2',
        "  exit 1",
        "fi",
        "rm -rf squashfs-root",
    ];
    for (const copy of copies) {
        lines.push(`mkdir -p 'squashfs-root/usr/share/icons/hicolor/${copy.dir}/apps'`);
        lines.push(`cp '${copy.fixturePath}' 'squashfs-root/usr/share/icons/hicolor/${copy.dir}/apps/${profile.icon}.png'`);
    }
    lines.push(`cat > 'squashfs-root/${profile.executable}.desktop' <<'DESKTOP'`);
    lines.push(desktopEntryBody(profile));
    lines.push("DESKTOP");
    const appImagePath = path.join(root, profile.fileName ?? "Example App-0.1.0.AppImage");
    await writeFile(appImagePath, `${lines.join("\n")}\n`, { mode: 0o755 });
    await chmod(appImagePath, 0o755);
    return appImagePath;
}

const exampleProfile = {
    fileName: "Example App-0.1.0.AppImage",
    name: "Example App",
    executable: "example-app",
    icon: "example-app",
    comment: "Desktop app for the Example Console",
    categories: "Office;",
};

test("install installs the AppImage, desktop entry and icons, refreshes the icon cache and uninstall reverses it", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-test-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    const themeDir = path.join(home, ".local/share/icons/hicolor");
    const unrelated = {
        appImage: path.join(home, "Applications/existing.AppImage"),
        entry: path.join(home, ".local/share/applications/existing.desktop"),
        icon256: path.join(home, ".local/share/icons/hicolor/256x256/apps/existing.png"),
        icon512: path.join(home, ".local/share/icons/hicolor/512x512/apps/existing.png"),
        note: path.join(home, "notes.txt"),
    };
    for (const [filePath, content] of [
        [unrelated.appImage, "existing app\n"],
        [unrelated.entry, "existing entry\n"],
        [unrelated.icon256, "existing icon 256\n"],
        [unrelated.icon512, "existing icon 512\n"],
        [unrelated.note, "keep me\n"],
    ]) {
        await mkdir(path.dirname(filePath), { recursive: true });
        await writeFile(filePath, content);
    }
    const staleCache = path.join(themeDir, "icon-theme.cache");
    await writeFile(staleCache, "stale cache without the example icon\n");
    const oldTime = new Date(Date.now() - 60 * 60 * 1000);
    await utimes(themeDir, oldTime, oldTime);
    const appImage = await makeFakeAppImage(root, {
        ...exampleProfile,
        icons: [
            { dir: "256x256", data: makePng(256) },
            { dir: "512x512", data: makePng(512) },
        ],
    });
    const installedAppImage = path.join(home, "Applications/example-app.AppImage");
    const installedEntry = path.join(home, ".local/share/applications/example-app.desktop");
    const installedIcon256 = path.join(home, ".local/share/icons/hicolor/256x256/apps/example-app.png");
    const installedIcon512 = path.join(home, ".local/share/icons/hicolor/512x512/apps/example-app.png");

    const first = runInstaller([appImage], home);
    assert.equal(first.status, 0, first.stderr);
    assert.match(first.stdout, /installed Example App/);

    const installed = await stat(installedAppImage);
    assert.equal(installed.mode & 0o111, 0o111);
    assert.equal(Buffer.compare(await readFile(installedAppImage), await readFile(appImage)), 0);
    assert.equal(await exists(installedEntry), true);
    assert.equal(await exists(installedIcon256), true);
    assert.equal(await exists(installedIcon512), true);

    const entryText = await readFile(installedEntry, "utf8");
    for (const line of [
        "[Desktop Entry]",
        "Type=Application",
        "Name=Example App",
        "Comment=Desktop app for the Example Console",
        `Exec=${installedAppImage} %U`,
        "Icon=example-app",
        "StartupWMClass=example-app",
        "Categories=Office;",
        "Terminal=false",
    ]) {
        assert.ok(entryText.split("\n").includes(line), `missing desktop line: ${line}`);
    }
    assert.deepEqual(pngSize(await readFile(installedIcon256)), { width: 256, height: 256 });
    assert.deepEqual(pngSize(await readFile(installedIcon512)), { width: 512, height: 512 });

    assert.ok((await stat(themeDir)).mtime > oldTime, "icon cache was not refreshed on install");
    assert.equal(await exists(path.join(themeDir, "index.theme")), false);
    if (hasIconCacheTool()) {
        const cacheText = (await readFile(staleCache)).toString("latin1");
        assert.notEqual(cacheText, "stale cache without the example icon\n");
        assert.ok(cacheText.includes("example-app"), "regenerated cache does not list the installed icon");
    }

    for (const [filePath, content] of [
        [unrelated.appImage, "existing app\n"],
        [unrelated.entry, "existing entry\n"],
        [unrelated.icon256, "existing icon 256\n"],
        [unrelated.icon512, "existing icon 512\n"],
        [unrelated.note, "keep me\n"],
    ]) {
        assert.equal(await readFile(filePath, "utf8"), content);
    }

    const installedEntryBefore = await readFile(installedEntry, "utf8");
    const installedIcon256Before = await readFile(installedIcon256);
    const second = runInstaller([appImage], home);
    assert.equal(second.status, 0, second.stderr);
    assert.equal(await readFile(installedEntry, "utf8"), installedEntryBefore);
    assert.equal(Buffer.compare(await readFile(installedIcon256), installedIcon256Before), 0);
    assert.equal(await exists(installedAppImage), true);
    for (const filePath of [unrelated.appImage, unrelated.entry, unrelated.icon256, unrelated.icon512, unrelated.note]) {
        assert.equal(await exists(filePath), true);
    }

    await utimes(themeDir, oldTime, oldTime);
    const uninstall = runInstaller([appImage, "--uninstall"], home);
    assert.equal(uninstall.status, 0, uninstall.stderr);
    assert.match(uninstall.stdout, /uninstalled example-app/);
    for (const filePath of [installedAppImage, installedEntry, installedIcon256, installedIcon512]) {
        assert.equal(await exists(filePath), false, `still present: ${filePath}`);
    }
    assert.ok((await stat(themeDir)).mtime > oldTime, "icon cache was not refreshed on uninstall");
    assert.equal(await exists(path.join(themeDir, "index.theme")), false);
    if (hasIconCacheTool()) {
        const cacheText = (await readFile(staleCache)).toString("latin1");
        assert.equal(cacheText.includes("example-app"), false, "cache still lists the removed icon");
    }
    for (const [filePath, content] of [
        [unrelated.appImage, "existing app\n"],
        [unrelated.entry, "existing entry\n"],
        [unrelated.icon256, "existing icon 256\n"],
        [unrelated.icon512, "existing icon 512\n"],
        [unrelated.note, "keep me\n"],
    ]) {
        assert.equal(await readFile(filePath, "utf8"), content);
    }

    const secondUninstall = runInstaller([appImage, "--uninstall"], home);
    assert.equal(secondUninstall.status, 0, secondUninstall.stderr);
    const missingPathUninstall = runInstaller([installedAppImage, "--uninstall"], home);
    assert.equal(missingPathUninstall.status, 0, missingPathUninstall.stderr);
    for (const filePath of [unrelated.appImage, unrelated.entry, unrelated.icon256, unrelated.icon512, unrelated.note]) {
        assert.equal(await exists(filePath), true);
    }
});

test("install scales a single embedded icon to 256 and 512", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-scale-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    const appImage = await makeFakeAppImage(root, {
        ...exampleProfile,
        fileName: "Example App-0.1.0-x86_64.AppImage",
        icons: [{ dir: "1024x1024", data: makePng(1024) }],
    });
    const result = runInstaller([appImage], home);
    assert.equal(result.status, 0, result.stderr);
    const icon256 = await readFile(path.join(home, ".local/share/icons/hicolor/256x256/apps/example-app.png"));
    const icon512 = await readFile(path.join(home, ".local/share/icons/hicolor/512x512/apps/example-app.png"));
    if (hasScaler()) {
        assert.deepEqual(pngSize(icon256), { width: 256, height: 256 });
        assert.deepEqual(pngSize(icon512), { width: 512, height: 512 });
    } else {
        assert.deepEqual(pngSize(icon256), { width: 1024, height: 1024 });
        assert.deepEqual(pngSize(icon512), { width: 1024, height: 1024 });
    }
    const uninstall = runInstaller([appImage, "--uninstall"], home);
    assert.equal(uninstall.status, 0, uninstall.stderr);
    assert.equal(await exists(path.join(home, "Applications/example-app.AppImage")), false);
});

test("install derives the product identity from the embedded desktop entry", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-generic-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    const appImage = await makeFakeAppImage(root, {
        fileName: "sample-0.2.0.AppImage",
        name: "Sample App",
        executable: "sample-app",
        icon: "sample-app",
        comment: "Desktop app for the Sample Tool",
        categories: "Network;",
        icons: [
            { dir: "256x256", data: makePng(256) },
            { dir: "512x512", data: makePng(512) },
        ],
    });
    const result = runInstaller([appImage], home);
    assert.equal(result.status, 0, result.stderr);
    assert.equal(await exists(path.join(home, "Applications/sample-app.AppImage")), true);
    assert.equal(await exists(path.join(home, ".local/share/applications/sample-app.desktop")), true);
    assert.equal(await exists(path.join(home, ".local/share/icons/hicolor/256x256/apps/sample-app.png")), true);
    assert.equal(await exists(path.join(home, ".local/share/icons/hicolor/512x512/apps/sample-app.png")), true);
    const entryText = await readFile(path.join(home, ".local/share/applications/sample-app.desktop"), "utf8");
    assert.ok(entryText.includes("Name=Sample App"));
    assert.ok(entryText.includes("StartupWMClass=sample-app"));
    assert.ok(entryText.includes("Categories=Network;"));
    const uninstall = runInstaller([appImage, "--uninstall"], home);
    assert.equal(uninstall.status, 0, uninstall.stderr);
    assert.equal(await exists(path.join(home, "Applications/sample-app.AppImage")), false);
    assert.equal(await exists(path.join(home, ".local/share/applications/sample-app.desktop")), false);
    assert.equal(await exists(path.join(home, ".local/share/icons/hicolor/256x256/apps/sample-app.png")), false);
    assert.equal(await exists(path.join(home, ".local/share/icons/hicolor/512x512/apps/sample-app.png")), false);
});

test("installer refuses invalid arguments and missing AppImages", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-args-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    await mkdir(home, { recursive: true });
    const missing = runInstaller([path.join(root, "missing.AppImage")], home);
    assert.notEqual(missing.status, 0);
    assert.match(missing.stderr, /AppImage not found/);
    const unknown = runInstaller(["--bogus"], home);
    assert.notEqual(unknown.status, 0);
    assert.match(unknown.stderr, /unknown argument/);
    const none = runInstaller([], home);
    assert.notEqual(none.status, 0);
    assert.match(none.stderr, /AppImage path is required/);
    assert.equal(await exists(path.join(home, "Applications")), false);
});

test("install honours XDG_DATA_HOME for the desktop entry and icons", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-xdg-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    const xdgDataHome = path.join(root, "xdg-data");
    const otherIcon = path.join(xdgDataHome, "icons/hicolor/256x256/apps/other-app.png");
    await mkdir(path.dirname(otherIcon), { recursive: true });
    await writeFile(otherIcon, makePng(256));
    const appImage = await makeFakeAppImage(root, {
        ...exampleProfile,
        icons: [
            { dir: "256x256", data: makePng(256) },
            { dir: "512x512", data: makePng(512) },
        ],
    });
    const result = runInstaller([appImage], home, { xdgDataHome });
    assert.equal(result.status, 0, result.stderr);
    assert.equal(await exists(path.join(home, "Applications/example-app.AppImage")), true);
    assert.equal(await exists(path.join(xdgDataHome, "applications/example-app.desktop")), true);
    assert.equal(await exists(path.join(xdgDataHome, "icons/hicolor/256x256/apps/example-app.png")), true);
    assert.equal(await exists(path.join(xdgDataHome, "icons/hicolor/512x512/apps/example-app.png")), true);
    assert.equal(await exists(path.join(home, ".local/share/applications/example-app.desktop")), false);
    assert.equal(await exists(path.join(xdgDataHome, "icons/hicolor/index.theme")), false);
    const cachePath = path.join(xdgDataHome, "icons/hicolor/icon-theme.cache");
    if (hasIconCacheTool()) {
        const cacheText = (await readFile(cachePath)).toString("latin1");
        assert.ok(cacheText.includes("example-app"), "cache under XDG_DATA_HOME does not list the installed icon");
    }
    const uninstall = runInstaller([appImage, "--uninstall"], home, { xdgDataHome });
    assert.equal(uninstall.status, 0, uninstall.stderr);
    assert.equal(await exists(path.join(home, "Applications/example-app.AppImage")), false);
    assert.equal(await exists(path.join(xdgDataHome, "applications/example-app.desktop")), false);
    assert.equal(await exists(path.join(xdgDataHome, "icons/hicolor/256x256/apps/example-app.png")), false);
    assert.equal(await exists(path.join(xdgDataHome, "icons/hicolor/512x512/apps/example-app.png")), false);
    if (hasIconCacheTool()) {
        const cacheText = (await readFile(cachePath)).toString("latin1");
        assert.equal(cacheText.includes("example-app"), false, "cache under XDG_DATA_HOME still lists the removed icon");
        assert.ok(cacheText.includes("other-app"), "cache under XDG_DATA_HOME lost the unrelated icon");
    }
    assert.equal(await exists(otherIcon), true);
});

async function makeRestrictedPath(dir) {
    await mkdir(dir, { recursive: true });
    const tools = ["bash", "cat", "chmod", "cp", "dirname", "basename", "find", "mkdir", "mktemp", "rm", "sed", "touch"];
    for (const tool of tools) {
        const found = spawnSync("bash", ["-c", `command -v ${tool}`], { encoding: "utf8" });
        assert.equal(found.status, 0, `tool not found on this host: ${tool}`);
        await symlink(found.stdout.trim(), path.join(dir, tool));
    }
    return dir;
}

test("install touches the theme folder when gtk-update-icon-cache is missing", async (t) => {
    const root = await mkdtemp(path.join(os.tmpdir(), "example-install-fallback-"));
    t.after(() => rm(root, { recursive: true, force: true }));
    const home = path.join(root, "home");
    const themeDir = path.join(home, ".local/share/icons/hicolor");
    await mkdir(path.join(themeDir, "256x256/apps"), { recursive: true });
    const staleCache = path.join(themeDir, "icon-theme.cache");
    await writeFile(staleCache, "stale cache\n");
    const oldTime = new Date(Date.now() - 60 * 60 * 1000);
    await utimes(themeDir, oldTime, oldTime);
    const restrictedPath = await makeRestrictedPath(path.join(root, "bin"));
    const appImage = await makeFakeAppImage(root, {
        ...exampleProfile,
        icons: [
            { dir: "256x256", data: makePng(256) },
            { dir: "512x512", data: makePng(512) },
        ],
    });
    const installedIcon256 = path.join(themeDir, "256x256/apps/example-app.png");

    const install = runInstaller([appImage], home, { path: restrictedPath });
    assert.equal(install.status, 0, install.stderr);
    assert.equal(await exists(path.join(home, "Applications/example-app.AppImage")), true);
    assert.equal(await exists(installedIcon256), true);
    assert.equal(await readFile(staleCache, "utf8"), "stale cache\n");
    assert.ok((await stat(themeDir)).mtime > oldTime, "theme folder was not touched on install");
    assert.equal(await exists(path.join(themeDir, "index.theme")), false);

    await utimes(themeDir, oldTime, oldTime);
    const uninstall = runInstaller([appImage, "--uninstall"], home, { path: restrictedPath });
    assert.equal(uninstall.status, 0, uninstall.stderr);
    assert.equal(await exists(installedIcon256), false);
    assert.equal(await readFile(staleCache, "utf8"), "stale cache\n");
    assert.ok((await stat(themeDir)).mtime > oldTime, "theme folder was not touched on uninstall");
    assert.equal(await exists(path.join(themeDir, "index.theme")), false);
});
