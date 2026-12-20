#!/usr/bin/env node
import { readFileSync } from "node:fs";
import { readFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

export const PRODUCT_PROFILE_SCHEMA = 1;

export const ICO_SIZES = [16, 24, 32, 48, 64, 128, 256];

export const ICNS_REQUIRED_TYPES = {
    icp4: 16,
    icp5: 32,
    icp6: 64,
    ic07: 128,
    ic08: 256,
    ic09: 512,
    ic10: 1024,
};

const ICNS_TYPE_SIZES = {
    ...ICNS_REQUIRED_TYPES,
    ic11: 32,
    ic12: 64,
    ic13: 256,
    ic14: 512,
};

const ROOT_KEYS = [
    "schema",
    "id",
    "appId",
    "productName",
    "executableName",
    "description",
    "linuxCategory",
    "server",
];

const ROOT_KEY_SET = new Set(ROOT_KEYS);

const ID_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

const APP_ID_PATTERN = /^[A-Za-z](?:[A-Za-z0-9-]*[A-Za-z0-9])?(?:\.[A-Za-z](?:[A-Za-z0-9-]*[A-Za-z0-9])?)+$/;

const EXECUTABLE_NAME_PATTERN = /^[a-z0-9-]+$/;

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function isRecord(value) {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasKey(record, key) {
    return Object.prototype.hasOwnProperty.call(record, key);
}

export function isHttpOrigin(value) {
    if (typeof value !== "string") {
        return false;
    }
    if (value.length === 0 || value !== value.trim()) {
        return false;
    }
    if (value.includes("?") || value.includes("#")) {
        return false;
    }
    let parsed;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    if (parsed.hostname === "") {
        return false;
    }
    return value === parsed.origin;
}

function validateServer(value, errors) {
    if (!isRecord(value)) {
        errors.push({ code: "invalid_server", field: "server", message: "server must be an object" });
        return;
    }
    const mode = value["mode"];
    if (mode !== "prompt" && mode !== "fixed") {
        errors.push({
            code: "invalid_server_mode",
            field: "server.mode",
            message: 'server.mode must be "prompt" or "fixed"',
        });
        for (const key of Object.keys(value).sort()) {
            if (key !== "mode") {
                errors.push({ code: "unknown_server_key", field: `server.${key}`, message: `unknown server key: ${key}` });
            }
        }
        return;
    }
    const allowed = mode === "prompt" ? new Set(["mode", "local"]) : new Set(["mode", "url"]);
    for (const key of Object.keys(value).sort()) {
        if (!allowed.has(key)) {
            errors.push({ code: "unknown_server_key", field: `server.${key}`, message: `unknown server key: ${key}` });
        }
    }
    if (mode === "prompt" && hasKey(value, "local") && typeof value["local"] !== "boolean") {
        errors.push({
            code: "invalid_server_local",
            field: "server.local",
            message: "server.local must be a boolean",
        });
    }
    if (mode === "fixed") {
        if (!hasKey(value, "url") || value["url"] === undefined) {
            errors.push({ code: "missing_server_url", field: "server.url", message: "fixed server requires a url" });
            return;
        }
        const url = value["url"];
        if (typeof url !== "string" || !isHttpOrigin(url)) {
            errors.push({
                code: "invalid_server_url",
                field: "server.url",
                message: "server.url must be an http(s) origin without path, query, fragment or credentials",
            });
        }
    }
}

export function validateProductProfile(input) {
    if (!isRecord(input)) {
        return {
            ok: false,
            errors: [{ code: "not_object", field: "", message: "product profile must be a JSON object" }],
        };
    }
    const errors = [];
    for (const key of Object.keys(input).sort()) {
        if (!ROOT_KEY_SET.has(key)) {
            errors.push({ code: "unknown_key", field: key, message: `unknown key: ${key}` });
        }
    }
    const requireKey = (key) => {
        if (!hasKey(input, key) || input[key] === undefined) {
            errors.push({ code: "missing_key", field: key, message: `missing required key: ${key}` });
            return false;
        }
        return true;
    };
    if (requireKey("schema")) {
        if (input["schema"] !== PRODUCT_PROFILE_SCHEMA) {
            errors.push({ code: "invalid_schema", field: "schema", message: "schema must be 1" });
        }
    }
    if (requireKey("id")) {
        const id = input["id"];
        if (typeof id !== "string" || !ID_PATTERN.test(id)) {
            errors.push({ code: "invalid_id", field: "id", message: "id must be kebab-case" });
        }
    }
    if (requireKey("appId")) {
        const appId = input["appId"];
        if (typeof appId !== "string" || !APP_ID_PATTERN.test(appId)) {
            errors.push({ code: "invalid_app_id", field: "appId", message: "appId must be reverse-DNS" });
        }
    }
    if (requireKey("productName")) {
        const productName = input["productName"];
        if (typeof productName !== "string" || productName.trim().length === 0) {
            errors.push({ code: "invalid_product_name", field: "productName", message: "productName must be a non-empty string" });
        }
    }
    if (requireKey("executableName")) {
        const executableName = input["executableName"];
        if (typeof executableName !== "string" || !EXECUTABLE_NAME_PATTERN.test(executableName)) {
            errors.push({
                code: "invalid_executable_name",
                field: "executableName",
                message: "executableName must match [a-z0-9-]+",
            });
        }
    }
    if (requireKey("description")) {
        if (typeof input["description"] !== "string") {
            errors.push({ code: "invalid_description", field: "description", message: "description must be a string" });
        }
    }
    if (requireKey("linuxCategory")) {
        if (typeof input["linuxCategory"] !== "string") {
            errors.push({ code: "invalid_linux_category", field: "linuxCategory", message: "linuxCategory must be a string" });
        }
    }
    if (requireKey("server")) {
        validateServer(input["server"], errors);
    }
    if (errors.length > 0) {
        return { ok: false, errors };
    }
    return { ok: true, profile: input };
}

const CRC32_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let index = 0; index < 256; index += 1) {
        let value = index;
        for (let bit = 0; bit < 8; bit += 1) {
            value = (value & 1) === 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
        }
        table[index] = value >>> 0;
    }
    return table;
})();

