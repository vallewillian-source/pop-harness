import { randomBytes } from "node:crypto";
import {
    chmodSync,
    closeSync,
    existsSync,
    fsyncSync,
    mkdirSync,
    openSync,
    readFileSync,
    renameSync,
    unlinkSync,
    writeFileSync,
} from "node:fs";
import { basename, dirname, join } from "node:path";
import { normalizeServerInput } from "../shared/url.js";
import { normalizeWindowBounds, type WindowBounds } from "./geometry.js";

export const SETTINGS_SCHEMA = 1;

export type WindowState = {
    bounds: WindowBounds | null;
    maximized: boolean;
};

export type Settings = {
    schema: 1;
    server: string | null;
    window: WindowState;
};

export function emptySettings(): Settings {
    return {
        schema: SETTINGS_SCHEMA,
        server: null,
        window: { bounds: null, maximized: false },
    };
}

function isCanonicalServerOrigin(value: unknown): value is string {
    if (typeof value !== "string" || value === "") {
        return false;
    }
    const normalized = normalizeServerInput(value);
    return normalized.ok && normalized.origin === value;
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasOnlyKeys(record: Record<string, unknown>, allowed: readonly string[]): boolean {
    for (const key of Object.keys(record)) {
        if (!allowed.includes(key)) {
            return false;
        }
    }
    return true;
}

export function parseSettings(input: unknown): Settings | null {
    if (!isRecord(input)) {
        return null;
    }
    if (!hasOnlyKeys(input, ["schema", "server", "window"])) {
        return null;
    }
    if (input["schema"] !== SETTINGS_SCHEMA) {
        return null;
    }
    const server = input["server"];
    if (server !== null && !isCanonicalServerOrigin(server)) {
        return null;
    }
    const windowValue = input["window"];
    if (!isRecord(windowValue) || !hasOnlyKeys(windowValue, ["bounds", "maximized"])) {
        return null;
    }
    const maximized = windowValue["maximized"];
    if (typeof maximized !== "boolean") {
        return null;
    }
    const boundsValue = windowValue["bounds"];
    let bounds: WindowBounds | null = null;
    if (boundsValue !== null) {
        const normalized = normalizeWindowBounds(boundsValue);
        if (normalized === null) {
            return null;
        }
        if (!isRecord(boundsValue) || !hasOnlyKeys(boundsValue, ["x", "y", "width", "height"])) {
            return null;
        }
        bounds = normalized;
    }
    return {
        schema: SETTINGS_SCHEMA,
        server,
        window: { bounds, maximized },
    };
}

function isPosix(): boolean {
    return process.platform !== "win32";
}

function writeSettingsAtomically(filePath: string, settings: Settings): void {
    const dir = dirname(filePath);
    mkdirSync(dir, { recursive: true, mode: 0o700 });
    const tempPath = join(
        dir,
        `.${basename(filePath)}.${process.pid}.${randomBytes(6).toString("hex")}.tmp`,
    );
    const payload = `${JSON.stringify(settings, null, 2)}\n`;
    let descriptor: number | null = null;
    try {
        descriptor = openSync(tempPath, "wx", 0o600);
        writeFileSync(descriptor, payload, "utf8");
        fsyncSync(descriptor);
        closeSync(descriptor);
        descriptor = null;
        if (isPosix()) {
            chmodSync(tempPath, 0o600);
        }
        renameSync(tempPath, filePath);
        if (isPosix()) {
            chmodSync(filePath, 0o600);
        }
    } catch (error) {
        if (descriptor !== null) {
            try {
                closeSync(descriptor);
            } catch {
                descriptor = null;
            }
        }
        try {
            unlinkSync(tempPath);
        } catch {
            void 0;
        }
        throw error;
    }
}

export class SettingsStore {
    private current: Settings | null = null;

    constructor(private readonly filePath: string) {}

    load(): Settings {
        if (this.current !== null) {
            return this.current;
        }
        const empty = emptySettings();
        if (!existsSync(this.filePath)) {
            this.current = empty;
            return this.current;
        }
        let parsed: unknown;
        let corrupt = false;
        try {
            parsed = JSON.parse(readFileSync(this.filePath, "utf8"));
        } catch {
            corrupt = true;
            parsed = null;
        }
        const validated = corrupt ? null : parseSettings(parsed);
        if (validated === null) {
            this.current = empty;
            try {
                writeSettingsAtomically(this.filePath, empty);
            } catch {
                return this.current;
            }
            return this.current;
        }
        this.current = validated;
        return this.current;
    }

    get(): Settings {
        return this.load();
    }

    save(settings: Settings): Settings {
        const validated = parseSettings(settings);
        if (validated === null) {
            throw new Error("Invalid settings payload");
        }
        writeSettingsAtomically(this.filePath, validated);
        this.current = validated;
        return validated;
    }

    setServer(server: string | null): Settings {
        if (server !== null && !isCanonicalServerOrigin(server)) {
            throw new Error("Invalid server origin");
        }
        const current = this.load();
        return this.save({
            schema: SETTINGS_SCHEMA,
            server,
            window: current.window,
        });
    }

    setWindowState(windowState: WindowState): Settings {
        const current = this.load();
        return this.save({
            schema: SETTINGS_SCHEMA,
            server: current.server,
            window: windowState,
        });
    }

    getFilePath(): string {
        return this.filePath;
    }
}
