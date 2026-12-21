#!/usr/bin/env node
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import sharp from "sharp";

export const PNG_SIZES = [1024, 512];

export const TRAY_PNG_SIZE = 32;

export const ICO_SIZES = [16, 24, 32, 48, 64, 128, 256];

export const ICNS_ENTRIES = [
    { type: "icp4", size: 16 },
    { type: "icp5", size: 32 },
    { type: "icp6", size: 64 },
    { type: "ic07", size: 128 },
    { type: "ic08", size: 256 },
    { type: "ic09", size: 512 },
    { type: "ic10", size: 1024 },
    { type: "ic11", size: 32 },
    { type: "ic12", size: 64 },
    { type: "ic13", size: 256 },
    { type: "ic14", size: 512 },
];

const TRANSPARENT = { r: 0, g: 0, b: 0, alpha: 0 };

async function buildMaster(inputBuffer) {
    const metadata = await sharp(inputBuffer).metadata();
    if (metadata.format === "svg") {
        const intrinsicWidth = metadata.width && metadata.width > 0 ? metadata.width : 1024;
        const density = Math.max(72, Math.ceil((1024 / intrinsicWidth) * 72));
        return sharp(inputBuffer, { density })
            .resize(1024, 1024, { fit: "contain", background: TRANSPARENT, kernel: "lanczos3" })
            .png()
            .toBuffer();
    }
    return sharp(inputBuffer)
        .resize(1024, 1024, { fit: "contain", background: TRANSPARENT, kernel: "lanczos3" })
        .png()
        .toBuffer();
}

async function renderPng(master, size) {
    return sharp(master)
        .resize(size, size, { fit: "fill", kernel: "lanczos3" })
        .png({ compressionLevel: 9, adaptiveFiltering: false })
        .toBuffer();
}

async function renderRaw(master, size) {
    const result = await sharp(master).resize(size, size, { fit: "fill", kernel: "lanczos3" }).ensureAlpha().raw().toBuffer({ resolveWithObject: true });
    if (result.info.channels !== 4 || result.data.length !== size * size * 4) {
        throw new Error(`unexpected raster layout for ${size}x${size}`);
    }
    return result.data;
}

export function encodeDibEntry(rgba, size) {
    const header = Buffer.alloc(40);
    const xorSize = size * size * 4;
    const andRowBytes = Math.ceil(size / 32) * 4;
    const andSize = andRowBytes * size;
    header.writeUInt32LE(40, 0);
    header.writeInt32LE(size, 4);
    header.writeInt32LE(size * 2, 8);
    header.writeUInt16LE(1, 12);
    header.writeUInt16LE(32, 14);
    header.writeUInt32LE(0, 16);
    header.writeUInt32LE(xorSize + andSize, 20);
    header.writeInt32LE(0, 24);
    header.writeInt32LE(0, 28);
    header.writeUInt32LE(0, 32);
    header.writeUInt32LE(0, 36);
    const xor = Buffer.alloc(xorSize);
    const and = Buffer.alloc(andSize);
    for (let row = 0; row < size; row += 1) {
        const sourceRow = size - 1 - row;
        for (let column = 0; column < size; column += 1) {
            const sourceIndex = (sourceRow * size + column) * 4;
            const targetIndex = row * size * 4 + column * 4;
            xor[targetIndex] = rgba[sourceIndex + 2];
            xor[targetIndex + 1] = rgba[sourceIndex + 1];
            xor[targetIndex + 2] = rgba[sourceIndex];
            xor[targetIndex + 3] = rgba[sourceIndex + 3];
            if (rgba[sourceIndex + 3] === 0) {
                and[row * andRowBytes + (column >> 3)] |= 0x80 >> (column & 7);
            }
        }
    }
    return Buffer.concat([header, xor, and]);
}