function crc32(buffer) {
    let crc = 0xffffffff;
    for (let index = 0; index < buffer.length; index += 1) {
        const byte = buffer.readUInt8(index);
        crc = CRC32_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
    }
    return (crc ^ 0xffffffff) >>> 0;
}

export function parsePngSize(buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 33) {
        return null;
    }
    if (!buffer.subarray(0, 8).equals(PNG_SIGNATURE)) {
        return null;
    }
    let offset = 8;
    let dimensions = null;
    let sawEnd = false;
    while (offset + 12 <= buffer.length) {
        const length = buffer.readUInt32BE(offset);
        const type = buffer.toString("latin1", offset + 4, offset + 8);
        const dataEnd = offset + 8 + length;
        const chunkEnd = dataEnd + 4;
        if (dataEnd < offset || chunkEnd > buffer.length) {
            return null;
        }
        const expectedCrc = buffer.readUInt32BE(dataEnd);
        if (crc32(buffer.subarray(offset + 4, dataEnd)) !== expectedCrc) {
            return null;
        }
        if (offset === 8) {
            if (type !== "IHDR" || length !== 13) {
                return null;
            }
            const width = buffer.readUInt32BE(offset + 8);
            const height = buffer.readUInt32BE(offset + 12);
            if (width === 0 || height === 0) {
                return null;
            }
            dimensions = { width, height };
        }
        if (type === "IEND") {
            if (length !== 0 || chunkEnd !== buffer.length) {
                return null;
            }
            sawEnd = true;
            offset = chunkEnd;
            break;
        }
        offset = chunkEnd;
    }
    if (dimensions === null || !sawEnd || offset !== buffer.length) {
        return null;
    }
    return dimensions;
}

function isValidDibPayload(payload, width, height) {
    if (payload.length < 40 || payload.readUInt32LE(0) !== 40) {
        return false;
    }
    const dibWidth = payload.readInt32LE(4);
    const dibHeight = payload.readInt32LE(8);
    const planes = payload.readUInt16LE(12);
    const bitCount = payload.readUInt16LE(14);
    const compression = payload.readUInt32LE(16);
    const sizeImage = payload.readUInt32LE(20);
    if (dibWidth !== width || dibHeight !== height * 2) {
        return false;
    }
    if (planes !== 1 || bitCount !== 32 || compression !== 0) {
        return false;
    }
    const xorSize = width * height * 4;
    const andSize = Math.ceil(width / 32) * 4 * height;
    const expected = xorSize + andSize;
    if (payload.length - 40 < expected) {
        return false;
    }
    if (sizeImage !== 0 && sizeImage !== expected) {
        return false;
    }
    return true;
}

