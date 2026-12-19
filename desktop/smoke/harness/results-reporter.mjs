import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const ANSI_PATTERN = /\u001b\[[0-9;]*m/g;
const TITLE_PATTERN = /^(DSK-\d{2})\b/;

function readStateToken() {
    const statePath = process.env.POPH_SMOKE_STATE;
    if (typeof statePath !== "string" || statePath === "") {
        return "";
    }
    try {
        const parsed = JSON.parse(readFileSync(statePath, "utf8"));
        return typeof parsed.token === "string" ? parsed.token : "";
    } catch {
        return "";
    }
}

function redact(text, token) {
    if (token === "" || text === "") {
        return text;
    }
    return text.split(token).join("[redacted]");
}

function errorMessage(result) {
    const parts = [];
    for (const error of result.errors ?? []) {
        const message = typeof error?.message === "string" ? error.message : "";
        if (message !== "") {
            parts.push(message);
        } else if (typeof error?.value === "string" && error.value !== "") {
            parts.push(error.value);
        }
    }
    return parts.join("\n").replace(ANSI_PATTERN, "").trim();
}

function attachmentBody(attachments, contentType) {
    return (attachments ?? []).filter((attachment) => attachment.contentType === contentType);
}

function electronVersion() {
    const desktopDir = process.env.POPH_SMOKE_DESKTOP;
    if (typeof desktopDir !== "string" || desktopDir === "") {
        return null;
    }
    try {
        const parsed = JSON.parse(readFileSync(join(desktopDir, "node_modules", "electron", "package.json"), "utf8"));
        return typeof parsed.version === "string" ? parsed.version : null;
    } catch {
        return null;
    }
}

export default class ResultsReporter {
    constructor() {
        this.entries = [];
        this.outDir = process.env.POPH_SMOKE_OUT ?? "";
        this.token = readStateToken();
    }

    printsToStdio() {
        return true;
    }

    onTestEnd(test, result) {
        const title = test.title;
        const match = TITLE_PATTERN.exec(title);
        const id = match === null ? title : match[1];
        const attachments = result.attachments ?? [];
        const profileAttachment = attachmentBody(attachments, "application/x-smoke-profile")[0];
        let serverProfile = null;
        if (profileAttachment !== undefined) {
            if (typeof profileAttachment.body === "string") {
                serverProfile = profileAttachment.body.trim();
            } else if (Buffer.isBuffer(profileAttachment.body)) {
                serverProfile = profileAttachment.body.toString("utf8").trim();
            }
        }
        const screenshots = [];
        for (const attachment of attachmentBody(attachments, "application/x-smoke-screenshot")) {
            const raw = Buffer.isBuffer(attachment.body)
                ? attachment.body.toString("utf8")
                : typeof attachment.body === "string"
                  ? attachment.body
                  : "";
            try {
                const parsed = JSON.parse(raw);
                if (typeof parsed.path === "string") {
                    screenshots.push(parsed.path);
                }
            } catch {
                void 0;
            }
        }
        const passed = result.status === "passed";
        this.entries.push({
            id,
            title,
            status: result.status,
            pass: passed,
            error: passed ? null : redact(errorMessage(result), this.token),
            durationMs: Math.round(result.duration),
            screenshots,
            serverProfile,
        });
    }

    async onEnd() {
        const entries = [...this.entries].sort((left, right) => left.id.localeCompare(right.id));
        const payload = {
            schema: 1,
            generatedAt: new Date().toISOString(),
            outDir: this.outDir === "" ? null : this.outDir,
            server: {
                mode: "token",
                origin: process.env.POPH_SMOKE_SERVER_URL ?? null,
                binary: process.env.POPH_SMOKE_BINARY ?? null,
            },
            app: {
                electron: electronVersion(),
                unpackedAsar: process.env.POPH_SMOKE_APP_ASAR ?? null,
                promptProfile: process.env.POPH_SMOKE_PROMPT_PROFILE ?? null,
                fixedProfile: process.env.POPH_SMOKE_FIXED_PROFILE ?? null,
            },
            results: entries,
        };
        const target = join(this.outDir, "results.json");
        mkdirSync(this.outDir, { recursive: true });
        const temporary = `${target}.tmp-${process.pid}`;
        writeFileSync(temporary, `${JSON.stringify(payload, null, 2)}\n`);
        renameSync(temporary, target);
        for (const entry of entries) {
            const verdict = entry.pass ? "PASS" : "FAIL";
            process.stdout.write(
                `${entry.id} ${verdict} ${entry.title} (${entry.durationMs}ms) profile=${entry.serverProfile ?? "unknown"} screenshots=${entry.screenshots.length}\n`,
            );
        }
        const passed = entries.filter((entry) => entry.pass).length;
        process.stdout.write(
            `smoke results: ${passed}/${entries.length} passed, ${entries.length - passed} failed\nresults.json: ${target}\n`,
        );
    }
}
