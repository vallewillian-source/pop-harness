import { execFile } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { afterAll, describe, expect, it } from "vitest";
import { validateProductProfile, type ProductProfile } from "./product";

const execFileAsync = promisify(execFile);

const desktopDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const repoRoot = path.resolve(desktopDir, "..");
const productCheckPath = path.join(desktopDir, "scripts", "product-check.mjs");
const iconsPath = path.join(desktopDir, "scripts", "icons.mjs");
const serverBinCheckPath = path.join(desktopDir, "scripts", "server-bin-check.mjs");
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

function envWith(overrides: Record<string, string | undefined>): NodeJS.ProcessEnv {
    const env: NodeJS.ProcessEnv = { ...process.env };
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

describe("server binary formats", () => {
    async function detectFormats(buffers: Record<string, Buffer>): Promise<Record<string, string | null>> {
        const payload = Object.fromEntries(
            Object.entries(buffers).map(([name, buffer]) => [name, [...buffer]]),
        );
        const script = [
            `const mod = await import(${JSON.stringify(pathToFileURL(serverBinCheckPath).href)});`,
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
            `const mod = await import(${JSON.stringify(pathToFileURL(serverBinCheckPath).href)});`,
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