export function parseIcoEntries(buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 6) {
        return null;
    }
    if (buffer.readUInt16LE(0) !== 0 || buffer.readUInt16LE(2) !== 1) {
        return null;
    }
    const count = buffer.readUInt16LE(4);
    if (count === 0 || buffer.length < 6 + count * 16) {
        return null;
    }
    const entries = [];
    for (let index = 0; index < count; index += 1) {
        const offset = 6 + index * 16;
        const widthByte = buffer.readUInt8(offset);
        const heightByte = buffer.readUInt8(offset + 1);
        const bytesInRes = buffer.readUInt32LE(offset + 8);
        const imageOffset = buffer.readUInt32LE(offset + 12);
        const width = widthByte === 0 ? 256 : widthByte;
        const height = heightByte === 0 ? 256 : heightByte;
        if (width !== height || imageOffset < 6 + count * 16 || imageOffset + bytesInRes > buffer.length) {
            return null;
        }
        const payload = buffer.subarray(imageOffset, imageOffset + bytesInRes);
        const isPng = payload.length >= 8 && payload.subarray(0, 8).equals(PNG_SIGNATURE);
        if (isPng) {
            const pngSize = parsePngSize(payload);
            if (pngSize === null || pngSize.width !== width || pngSize.height !== height) {
                return null;
            }
        } else if (!isValidDibPayload(payload, width, height)) {
            return null;
        }
        entries.push({ size: width, format: isPng ? "png" : "dib", bytes: bytesInRes });
    }
    return entries;
}

export function parseIcnsEntries(buffer) {
    if (!Buffer.isBuffer(buffer) || buffer.length < 8) {
        return null;
    }
    if (buffer.toString("latin1", 0, 4) !== "icns") {
        return null;
    }
    const totalLength = buffer.readUInt32BE(4);
    if (totalLength !== buffer.length) {
        return null;
    }
    const entries = [];
    let offset = 8;
    while (offset < totalLength) {
        if (offset + 8 > totalLength) {
            return null;
        }
        const type = buffer.toString("latin1", offset, offset + 4);
        const length = buffer.readUInt32BE(offset + 4);
        if (length < 8 || offset + length > totalLength) {
            return null;
        }
        const payload = buffer.subarray(offset + 8, offset + length);
        const pngSize = parsePngSize(payload);
        if (pngSize === null) {
            return null;
        }
        entries.push({ type, width: pngSize.width, height: pngSize.height, bytes: length - 8 });
        offset += length;
    }
    return entries;
}

async function readOptional(filePath) {
    try {
        return await readFile(filePath);
    } catch (error) {
        if (error && error.code === "ENOENT") {
            return null;
        }
        throw error;
    }
}

