import { readFileSync } from "node:fs";
import { join } from "node:path";

const MAX_LOGO_BYTES = 2 * 1024 * 1024;

const LOGO_CANDIDATES = [
    { file: "icon.png", mime: "image/png" },
    { file: "icon.svg", mime: "image/svg+xml" },
] as const;

export function loadProfileLogo(profileDir: string, readFile: (path: string) => Buffer = readFileSync): string | null {
    for (const candidate of LOGO_CANDIDATES) {
        const path = join(profileDir, "icons", candidate.file);
        let data: Buffer;
        try {
            data = readFile(path);
        } catch {
            continue;
        }
        if (data.length === 0 || data.length > MAX_LOGO_BYTES) {
            continue;
        }
        return `data:${candidate.mime};base64,${data.toString("base64")}`;
    }
    return null;
}
