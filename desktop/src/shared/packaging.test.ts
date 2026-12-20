import { execFile } from "node:child_process";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { afterAll, describe, expect, it } from "vitest";
import { validateProductProfile, type ProductProfile } from "./product";

const execFileAsync = promisify(execFile);

const desktopDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const repoRoot = path.resolve(desktopDir, "..");
const configPath = path.join(desktopDir, "electron-builder.config.mjs");
const productCheckPath = path.join(desktopDir, "scripts", "product-check.mjs");
const iconsPath = path.join(desktopDir, "scripts", "icons.mjs");
const buildScriptPath = path.join(desktopDir, "scripts", "build.sh");
const serverBinCheckPath = path.join(desktopDir, "scripts", "server-bin-check.mjs");
const entitlementsPath = path.join(desktopDir, "build", "entitlements.mac.plist");
const popHarnessDir = path.join(desktopDir, "products", "pop-harness");
const testFixedDir = path.join(desktopDir, "products", "test-fixed");

type RunResult = { code: number; stdout: string; stderr: string };

async function run(
    command: string,
    args: string[],
    options: { cwd?: string; env?: NodeJS.ProcessEnv } = {},
): Promise<RunResult> {
    try {
        const result = await execFileAsync(command, args, {
            cwd: options.cwd ?? repoRoot,
            env: options.env ?? process.env,
            maxBuffer: 20 * 1024 * 1024,
        });
        return { code: 0, stdout: result.stdout, stderr: result.stderr };
    } catch (error) {
        const failure = error as { code?: number | string; stdout?: string; stderr?: string };
        return {
            code: typeof failure.code === "number" ? failure.code : 1,
            stdout: typeof failure.stdout === "string" ? failure.stdout : "",
            stderr: typeof failure.stderr === "string" ? failure.stderr : "",
        };
    }
}

const MANAGED_ENV_KEYS = [
    "POP_DESKTOP_PRODUCT",
    "POP_DESKTOP_OUTPUT",
    "APPLE_TEAM_ID",
    "APPLE_ID",
    "APPLE_APP_SPECIFIC_PASSWORD",
    "APPLE_API_KEY",
    "APPLE_API_KEY_ID",
    "APPLE_API_ISSUER",
    "CSC_LINK",
    "CSC_KEY_PASSWORD",
    "CSC_NAME",
    "WIN_CSC_LINK",
    "WIN_CSC_KEY_PASSWORD",
    "POP_DESKTOP_SERVER_BIN",
    "POP_DESKTOP_SERVER_PLATFORM",
];

function envWith(overrides: Record<string, string | undefined>): NodeJS.ProcessEnv {
    const env: NodeJS.ProcessEnv = { ...process.env };
    for (const key of MANAGED_ENV_KEYS) {
        delete env[key];
    }
    for (const [key, value] of Object.entries(overrides)) {
        if (value === undefined) {
            delete env[key];
        } else {
            env[key] = value;
        }
    }
    return env;
}

const tempDirs: string[] = [];

async function tempDir(prefix: string): Promise<string> {
    const dir = await mkdtemp(path.join(tmpdir(), `poph-desktop-${prefix}-`));
    tempDirs.push(dir);
    return dir;
}

afterAll(async () => {
    for (const dir of tempDirs) {
        await rm(dir, { recursive: true, force: true });
    }
});

type TargetSpec = { target: string; arch: string[] };

type BuilderConfig = {
    appId: string;
    productName: string;
    executableName: string;
    extraMetadata: Record<string, unknown>;
    extraResources: Array<{ from: string; to: string }>;
    files: string[];
    asar: boolean;
    directories: { output: string; buildResources: string };
    electronFuses: Record<string, boolean>;
    publish: null;
    linux: {
        target: Array<string | TargetSpec>;
        category: string;
        executableName: string;
        icon: string;
        synopsis: string;
        description: string;
        maintainer: string;
        vendor: string;
        syncDesktopName: boolean;
        executableArgs: string[];
        desktop: { entry: Record<string, string> };
    };
    mac: {
        target: TargetSpec[];
        icon: string;
        hardenedRuntime: boolean;
        entitlements: string;
        entitlementsInherit: string;
        notarize: boolean;
        identity?: string | null;
    };
    win: { target: TargetSpec[]; appId: string; icon: string };
    nsis: { oneClick: boolean; perMachine: boolean; allowToChangeInstallationDirectory: boolean };
};

