#!/usr/bin/env node
import { closeSync, existsSync, openSync, readSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const SERVER_BIN_NAMES = ["poph", "poph-extractor"];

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

function main(argv) {
    if (argv.length !== 2) {
        process.stderr.write("usage: server-bin-check.mjs <server-bin-dir> <linux|mac|win>\n");
        return 1;
    }
    const [dir, platform] = argv;
    let binaries;
    try {
        binaries = validateServerBinDir(dir, platform);
    } catch (error) {
        process.stderr.write(`error: ${error.message}\n`);
        return 1;
    }
    for (const binary of binaries) {
        process.stdout.write(`server-binary ${binary.name} format=${binary.format} path=${binary.path}\n`);
    }
    return 0;
}

const invokedPath = process.argv[1] === undefined ? null : path.resolve(process.argv[1]);
if (invokedPath !== null && invokedPath === fileURLToPath(import.meta.url)) {
    process.exitCode = main(process.argv.slice(2));
}