export function buildIco(entries) {
    const count = entries.length;
    const directory = Buffer.alloc(6 + count * 16);
    directory.writeUInt16LE(0, 0);
    directory.writeUInt16LE(1, 2);
    directory.writeUInt16LE(count, 4);
    let offset = directory.length;
    const payloads = [];
    for (let index = 0; index < count; index += 1) {
        const entry = entries[index];
        const size = entry.size;
        const data = entry.data;
        const record = 6 + index * 16;
        directory.writeUInt8(size === 256 ? 0 : size, record);
        directory.writeUInt8(size === 256 ? 0 : size, record + 1);
        directory.writeUInt8(0, record + 2);
        directory.writeUInt8(0, record + 3);
        directory.writeUInt16LE(1, record + 4);
        directory.writeUInt16LE(32, record + 6);
        directory.writeUInt32LE(data.length, record + 8);
        directory.writeUInt32LE(offset, record + 12);
        offset += data.length;
        payloads.push(data);
    }
    return Buffer.concat([directory, ...payloads]);
}

export function buildIcns(entries) {
    const records = [];
    for (const entry of entries) {
        const header = Buffer.alloc(8);
        header.write(entry.type, 0, 4, "latin1");
        header.writeUInt32BE(entry.data.length + 8, 4);
        records.push(header, entry.data);
    }
    const body = Buffer.concat(records);
    const header = Buffer.alloc(8);
    header.write("icns", 0, 4, "latin1");
    header.writeUInt32BE(body.length + 8, 4);
    return Buffer.concat([header, body]);
}

export async function generateIcons(inputPath, outputDir) {
    const source = await readFile(inputPath);
    const master = await buildMaster(source);
    const pngBySize = new Map();
    for (const size of new Set([...PNG_SIZES, TRAY_PNG_SIZE, ...ICO_SIZES, ...ICNS_ENTRIES.map((entry) => entry.size)])) {
        pngBySize.set(size, await renderPng(master, size));
    }
    const icoEntries = [];
    for (const size of ICO_SIZES) {
        if (size === 256) {
            icoEntries.push({ size, data: pngBySize.get(size) });
        } else {
            const rgba = await renderRaw(master, size);
            icoEntries.push({ size, data: encodeDibEntry(rgba, size) });
        }
    }
    const icnsEntries = ICNS_ENTRIES.map((entry) => ({ type: entry.type, data: pngBySize.get(entry.size) }));
    await mkdir(outputDir, { recursive: true });
    const written = [
        ["icon.png", pngBySize.get(1024)],
        ["icon-512.png", pngBySize.get(512)],
        ["tray.png", pngBySize.get(TRAY_PNG_SIZE)],
        ["icon.ico", buildIco(icoEntries)],
        ["icon.icns", buildIcns(icnsEntries)],
    ];
    for (const [name, data] of written) {
        await writeFile(path.join(outputDir, name), data);
    }
    return written.map(([name]) => name);
}

function usage() {
    return "usage: icons.mjs <svg-or-png> <out-dir>";
}

async function main(argv) {
    if (argv.length !== 2) {
        process.stderr.write(`${usage()}\n`);
        return 1;
    }
    const [inputPath, outputDir] = argv;
    await generateIcons(inputPath, outputDir);
    process.stdout.write(`icon.png 1024x1024\nicon-512.png 512x512\ntray.png ${TRAY_PNG_SIZE}x${TRAY_PNG_SIZE}\nicon.ico ${ICO_SIZES.join(",")}\nicon.icns ${ICNS_ENTRIES.map((entry) => entry.size).join(",")}\n`);
    return 0;
}

const invokedPath = process.argv[1] === undefined ? null : path.resolve(process.argv[1]);
if (invokedPath !== null && invokedPath === fileURLToPath(import.meta.url)) {
    main(process.argv.slice(2)).then(
        (code) => {
            process.exitCode = code;
        },
        (error) => {
            process.stderr.write(`error: ${error.message}\n`);
            process.exitCode = 1;
        },
    );
}