async function loadBuilderConfig(
    envOverrides: Record<string, string | undefined>,
): Promise<{ result: RunResult; config: BuilderConfig | null }> {
    const script = [
        `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
        "const config = mod.default({});",
        "process.stdout.write(JSON.stringify(config));",
    ].join("\n");
    const result = await run(process.execPath, ["--input-type=module", "-e", script], {
        env: envWith(envOverrides),
    });
    let config: BuilderConfig | null = null;
    if (result.code === 0) {
        config = JSON.parse(result.stdout) as BuilderConfig;
    }
    return { result, config };
}

const promptProfile: ProductProfile = {
    schema: 1,
    id: "pop-harness",
    appId: "io.github.vallewillian-source.popharness",
    productName: "POP Harness",
    executableName: "pop-harness",
    description: "POP Harness Console desktop app",
    linuxCategory: "Network",
    server: { mode: "prompt" },
};

function profile(overrides: Record<string, unknown>): Record<string, unknown> {
    return { ...promptProfile, ...overrides };
}

function codes(input: unknown): string[] {
    const result = validateProductProfile(input);
    return result.ok ? [] : result.errors.map((error) => error.code);
}

function pngDimensions(buffer: Buffer): { width: number; height: number } {
    const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    expect(buffer.subarray(0, 8).equals(signature)).toBe(true);
    expect(buffer.toString("latin1", 12, 16)).toBe("IHDR");
    return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

function icoDimensions(buffer: Buffer): number[] {
    expect(buffer.readUInt16LE(0)).toBe(0);
    expect(buffer.readUInt16LE(2)).toBe(1);
    const count = buffer.readUInt16LE(4);
    const sizes: number[] = [];
    for (let index = 0; index < count; index += 1) {
        const offset = 6 + index * 16;
        const widthByte = buffer.readUInt8(offset);
        const heightByte = buffer.readUInt8(offset + 1);
        const width = widthByte === 0 ? 256 : widthByte;
        const height = heightByte === 0 ? 256 : heightByte;
        expect(width).toBe(height);
        const bytes = buffer.readUInt32LE(offset + 8);
        const imageOffset = buffer.readUInt32LE(offset + 12);
        expect(imageOffset + bytes).toBeLessThanOrEqual(buffer.length);
        sizes.push(width);
    }
    return sizes;
}

function icnsDimensions(buffer: Buffer): Array<{ type: string; width: number; height: number }> {
    expect(buffer.toString("latin1", 0, 4)).toBe("icns");
    expect(buffer.readUInt32BE(4)).toBe(buffer.length);
    const entries: Array<{ type: string; width: number; height: number }> = [];
    let offset = 8;
    while (offset < buffer.length) {
        const type = buffer.toString("latin1", offset, offset + 4);
        const length = buffer.readUInt32BE(offset + 4);
        expect(length).toBeGreaterThanOrEqual(8);
        const payload = buffer.subarray(offset + 8, offset + length);
        const size = pngDimensions(payload);
        entries.push({ type, width: size.width, height: size.height });
        offset += length;
    }
    expect(offset).toBe(buffer.length);
    return entries;
}

async function writeProfile(dir: string, value: unknown): Promise<void> {
    await mkdir(dir, { recursive: true });
    await writeFile(path.join(dir, "product.json"), `${JSON.stringify(value, null, 4)}\n`);
}

function elfBuffer(machine = 0x3e): Buffer {
    const buffer = Buffer.alloc(64);
    buffer[0] = 0x7f;
    buffer.write("ELF", 1, "ascii");
    buffer[4] = 2;
    buffer.writeUInt16LE(machine, 18);
    return buffer;
}

function machoBuffer(cpuType = 0x0100000c): Buffer {
    const buffer = Buffer.alloc(32);
    buffer.set([0xcf, 0xfa, 0xed, 0xfe]);
    buffer.writeUInt32LE(cpuType, 4);
    return buffer;
}

function peBuffer(machine = 0x8664): Buffer {
    const buffer = Buffer.alloc(0x90);
    buffer.write("MZ", 0, "ascii");
    buffer.writeUInt32LE(0x80, 0x3c);
    buffer.write("PE\0\0", 0x80, "latin1");
    buffer.writeUInt16LE(machine, 0x84);
    return buffer;
}

function serverBinName(base: string, platform: string): string {
    return platform === "win" ? `${base}.exe` : base;
}

async function writeServerBin(dir: string, files: Record<string, Buffer>): Promise<void> {
    await mkdir(dir, { recursive: true });
    for (const [name, content] of Object.entries(files)) {
        await writeFile(path.join(dir, name), content);
    }
}

async function copyProfile(dir: string, sourceDir: string): Promise<void> {
    await mkdir(path.join(dir, "icons"), { recursive: true });
    await writeFile(path.join(dir, "product.json"), await readFile(path.join(sourceDir, "product.json")));
    for (const name of ["icon.png", "icon-512.png", "icon.ico", "icon.icns", "icon.svg"]) {
        await writeFile(path.join(dir, "icons", name), await readFile(path.join(sourceDir, "icons", name)));
    }
}

const EXPECTED_FUSES = {
    runAsNode: false,
    enableCookieEncryption: true,
    enableNodeOptionsEnvironmentVariable: false,
    enableNodeCliInspectArguments: false,
    enableEmbeddedAsarIntegrityValidation: true,
    onlyLoadAppFromAsar: true,
};

function expectedExtraResources(productDir: string): Array<{ from: string; to: string }> {
    return [
        { from: path.join(productDir, "product.json"), to: "product.json" },
        { from: path.join(productDir, "icons", "icon.png"), to: "icons/icon.png" },
        { from: path.join(productDir, "icons", "icon.svg"), to: "icons/icon.svg" },
    ];
}

describe("product profile validator parity", () => {
    it("matches shared/product.ts for valid and invalid profiles", async () => {
        const cases: unknown[] = [
            promptProfile,
            profile({ server: { mode: "fixed", url: "http://127.0.0.1:1" } }),
            profile({ server: { mode: "fixed", url: "https://example.com" } }),
            profile({ server: { mode: "fixed", url: "https://example.com/" } }),
            profile({ server: { mode: "fixed", url: "ftp://example.com" } }),
            profile({ server: { mode: "fixed" } }),
            profile({ server: { mode: "fixed", url: "" } }),
            profile({ server: { mode: "fixed", url: "http://u:p@example.com" } }),
            profile({ server: { mode: "prompt", url: "http://127.0.0.1:1" } }),
            profile({ server: { mode: "fixed", url: "http://127.0.0.1:1", extra: true } }),
            profile({ server: { mode: "auto", url: "http://127.0.0.1:1" } }),
            profile({ server: "prompt" }),
            profile({ server: null }),
            profile({ server: [] }),
            profile({ schema: 0 }),
            profile({ schema: 2 }),
            profile({ schema: "1" }),
            profile({ schema: null }),
            profile({ id: "" }),
            profile({ id: "POP-Harness" }),
            profile({ id: "pop_harness" }),
            profile({ id: "pop--harness" }),
            profile({ id: 12 }),
            profile({ appId: "single" }),
            profile({ appId: "com..double" }),
            profile({ appId: "com.bad label.app" }),
            profile({ appId: "io.github.vallewillian-source.popharness" }),
            profile({ appId: 42 }),
            profile({ productName: "" }),
            profile({ productName: "   " }),
            profile({ productName: 7 }),
            profile({ executableName: "" }),
            profile({ executableName: "Pop-Harness" }),
            profile({ executableName: "pop_harness" }),
            profile({ executableName: "pop/harness" }),
            profile({ description: 12 }),
            profile({ description: "" }),
            profile({ linuxCategory: 12 }),
            profile({ linuxCategory: null }),
            profile({ extra: "value" }),
            profile({ schema: 2, id: "Bad", unknownField: true }),
            null,
            undefined,
            [],
            "profile",
            42,
            true,
        ];
        for (const key of ["schema", "id", "appId", "productName", "executableName", "description", "linuxCategory", "server"]) {
            const input = profile({});
            delete input[key];
            cases.push(input);
        }
        const serializedCases = JSON.parse(JSON.stringify(cases)) as unknown[];
        const expected = cases.map((input) => validateProductProfile(input));
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(productCheckPath).href)});`,
            `const cases = JSON.parse(process.env.PARITY_CASES);`,
            `process.stdout.write(JSON.stringify(cases.map((input) => mod.validateProductProfile(input))));`,
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], {
            env: envWith({ PARITY_CASES: JSON.stringify(serializedCases) }),
        });
        expect(result.code).toBe(0);
        expect(JSON.parse(result.stdout)).toEqual(JSON.parse(JSON.stringify(expected)));
    });

    it("reports the shared validator constants", async () => {
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(productCheckPath).href)});`,
            `process.stdout.write(JSON.stringify({ schema: mod.PRODUCT_PROFILE_SCHEMA, origin: mod.isHttpOrigin("https://example.com"), notOrigin: mod.isHttpOrigin("https://example.com/") }));`,
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], { env: envWith({}) });
        expect(result.code).toBe(0);
        expect(JSON.parse(result.stdout)).toEqual({ schema: 1, origin: true, notOrigin: false });
    });

    it("keeps the test table aligned with shared/product.ts", () => {
        expect(codes(promptProfile)).toEqual([]);
        expect(codes(profile({ server: { mode: "fixed" } }))).toEqual(["missing_server_url"]);
    });
});

describe("product-check.mjs", () => {
    it("accepts the committed POP Harness and test-fixed profiles", async () => {
        const popHarness = await run(process.execPath, [productCheckPath, popHarnessDir]);
        expect(popHarness.code).toBe(0);
        expect(popHarness.stdout.trim()).toBe("OK: pop-harness (POP Harness)");
        const testFixed = await run(process.execPath, [productCheckPath, testFixedDir]);
        expect(testFixed.code).toBe(0);
        expect(testFixed.stdout.trim()).toBe("OK: test-fixed (Test Fixed)");
    });

    it("rejects invalid product.json files", async () => {
        const dir = await tempDir("bad-json");
        await copyProfile(dir, popHarnessDir);
        await writeProfile(dir, profile({ schema: 2 }));
        const result = await run(process.execPath, [productCheckPath, dir]);
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("invalid_schema");

        const unknownDir = await tempDir("unknown-key");
        await copyProfile(unknownDir, popHarnessDir);
        await writeProfile(unknownDir, profile({ extra: true }));
        const unknown = await run(process.execPath, [productCheckPath, unknownDir]);
        expect(unknown.code).toBe(1);
        expect(unknown.stderr).toContain("unknown_key");

        const missingDir = await tempDir("no-json");
        const missing = await run(process.execPath, [productCheckPath, missingDir]);
        expect(missing.code).toBe(1);
        expect(missing.stderr).toContain("missing_product_json");

        const notJsonDir = await tempDir("not-json");
        await mkdir(notJsonDir, { recursive: true });
        await writeFile(path.join(notJsonDir, "product.json"), "{not json");
        const notJson = await run(process.execPath, [productCheckPath, notJsonDir]);
        expect(notJson.code).toBe(1);
        expect(notJson.stderr).toContain("invalid_json");
    });

    it("validates icon presence, formats and sizes", async () => {
        const wrongSizeDir = await tempDir("wrong-size");
        await mkdir(path.join(wrongSizeDir, "icons"), { recursive: true });
        await writeFile(path.join(wrongSizeDir, "product.json"), await readFile(path.join(popHarnessDir, "product.json")));
        await writeFile(path.join(wrongSizeDir, "icons", "icon.png"), await readFile(path.join(popHarnessDir, "icons", "icon-512.png")));
        const wrongSize = await run(process.execPath, [productCheckPath, wrongSizeDir]);
        expect(wrongSize.code).toBe(1);
        expect(wrongSize.stderr).toContain("invalid_icon_size");
        expect(wrongSize.stderr).toContain("icons/icon.png");
        expect(wrongSize.stderr).toContain("missing_icon");
        expect(wrongSize.stderr).toContain("icons/icon.ico");
        expect(wrongSize.stderr).toContain("icons/icon.icns");

        const corruptDir = await tempDir("corrupt-icons");
        await copyProfile(corruptDir, popHarnessDir);
        await writeFile(path.join(corruptDir, "icons", "icon.icns"), "not an icns file");
        await writeFile(path.join(corruptDir, "icons", "icon.ico"), "not an ico file");
        await writeFile(path.join(corruptDir, "icons", "icon-512.png"), await readFile(path.join(popHarnessDir, "icons", "icon.png")));
        const corrupt = await run(process.execPath, [productCheckPath, corruptDir]);
        expect(corrupt.code).toBe(1);
        expect(corrupt.stderr).toContain("icons/icon.icns");
        expect(corrupt.stderr).toContain("icons/icon.ico");
        expect(corrupt.stderr).toContain("icon-512.png");
    });

    it("rejects truncated PNG headers and inconsistent ICO payloads", async () => {
        const png = await readFile(path.join(popHarnessDir, "icons", "icon.png"));
        const ico = await readFile(path.join(popHarnessDir, "icons", "icon.ico"));

        const truncatedPngDir = await tempDir("truncated-png");
        await copyProfile(truncatedPngDir, popHarnessDir);
        await writeFile(path.join(truncatedPngDir, "icons", "icon.png"), png.subarray(0, 30));
        const truncatedPng = await run(process.execPath, [productCheckPath, truncatedPngDir]);
        expect(truncatedPng.code).toBe(1);
        expect(truncatedPng.stderr).toContain("invalid_icon");
        expect(truncatedPng.stderr).toContain("icons/icon.png");

        const truncatedBodyDir = await tempDir("truncated-body");
        await copyProfile(truncatedBodyDir, popHarnessDir);
        await writeFile(path.join(truncatedBodyDir, "icons", "icon.png"), png.subarray(0, 64));
        const truncatedBody = await run(process.execPath, [productCheckPath, truncatedBodyDir]);
        expect(truncatedBody.code).toBe(1);
        expect(truncatedBody.stderr).toContain("icons/icon.png");

        const corruptCrcDir = await tempDir("corrupt-crc");
        await copyProfile(corruptCrcDir, popHarnessDir);
        const corrupted = Buffer.from(png);
        const corruptIndex = corrupted.length - 20;
        corrupted.writeUInt8(corrupted.readUInt8(corruptIndex) ^ 0xff, corruptIndex);
        await writeFile(path.join(corruptCrcDir, "icons", "icon.png"), corrupted);
        const corruptCrc = await run(process.execPath, [productCheckPath, corruptCrcDir]);
        expect(corruptCrc.code).toBe(1);
        expect(corruptCrc.stderr).toContain("icons/icon.png");

        const mismatchDir = await tempDir("ico-mismatch");
        await copyProfile(mismatchDir, popHarnessDir);
        const mismatch = Buffer.from(ico);
        mismatch.writeUInt8(32, 6);
        mismatch.writeUInt8(32, 7);
        await writeFile(path.join(mismatchDir, "icons", "icon.ico"), mismatch);
        const mismatchResult = await run(process.execPath, [productCheckPath, mismatchDir]);
        expect(mismatchResult.code).toBe(1);
        expect(mismatchResult.stderr).toContain("icons/icon.ico");

        const shortIcoDir = await tempDir("ico-truncated");
        await copyProfile(shortIcoDir, popHarnessDir);
        await writeFile(path.join(shortIcoDir, "icons", "icon.ico"), ico.subarray(0, 300));
        const shortIco = await run(process.execPath, [productCheckPath, shortIcoDir]);
        expect(shortIco.code).toBe(1);
        expect(shortIco.stderr).toContain("icons/icon.ico");

        const shrunkDir = await tempDir("ico-payload-size");
        await copyProfile(shrunkDir, popHarnessDir);
        const shrunk = Buffer.from(ico);
        shrunk.writeUInt32LE(40, 6 + 8);
        await writeFile(path.join(shrunkDir, "icons", "icon.ico"), shrunk);
        const shrunkResult = await run(process.execPath, [productCheckPath, shrunkDir]);
        expect(shrunkResult.code).toBe(1);
        expect(shrunkResult.stderr).toContain("icons/icon.ico");
    });

    it("prints usage on a missing argument", async () => {
        const result = await run(process.execPath, [productCheckPath]);
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("usage: product-check.mjs");
    });
});

describe("icons.mjs", () => {
    it("generates the committed POP Harness icons byte for byte", async () => {
        const outDir = await tempDir("icons-svg");
        const result = await run(process.execPath, [iconsPath, path.join(popHarnessDir, "icons", "icon.svg"), outDir]);
        expect(result.code).toBe(0);
        for (const name of ["icon.png", "icon-512.png", "icon.ico", "icon.icns"]) {
            const generated = await readFile(path.join(outDir, name));
            const committed = await readFile(path.join(popHarnessDir, "icons", name));
            expect(generated.equals(committed)).toBe(true);
        }
    });

    it("produces deterministic outputs with expected dimensions", async () => {
        const firstDir = await tempDir("icons-det-a");
        const secondDir = await tempDir("icons-det-b");
        const source = path.join(testFixedDir, "icons", "icon.svg");
        expect((await run(process.execPath, [iconsPath, source, firstDir])).code).toBe(0);
        expect((await run(process.execPath, [iconsPath, source, secondDir])).code).toBe(0);
        for (const name of ["icon.png", "icon-512.png", "icon.ico", "icon.icns"]) {
            const first = await readFile(path.join(firstDir, name));
            const second = await readFile(path.join(secondDir, name));
            expect(first.equals(second)).toBe(true);
            const committed = await readFile(path.join(testFixedDir, "icons", name));
            expect(first.equals(committed)).toBe(true);
        }
        const png = pngDimensions(await readFile(path.join(popHarnessDir, "icons", "icon.png")));
        expect(png).toEqual({ width: 1024, height: 1024 });
        const png512 = pngDimensions(await readFile(path.join(popHarnessDir, "icons", "icon-512.png")));
        expect(png512).toEqual({ width: 512, height: 512 });
        const ico = icoDimensions(await readFile(path.join(popHarnessDir, "icons", "icon.ico")));
        expect([...ico].sort((left, right) => left - right)).toEqual([16, 24, 32, 48, 64, 128, 256]);
        const icns = icnsDimensions(await readFile(path.join(popHarnessDir, "icons", "icon.icns")));
        const byType = new Map(icns.map((entry) => [entry.type, entry]));
        const expectedIcns: Record<string, number> = {
            icp4: 16,
            icp5: 32,
            icp6: 64,
            ic07: 128,
            ic08: 256,
            ic09: 512,
            ic10: 1024,
            ic11: 32,
            ic12: 64,
            ic13: 256,
            ic14: 512,
        };
        expect([...byType.keys()].sort()).toEqual(Object.keys(expectedIcns).sort());
        for (const [type, size] of Object.entries(expectedIcns)) {
            const entry = byType.get(type);
            expect(entry).toBeDefined();
            expect(entry?.width).toBe(size);
            expect(entry?.height).toBe(size);
        }
    });

    it("accepts a PNG source and produces a profile that passes product-check", async () => {
        const profileDir = await tempDir("profile-from-png");
        await mkdir(path.join(profileDir, "icons"), { recursive: true });
        await writeFile(path.join(profileDir, "product.json"), await readFile(path.join(popHarnessDir, "product.json")));
        const result = await run(process.execPath, [
            iconsPath,
            path.join(popHarnessDir, "icons", "icon.png"),
            path.join(profileDir, "icons"),
        ]);
        expect(result.code).toBe(0);
        const check = await run(process.execPath, [productCheckPath, profileDir]);
        expect(check.code).toBe(0);
    });

    it("rejects missing arguments and unreadable sources", async () => {
        const noArgs = await run(process.execPath, [iconsPath]);
        expect(noArgs.code).toBe(1);
        expect(noArgs.stderr).toContain("usage: icons.mjs");
        const missing = await run(process.execPath, [iconsPath, path.join(tmpdir(), "poph-desktop-missing.svg"), await tempDir("icons-missing")]);
        expect(missing.code).toBe(1);
        expect(missing.stderr).toContain("error:");
    });
});

describe("electron-builder.config.mjs", () => {
    it("builds the complete configuration for the POP Harness profile", async () => {
        const { result, config } = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: popHarnessDir });
        expect(result.code).toBe(0);
        expect(config).not.toBeNull();
        if (config === null) {
            return;
        }
        expect(config.appId).toBe("io.github.vallewillian-source.popharness");
        expect(config.productName).toBe("POP Harness");
        expect(config.executableName).toBe("pop-harness");
        expect(config.extraMetadata).toEqual({
            name: "pop-harness",
            productName: "POP Harness",
            desktopName: "pop-harness.desktop",
            homepage: "https://github.com/vallewillian-source/pop-harness",
        });
        expect(config.extraResources).toEqual(expectedExtraResources(popHarnessDir));
        for (const resource of config.extraResources) {
            expect(existsSync(resource.from)).toBe(true);
        }
        expect(config.files).toEqual(["out/**", "package.json"]);
        expect(config.asar).toBe(true);
        expect(config.directories.output).toBe(path.join(desktopDir, "release", "pop-harness"));
        expect(config.directories.buildResources).toBe(path.join(desktopDir, "build"));
        expect(config.electronFuses).toEqual(EXPECTED_FUSES);
        expect(Object.keys(config.electronFuses).sort()).toEqual(Object.keys(EXPECTED_FUSES).sort());
        expect(config.publish).toBeNull();
        expect(config.linux.target).toEqual([
            { target: "AppImage", arch: ["x64"] },
            { target: "rpm", arch: ["x64"] },
            { target: "deb", arch: ["x64"] },
        ]);
        expect(config.linux.category).toBe("Network");
        expect(config.linux.executableName).toBe("pop-harness");
        expect(config.linux.icon).toBe(path.join(popHarnessDir, "icons", "icon.png"));
        expect(existsSync(config.linux.icon)).toBe(true);
        expect(config.linux.syncDesktopName).toBe(true);
        expect(config.linux.executableArgs).toEqual([]);
        expect(config.linux.desktop.entry).toEqual({
            Name: "POP Harness",
            Comment: "Desktop app for the POP Harness Console",
            StartupWMClass: "pop-harness",
        });
        expect(config.mac.target).toEqual([
            { target: "dmg", arch: ["arm64"] },
            { target: "zip", arch: ["arm64"] },
        ]);
        expect(config.mac.icon).toBe(path.join(popHarnessDir, "icons", "icon.icns"));
        expect(existsSync(config.mac.icon)).toBe(true);
        expect(config.mac.hardenedRuntime).toBe(true);
        expect(config.mac.entitlements).toBe(entitlementsPath);
        expect(config.mac.entitlementsInherit).toBe(entitlementsPath);
        expect(existsSync(config.mac.entitlements)).toBe(true);
        expect(config.mac.notarize).toBe(false);
        expect(config.mac.identity).toBe("-");
        expect(config.win.target).toEqual([{ target: "nsis", arch: ["x64"] }]);
        expect(config.win.appId).toBe("io.github.vallewillian-source.popharness");
        expect(config.win.icon).toBe(path.join(popHarnessDir, "icons", "icon.ico"));
        expect(existsSync(config.win.icon)).toBe(true);
        expect(Object.keys(config.win).sort()).toEqual(["appId", "icon", "target"]);
        expect(config.nsis).toEqual({
            oneClick: false,
            perMachine: false,
            allowToChangeInstallationDirectory: true,
        });
    });

    it("builds configuration for the test-fixed profile", async () => {
        const { result, config } = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: testFixedDir });
        expect(result.code).toBe(0);
        expect(config).not.toBeNull();
        if (config === null) {
            return;
        }
        expect(config.appId).toBe("io.github.vallewillian-source.pop-harness-test-fixed");
        expect(config.productName).toBe("Test Fixed");
        expect(config.executableName).toBe("test-fixed");
        expect(config.extraMetadata).toEqual({
            name: "test-fixed",
            productName: "Test Fixed",
            desktopName: "test-fixed.desktop",
            homepage: "https://github.com/vallewillian-source/pop-harness",
        });
        expect(config.extraResources).toEqual(expectedExtraResources(testFixedDir));
        for (const resource of config.extraResources) {
            expect(existsSync(resource.from)).toBe(true);
        }
        expect(config.files).toEqual(["out/**", "package.json"]);
        expect(config.asar).toBe(true);
        expect(config.electronFuses).toEqual(EXPECTED_FUSES);
        expect(Object.keys(config.electronFuses).sort()).toEqual(Object.keys(EXPECTED_FUSES).sort());
        expect(config.publish).toBeNull();
        expect(config.directories.output).toBe(path.join(desktopDir, "release", "test-fixed"));
        expect(config.linux.target).toEqual(["AppImage", "rpm", "deb"]);
        expect(config.linux.category).toBe("Utility");
        expect(config.linux.executableName).toBe("test-fixed");
        expect(config.linux.icon).toBe(path.join(testFixedDir, "icons", "icon.png"));
        expect(existsSync(config.linux.icon)).toBe(true);
        expect(config.linux.syncDesktopName).toBe(true);
        expect(config.linux.executableArgs).toEqual([]);
        expect(config.linux.desktop.entry).toEqual({
            Name: "Test Fixed",
            Comment: "Fixed-mode test profile for the desktop smoke harness",
            StartupWMClass: "test-fixed",
        });
        expect(config.mac.target).toEqual([
            { target: "dmg", arch: ["x64", "arm64"] },
            { target: "zip", arch: ["x64", "arm64"] },
        ]);
        expect(config.mac.icon).toBe(path.join(testFixedDir, "icons", "icon.icns"));
        expect(existsSync(config.mac.icon)).toBe(true);
        expect(config.mac.hardenedRuntime).toBe(true);
        expect(config.mac.entitlements).toBe(entitlementsPath);
        expect(config.mac.entitlementsInherit).toBe(entitlementsPath);
        expect(config.mac.notarize).toBe(false);
        expect(config.mac.identity).toBeNull();
        expect(config.win.target).toEqual([{ target: "nsis", arch: ["x64", "arm64"] }]);
        expect(config.win.appId).toBe("io.github.vallewillian-source.pop-harness-test-fixed");
        expect(config.win.icon).toBe(path.join(testFixedDir, "icons", "icon.ico"));
        expect(existsSync(config.win.icon)).toBe(true);
        expect(config.nsis).toEqual({
            oneClick: false,
            perMachine: false,
            allowToChangeInstallationDirectory: true,
        });
    });

    it("honours POP_DESKTOP_OUTPUT", async () => {
        const outputDir = path.join(await tempDir("output"), "nested", "release");
        const { result, config } = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            POP_DESKTOP_OUTPUT: outputDir,
        });
        expect(result.code).toBe(0);
        expect(config?.directories.output).toBe(outputDir);
    });

    it("enables notarization only when APPLE_TEAM_ID is set and never echoes credentials", async () => {
        const sentinels = ["csc-link-secret-sentinel", "csc-pass-secret-sentinel", "apple-id-secret-sentinel", "apple-pass-secret-sentinel", "win-csc-secret-sentinel"];
        const withoutTeam = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            APPLE_ID: sentinels[2],
            APPLE_APP_SPECIFIC_PASSWORD: sentinels[3],
            CSC_LINK: sentinels[0],
            CSC_KEY_PASSWORD: sentinels[1],
            WIN_CSC_LINK: sentinels[4],
        });
        expect(withoutTeam.result.code).toBe(0);
        expect(withoutTeam.config?.mac.notarize).toBe(false);
        for (const sentinel of sentinels) {
            expect(withoutTeam.result.stdout).not.toContain(sentinel);
            expect(withoutTeam.result.stderr).not.toContain(sentinel);
        }
        const withTeam = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            APPLE_TEAM_ID: "TEAM123456",
            APPLE_ID: sentinels[2],
            APPLE_APP_SPECIFIC_PASSWORD: sentinels[3],
            CSC_LINK: sentinels[0],
            CSC_KEY_PASSWORD: sentinels[1],
            WIN_CSC_LINK: sentinels[4],
        });
        expect(withTeam.result.code).toBe(0);
        expect(withTeam.config?.mac.notarize).toBe(true);
        for (const sentinel of sentinels) {
            expect(withTeam.result.stdout).not.toContain(sentinel);
            expect(withTeam.result.stderr).not.toContain(sentinel);
        }
        expect(withTeam.result.stdout).not.toContain("TEAM123456");
    });

    it("uses ad-hoc signing for local profiles unless CSC_LINK is provided", async () => {
        const secret = "csc-link-secret-sentinel";
        const withoutLink = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: popHarnessDir });
        expect(withoutLink.result.code).toBe(0);
        expect(withoutLink.config?.mac.identity).toBe("-");
        expect(JSON.parse(withoutLink.result.stdout).mac.identity).toBe("-");
        const fixedWithoutLink = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: testFixedDir });
        expect(fixedWithoutLink.result.code).toBe(0);
        expect(fixedWithoutLink.config?.mac.identity).toBeNull();
        const withNameOnly = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            CSC_NAME: "Developer ID Application: Example",
        });
        expect(withNameOnly.result.code).toBe(0);
        expect(withNameOnly.config?.mac.identity).toBe("-");
        const withBlankLink = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: popHarnessDir, CSC_LINK: "   " });
        expect(withBlankLink.result.code).toBe(0);
        expect(withBlankLink.config?.mac.identity).toBe("-");
        const withLink = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: popHarnessDir, CSC_LINK: secret });
        expect(withLink.result.code).toBe(0);
        expect(withLink.config?.mac.identity).toBeUndefined();
        expect(Object.prototype.hasOwnProperty.call(withLink.config?.mac ?? {}, "identity")).toBe(false);
        expect(withLink.result.stdout).not.toContain(secret);
        expect(withLink.result.stderr).not.toContain(secret);
        expect(withLink.result.stdout).not.toContain("Developer ID");
        const windowsSigning = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            WIN_CSC_LINK: secret,
            WIN_CSC_KEY_PASSWORD: "win-pass-secret-sentinel",
            CSC_KEY_PASSWORD: "csc-pass-secret-sentinel",
        });
        expect(windowsSigning.result.code).toBe(0);
        expect(windowsSigning.result.stdout).not.toContain(secret);
        expect(windowsSigning.result.stdout).not.toContain("win-pass-secret-sentinel");
        expect(windowsSigning.result.stdout).not.toContain("csc-pass-secret-sentinel");
        expect(Object.keys(windowsSigning.config?.win ?? {}).sort()).toEqual(["appId", "icon", "target"]);
    });

    it("does not read APPLE_ID or APPLE_APP_SPECIFIC_PASSWORD without APPLE_TEAM_ID", async () => {
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
            "let appleIdRead = false;",
            "let passwordRead = false;",
            `const env = { POP_DESKTOP_PRODUCT: ${JSON.stringify(popHarnessDir)} };`,
            'Object.defineProperty(env, "APPLE_ID", { enumerable: true, get() { appleIdRead = true; return "secret-id"; } });',
            'Object.defineProperty(env, "APPLE_APP_SPECIFIC_PASSWORD", { enumerable: true, get() { passwordRead = true; return "secret-password"; } });',
            "const config = mod.createConfig({ env });",
            "process.stdout.write(JSON.stringify({ notarize: config.mac.notarize, appleIdRead, passwordRead }));",
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], { env: envWith({}) });
        expect(result.code).toBe(0);
        expect(JSON.parse(result.stdout)).toEqual({ notarize: false, appleIdRead: false, passwordRead: false });
    });

    it("requires APPLE_ID and APPLE_APP_SPECIFIC_PASSWORD when APPLE_TEAM_ID is set", async () => {
        const missingId = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            APPLE_TEAM_ID: "TEAM123456",
            APPLE_APP_SPECIFIC_PASSWORD: "secret-password",
        });
        expect(missingId.result.code).not.toBe(0);
        expect(missingId.result.stderr).toContain("APPLE_ID");
        expect(missingId.result.stderr).not.toContain("secret-password");
        const missingPassword = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            APPLE_TEAM_ID: "TEAM123456",
            APPLE_ID: "secret-id",
        });
        expect(missingPassword.result.code).not.toBe(0);
        expect(missingPassword.result.stderr).toContain("APPLE_APP_SPECIFIC_PASSWORD");
        expect(missingPassword.result.stderr).not.toContain("secret-id");
    });

    it("rejects a missing, relative or invalid product profile", async () => {
        const missing = await loadBuilderConfig({});
        expect(missing.result.code).not.toBe(0);
        expect(missing.result.stderr).toContain("POP_DESKTOP_PRODUCT");

        const relative = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: "desktop/products/pop-harness" });
        expect(relative.result.code).not.toBe(0);
        expect(relative.result.stderr).toContain("absolute path");

        const absentDir = path.join(await tempDir("absent"), "does-not-exist");
        const absent = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: absentDir });
        expect(absent.result.code).not.toBe(0);
        expect(absent.result.stderr).toContain("missing_product_json");

        const invalidDir = await tempDir("invalid-profile");
        await writeProfile(invalidDir, profile({ schema: 2 }));
        const invalid = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: invalidDir });
        expect(invalid.result.code).not.toBe(0);
        expect(invalid.result.stderr).toContain("invalid_schema");

        const fixedDir = await tempDir("fixed-without-url");
        await writeProfile(fixedDir, profile({ server: { mode: "fixed" } }));
        const fixed = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: fixedDir });
        expect(fixed.result.code).not.toBe(0);
        expect(fixed.result.stderr).toContain("missing_server_url");

        const unknownDir = await tempDir("unknown-field");
        await writeProfile(unknownDir, profile({ unexpected: "value" }));
        const unknown = await loadBuilderConfig({ POP_DESKTOP_PRODUCT: unknownDir });
        expect(unknown.result.code).not.toBe(0);
        expect(unknown.result.stderr).toContain("unknown_key");
    });
});

describe("AppRun launcher", () => {
    it("builds a fail-closed launcher without any sandbox bypass", async () => {
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
            "process.stdout.write(JSON.stringify({ popHarness: mod.buildAppRunScript(\"pop-harness\"), testFixed: mod.buildAppRunScript(\"test-fixed\") }));",
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], { env: envWith({}) });
        expect(result.code).toBe(0);
        const parsed = JSON.parse(result.stdout) as { popHarness: string; testFixed: string };
        for (const [executable, appRun] of Object.entries({ "pop-harness": parsed.popHarness, "test-fixed": parsed.testFixed })) {
            expect(appRun).not.toContain("--no-sandbox");
            expect(appRun).not.toContain("NO_SANDBOX");
            expect(appRun).toContain("unshare -Ur true");
            expect(appRun).toContain("exit 1");
            expect(appRun).toContain(`BIN="\${APPDIR}/${executable}"`);
            expect(appRun).toContain('exec "$BIN" "$@"');
            const appRunPath = path.join(await tempDir("apprun-syntax"), "AppRun");
            await writeFile(appRunPath, appRun);
            await chmod(appRunPath, 0o755);
            const syntax = await run("bash", ["-n", appRunPath]);
            expect(syntax.code).toBe(0);
        }
    });

    it("writes the launcher through afterPack on Linux only", async () => {
        const linuxOut = await tempDir("afterpack-linux");
        const darwinOut = await tempDir("afterpack-darwin");
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
            'const fs = await import("node:fs");',
            'const fsp = await import("node:fs/promises");',
            "const config = mod.default();",
            'if (typeof config.afterPack !== "function") { throw new Error("afterPack hook is missing"); }',
            `const linuxOut = ${JSON.stringify(linuxOut)};`,
            `const darwinOut = ${JSON.stringify(darwinOut)};`,
            'await config.afterPack({ electronPlatformName: "linux", appOutDir: linuxOut });',
            'await config.afterPack({ electronPlatformName: "darwin", appOutDir: darwinOut });',
            'const appRunPath = linuxOut + "/AppRun";',
            "const stat = await fsp.stat(appRunPath);",
            'const content = await fsp.readFile(appRunPath, "utf8");',
            'process.stdout.write(JSON.stringify({ content, mode: stat.mode & 0o777, darwinExists: fs.existsSync(darwinOut + "/AppRun"), expected: mod.buildAppRunScript("pop-harness") }));',
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], {
            env: envWith({ POP_DESKTOP_PRODUCT: popHarnessDir }),
        });
        expect(result.code).toBe(0);
        const parsed = JSON.parse(result.stdout) as { content: string; mode: number; darwinExists: boolean; expected: string };
        expect(parsed.content).toBe(parsed.expected);
        expect(parsed.content).not.toContain("--no-sandbox");
        expect(parsed.mode).toBe(0o755);
        expect(parsed.darwinExists).toBe(false);
    });
});

describe("entitlements.mac.plist", () => {
    it("declares only the hardened runtime entitlements Electron needs", async () => {
        const content = await readFile(entitlementsPath, "utf8");
        const keys = [...content.matchAll(/<key>([^<]+)<\/key>/g)].map((match) => match[1]);
        expect(keys).toEqual([
            "com.apple.security.cs.allow-jit",
            "com.apple.security.cs.allow-unsigned-executable-memory",
            "com.apple.security.cs.disable-library-validation",
        ]);
        expect(content).toContain("<true/>");
        expect(content).not.toContain("<false/>");
        expect(content).not.toContain("app-sandbox");
        expect(content).not.toContain("allow-dyld-environment-variables");
    });
});

describe("server binary formats", () => {
    async function detectFormats(buffers: Record<string, Buffer>): Promise<Record<string, string | null>> {
        const payload = Object.fromEntries(
            Object.entries(buffers).map(([name, buffer]) => [name, [...buffer]]),
        );
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
            `const payload = JSON.parse(process.env.FORMAT_CASES);`,
            `const detected = {};`,
            `for (const [name, bytes] of Object.entries(payload)) { detected[name] = mod.detectBinaryFormat(Buffer.from(bytes)); }`,
            `process.stdout.write(JSON.stringify(detected));`,
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], {
            env: envWith({ FORMAT_CASES: JSON.stringify(payload) }),
        });
        expect(result.code).toBe(0);
        return JSON.parse(result.stdout) as Record<string, string | null>;
    }

    it("detects ELF, Mach-O and PE formats with their machine types", async () => {
        const detected = await detectFormats({
            elfX64: elfBuffer(),
            elfArm: elfBuffer(0xb7),
            machoArm: machoBuffer(),
            machoX64: machoBuffer(0x01000007),
            peX64: peBuffer(),
            peArm: peBuffer(0xaa64),
            peX86: peBuffer(0x014c),
            text: Buffer.from("not a binary at all, just text padding........"),
            empty: Buffer.alloc(0),
        });
        expect(detected).toEqual({
            elfX64: "elf-x86-64",
            elfArm: "elf-aarch64",
            machoArm: "mach-o-arm64",
            machoX64: "mach-o-x86-64",
            peX64: "pe32plus-x64",
            peArm: "pe32plus-arm64",
            peX86: "pe-x86",
            text: null,
            empty: null,
        });
    });

    it("maps each platform to exactly one expected server binary format", async () => {
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(configPath).href)});`,
            `process.stdout.write(JSON.stringify({ linux: mod.expectedBinaryFormat("linux"), mac: mod.expectedBinaryFormat("mac"), win: mod.expectedBinaryFormat("win"), winNames: mod.serverBinaryNames("win"), linuxNames: mod.serverBinaryNames("linux") }));`,
        ].join("\n");
        const result = await run(process.execPath, ["--input-type=module", "-e", script], {
            env: envWith({}),
        });
        expect(result.code).toBe(0);
        expect(JSON.parse(result.stdout)).toEqual({
            linux: "elf-x86-64",
            mac: "mach-o-arm64",
            win: "pe32plus-x64",
            winNames: ["poph.exe", "poph-extractor.exe"],
            linuxNames: ["poph", "poph-extractor"],
        });
    });
});

