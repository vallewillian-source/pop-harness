import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

export function notifierLogPath(rootDir) {
    const configured = process.env.POPH_SMOKE_FAKE_NOTIFIER_LOG;
    if (typeof configured === "string" && configured !== "") {
        return configured;
    }
    return join(rootDir, "notifier.log");
}

export function readNotifierRecords(logPath) {
    if (!existsSync(logPath)) {
        return [];
    }
    return readFileSync(logPath, "utf8")
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line !== "")
        .map((line) => JSON.parse(line));
}

export async function waitForNotifierRecord(logPath, predicate, timeoutMs = 15_000) {
    const deadline = Date.now() + timeoutMs;
    let records = [];
    while (Date.now() < deadline) {
        records = readNotifierRecords(logPath);
        const match = records.find((record) => predicate(record));
        if (match !== undefined) {
            return match;
        }
        await new Promise((resolve) => {
            setTimeout(resolve, 100);
        });
    }
    throw new Error(`timed out waiting for a fake notifier record; saw ${JSON.stringify(records)}`);
}