export async function checkProductProfileDir(productDir) {
    const resolvedDir = path.resolve(productDir);
    const errors = [];
    const productJsonPath = path.join(resolvedDir, "product.json");
    let raw;
    try {
        raw = await readFile(productJsonPath, "utf8");
    } catch (error) {
        if (error && error.code === "ENOENT") {
            errors.push({ code: "missing_product_json", field: "product.json", message: `missing ${productJsonPath}` });
            return { ok: false, profile: null, errors };
        }
        throw error;
    }
    let parsed;
    try {
        parsed = JSON.parse(raw);
    } catch (error) {
        errors.push({
            code: "invalid_json",
            field: "product.json",
            message: `product.json is not valid JSON: ${error.message}`,
        });
        return { ok: false, profile: null, errors };
    }
    const validation = validateProductProfile(parsed);
    let profile = null;
    if (validation.ok) {
        profile = validation.profile;
    } else {
        errors.push(...validation.errors);
    }

    const iconsDir = path.join(resolvedDir, "icons");

    const iconPngPath = path.join(iconsDir, "icon.png");
    const iconPng = await readOptional(iconPngPath);
    if (iconPng === null) {
        errors.push({ code: "missing_icon", field: "icons/icon.png", message: `missing ${iconPngPath}` });
    } else {
        const size = parsePngSize(iconPng);
        if (size === null) {
            errors.push({ code: "invalid_icon", field: "icons/icon.png", message: "icon.png is not a valid PNG" });
        } else if (size.width !== 1024 || size.height !== 1024) {
            errors.push({
                code: "invalid_icon_size",
                field: "icons/icon.png",
                message: `icon.png must be 1024x1024, found ${size.width}x${size.height}`,
            });
        }
    }

    const icon512Path = path.join(iconsDir, "icon-512.png");
    const icon512 = await readOptional(icon512Path);
    if (icon512 !== null) {
        const size = parsePngSize(icon512);
        if (size === null) {
            errors.push({ code: "invalid_icon", field: "icons/icon-512.png", message: "icon-512.png is not a valid PNG" });
        } else if (size.width !== 512 || size.height !== 512) {
            errors.push({
                code: "invalid_icon_size",
                field: "icons/icon-512.png",
                message: `icon-512.png must be 512x512, found ${size.width}x${size.height}`,
            });
        }
    }

    const iconIcoPath = path.join(iconsDir, "icon.ico");
    const iconIco = await readOptional(iconIcoPath);
    if (iconIco === null) {
        errors.push({ code: "missing_icon", field: "icons/icon.ico", message: `missing ${iconIcoPath}` });
    } else {
        const entries = parseIcoEntries(iconIco);
        if (entries === null) {
            errors.push({ code: "invalid_icon", field: "icons/icon.ico", message: "icon.ico is not a valid ICO file" });
        } else {
            const sizes = new Set(entries.map((entry) => entry.size));
            for (const size of ICO_SIZES) {
                if (!sizes.has(size)) {
                    errors.push({
                        code: "invalid_icon_size",
                        field: "icons/icon.ico",
                        message: `icon.ico is missing the ${size}x${size} image`,
                    });
                }
            }
        }
    }

    const iconIcnsPath = path.join(iconsDir, "icon.icns");
    const iconIcns = await readOptional(iconIcnsPath);
    if (iconIcns === null) {
        errors.push({ code: "missing_icon", field: "icons/icon.icns", message: `missing ${iconIcnsPath}` });
    } else {
        const entries = parseIcnsEntries(iconIcns);
        if (entries === null) {
            errors.push({ code: "invalid_icon", field: "icons/icon.icns", message: "icon.icns is not a valid ICNS file" });
        } else {
            const byType = new Map();
            for (const entry of entries) {
                byType.set(entry.type, entry);
            }
            for (const [type, expected] of Object.entries(ICNS_REQUIRED_TYPES)) {
                const entry = byType.get(type);
                if (entry === undefined) {
                    errors.push({
                        code: "invalid_icon_size",
                        field: "icons/icon.icns",
                        message: `icon.icns is missing the ${type} (${expected}x${expected}) entry`,
                    });
                } else if (entry.width !== expected || entry.height !== expected) {
                    errors.push({
                        code: "invalid_icon_size",
                        field: "icons/icon.icns",
                        message: `icon.icns ${type} must be ${expected}x${expected}, found ${entry.width}x${entry.height}`,
                    });
                }
            }
            for (const entry of entries) {
                const expected = ICNS_TYPE_SIZES[entry.type];
                if (expected === undefined) {
                    errors.push({
                        code: "invalid_icon",
                        field: "icons/icon.icns",
                        message: `icon.icns has an unexpected entry type: ${entry.type}`,
                    });
                } else if (entry.width !== expected || entry.height !== expected) {
                    errors.push({
                        code: "invalid_icon_size",
                        field: "icons/icon.icns",
                        message: `icon.icns ${entry.type} must be ${expected}x${expected}, found ${entry.width}x${entry.height}`,
                    });
                }
            }
        }
    }

    return { ok: errors.length === 0, profile, errors };
}

export function loadProductProfile(productDir) {
    const validation = validateProductProfileFromDisk(productDir);
    if (!validation.ok) {
        const detail = validation.errors.map((error) => `${error.field || "profile"} (${error.code}): ${error.message}`).join("; ");
        throw new Error(`invalid product profile in ${productDir}: ${detail}`);
    }
    return validation.profile;
}

function validateProductProfileFromDisk(productDir) {
    const productJsonPath = path.join(productDir, "product.json");
    let raw;
    try {
        raw = readFileSync(productJsonPath, "utf8");
    } catch (error) {
        if (error && error.code === "ENOENT") {
            return {
                ok: false,
                errors: [{ code: "missing_product_json", field: "product.json", message: `missing ${productJsonPath}` }],
            };
        }
        throw error;
    }
    let parsed;
    try {
        parsed = JSON.parse(raw);
    } catch (error) {
        return {
            ok: false,
            errors: [{ code: "invalid_json", field: "product.json", message: `product.json is not valid JSON: ${error.message}` }],
        };
    }
    return validateProductProfile(parsed);
}

function formatError(error) {
    const field = error.field ? `${error.field}: ` : "";
    return `${error.code} ${field}${error.message}`;
}

async function main(argv) {
    if (argv.length !== 1) {
        process.stderr.write("usage: product-check.mjs <product-dir>\n");
        return 1;
    }
    const result = await checkProductProfileDir(argv[0]);
    if (!result.ok) {
        for (const error of result.errors) {
            process.stderr.write(`${formatError(error)}\n`);
        }
        return 1;
    }
    process.stdout.write(`OK: ${result.profile.id} (${result.profile.productName})\n`);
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