describe("server-bin-check.mjs", () => {
    it("accepts binaries matching the build platform for linux, mac and win", async () => {
        const cases: Array<{ platform: string; buffer: Buffer; format: string }> = [
            { platform: "linux", buffer: elfBuffer(), format: "elf-x86-64" },
            { platform: "mac", buffer: machoBuffer(), format: "mach-o-arm64" },
            { platform: "win", buffer: peBuffer(), format: "pe32plus-x64" },
        ];
        for (const entry of cases) {
            const dir = await tempDir(`server-bin-${entry.platform}`);
            await writeServerBin(dir, {
                [serverBinName("poph", entry.platform)]: entry.buffer,
                [serverBinName("poph-extractor", entry.platform)]: entry.buffer,
            });
            const result = await run(process.execPath, [serverBinCheckPath, dir, entry.platform]);
            expect(result.code).toBe(0);
            expect(result.stdout).toContain(`format=${entry.format}`);
            expect(result.stdout).toContain(serverBinName("poph", entry.platform));
            expect(result.stdout).toContain(serverBinName("poph-extractor", entry.platform));
        }
    });

    it("rejects binaries from another platform or architecture", async () => {
        const elfDir = await tempDir("server-bin-elf-for-mac");
        await writeServerBin(elfDir, { poph: elfBuffer(), "poph-extractor": elfBuffer() });
        const elfForMac = await run(process.execPath, [serverBinCheckPath, elfDir, "mac"]);
        expect(elfForMac.code).toBe(1);
        expect(elfForMac.stderr).toContain("expected mach-o-arm64, found elf-x86-64");

        const armDir = await tempDir("server-bin-arm-elf");
        await writeServerBin(armDir, { poph: elfBuffer(0xb7), "poph-extractor": elfBuffer(0xb7) });
        const armElf = await run(process.execPath, [serverBinCheckPath, armDir, "linux"]);
        expect(armElf.code).toBe(1);
        expect(armElf.stderr).toContain("expected elf-x86-64, found elf-aarch64");

        const peDir = await tempDir("server-bin-pe-arm");
        await writeServerBin(peDir, { "poph.exe": peBuffer(0xaa64), "poph-extractor.exe": peBuffer(0xaa64) });
        const peArm = await run(process.execPath, [serverBinCheckPath, peDir, "win"]);
        expect(peArm.code).toBe(1);
        expect(peArm.stderr).toContain("expected pe32plus-x64, found pe32plus-arm64");

        const textDir = await tempDir("server-bin-text");
        const text = Buffer.from("plain text, not a binary........................");
        await writeServerBin(textDir, { poph: text, "poph-extractor": text });
        const textResult = await run(process.execPath, [serverBinCheckPath, textDir, "linux"]);
        expect(textResult.code).toBe(1);
        expect(textResult.stderr).toContain("found unknown");
    });

    it("rejects a directory missing either binary", async () => {
        const dir = await tempDir("server-bin-missing-extractor");
        await writeServerBin(dir, { poph: elfBuffer() });
        const result = await run(process.execPath, [serverBinCheckPath, dir, "linux"]);
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("server binary not found");
        expect(result.stderr).toContain("poph-extractor");
        const noArgs = await run(process.execPath, [serverBinCheckPath]);
        expect(noArgs.code).toBe(1);
        expect(noArgs.stderr).toContain("usage: server-bin-check.mjs");
    });
});

describe("server binaries in the builder configuration", () => {
    it("copies server binaries to server/ for local profiles", async () => {
        const dir = await tempDir("config-server-bin");
        await writeServerBin(dir, { poph: elfBuffer(), "poph-extractor": elfBuffer() });
        const { result, config } = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            POP_DESKTOP_SERVER_BIN: dir,
            POP_DESKTOP_SERVER_PLATFORM: "linux",
        });
        expect(result.code).toBe(0);
        expect(config?.extraResources.slice(-2)).toEqual([
            { from: path.join(dir, "poph"), to: "server/poph" },
            { from: path.join(dir, "poph-extractor"), to: "server/poph-extractor" },
        ]);
    });

    it("refuses server binaries for profiles without server.local", async () => {
        const dir = await tempDir("config-server-bin-fixed");
        await writeServerBin(dir, { poph: elfBuffer(), "poph-extractor": elfBuffer() });
        const { result, config } = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: testFixedDir,
            POP_DESKTOP_SERVER_BIN: dir,
            POP_DESKTOP_SERVER_PLATFORM: "linux",
        });
        expect(result.code).not.toBe(0);
        expect(result.stderr).toContain("--server-bin is refused");
        expect(config).toBeNull();
    });

    it("rejects server binaries that do not match the build platform", async () => {
        const dir = await tempDir("config-server-bin-wrong-format");
        await writeServerBin(dir, { poph: machoBuffer(), "poph-extractor": machoBuffer() });
        const { result, config } = await loadBuilderConfig({
            POP_DESKTOP_PRODUCT: popHarnessDir,
            POP_DESKTOP_SERVER_BIN: dir,
            POP_DESKTOP_SERVER_PLATFORM: "linux",
        });
        expect(result.code).not.toBe(0);
        expect(result.stderr).toContain("expected elf-x86-64, found mach-o-arm64");
        expect(config).toBeNull();
    });
});

describe("build.sh", () => {
    function hostPlatform(): string {
        if (process.platform === "linux") {
            return "linux";
        }
        if (process.platform === "darwin") {
            return "mac";
        }
        return "win";
    }

    function foreignFlag(): string {
        return hostPlatform() === "win" ? "--mac" : "--win";
    }

    it("parses as valid bash and documents its options", async () => {
        const syntax = await run("bash", ["-n", buildScriptPath]);
        expect(syntax.code).toBe(0);
        const help = await run("bash", [buildScriptPath, "--help"]);
        expect(help.code).toBe(0);
        expect(help.stdout).toContain("--product");
        expect(help.stdout).toContain("--allow-cross");
        expect(help.stdout).toContain("refused unless --dir or --allow-cross");
        expect(help.stdout).toContain("Nothing is published");
        expect(help.stdout).toContain("AppImage");
        expect(help.stdout).toContain("--server-bin");
        expect(help.stdout).toContain("server.local = true");
    });

    it("refuses a foreign target without --dir or --allow-cross", async () => {
        for (const product of ["desktop/products/pop-harness", "desktop/products/test-fixed"]) {
            const result = await run("bash", [buildScriptPath, "--product", product, foreignFlag()], {
                cwd: repoRoot,
                env: envWith({}),
            });
            expect(result.code).toBe(3);
            expect(result.stderr).toContain("is refused without --dir or --allow-cross");
            expect(result.stdout).not.toContain("build:app");
        }
    });

    it("rejects missing products and unknown arguments", async () => {
        const missing = await run("bash", [buildScriptPath], { env: envWith({}) });
        expect(missing.code).toBe(2);
        expect(missing.stderr).toContain("--product <dir> is required");
        const unknown = await run("bash", [buildScriptPath, "--product", "desktop/products/pop-harness", "--bogus"], {
            env: envWith({}),
        });
        expect(unknown.code).toBe(2);
        expect(unknown.stderr).toContain("unknown argument: --bogus");
        const noProduct = await run("bash", [buildScriptPath, "--product", path.join(desktopDir, "no-such-product")], {
            env: envWith({}),
        });
        expect(noProduct.code).toBe(2);
        expect(noProduct.stderr).toContain("product profile directory not found");
        const twoTargets = await run(
            "bash",
            [buildScriptPath, "--product", "desktop/products/pop-harness", "--linux", "--win"],
            { env: envWith({}) },
        );
        expect(twoTargets.code).toBe(2);
        expect(twoTargets.stderr).toContain("only one target may be selected");
    });

    it("requires --server-bin for a profile with server.local = true", async () => {
        const result = await run(
            "bash",
            [buildScriptPath, "--product", "desktop/products/pop-harness", `--${hostPlatform()}`, "--dir"],
            { cwd: repoRoot, env: envWith({}) },
        );
        expect(result.code).toBe(2);
        expect(result.stderr).toContain("--server-bin <dir> is required when the profile has server.local = true");
        expect(result.stdout).not.toContain("build:app");
    });

    it("refuses --server-bin for a profile without server.local", async () => {
        const dir = await tempDir("build-server-bin-refused");
        const result = await run(
            "bash",
            [
                buildScriptPath,
                "--product",
                "desktop/products/test-fixed",
                `--${hostPlatform()}`,
                "--dir",
                "--server-bin",
                dir,
            ],
            { cwd: repoRoot, env: envWith({}) },
        );
        expect(result.code).toBe(2);
        expect(result.stderr).toContain("--server-bin is refused for profiles without server.local = true");
        expect(result.stdout).not.toContain("build:app");
    });

    it("rejects a missing --server-bin directory before building", async () => {
        const missingDir = path.join(await tempDir("build-server-bin-missing-parent"), "no-such-dir");
        const result = await run(
            "bash",
            [
                buildScriptPath,
                "--product",
                "desktop/products/pop-harness",
                `--${hostPlatform()}`,
                "--dir",
                "--server-bin",
                missingDir,
            ],
            { cwd: repoRoot, env: envWith({}) },
        );
        expect(result.code).toBe(2);
        expect(result.stderr).toContain("server-bin directory not found");
        expect(result.stdout).not.toContain("build:app");
    });

    it("rejects server binaries that do not match the build platform before building", async () => {
        const platform = hostPlatform();
        const dir = await tempDir("build-server-bin-wrong-format");
        const text = Buffer.from("plain text, not a binary........................");
        await writeServerBin(dir, {
            [serverBinName("poph", platform)]: text,
            [serverBinName("poph-extractor", platform)]: text,
        });
        const result = await run(
            "bash",
            [
                buildScriptPath,
                "--product",
                "desktop/products/pop-harness",
                `--${platform}`,
                "--dir",
                "--server-bin",
                dir,
            ],
            { cwd: repoRoot, env: envWith({}) },
        );
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("server binary format mismatch");
        expect(result.stdout).not.toContain("build:app");
    });

    it("rejects an incomplete --server-bin directory before building", async () => {
        const platform = hostPlatform();
        const dir = await tempDir("build-server-bin-incomplete");
        const buffer = platform === "linux" ? elfBuffer() : platform === "mac" ? machoBuffer() : peBuffer();
        await writeServerBin(dir, { [serverBinName("poph", platform)]: buffer });
        const result = await run(
            "bash",
            [
                buildScriptPath,
                "--product",
                "desktop/products/pop-harness",
                `--${platform}`,
                "--dir",
                "--server-bin",
                dir,
            ],
            { cwd: repoRoot, env: envWith({}) },
        );
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("server binary not found");
        expect(result.stderr).toContain("poph-extractor");
        expect(result.stdout).not.toContain("build:app");
    });

    it("rejects an invalid profile before building", async () => {
        const dir = await tempDir("build-invalid-profile");
        await writeProfile(dir, profile({ schema: 2 }));
        const result = await run("bash", [buildScriptPath, "--product", dir, "--linux"], {
            env: envWith({}),
        });
        expect(result.code).toBe(1);
        expect(result.stderr).toContain("invalid_schema");
        expect(result.stdout).not.toContain("build:app");
    });
});
