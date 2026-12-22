import { readFileSync } from "node:fs";

const EXPECTED_IDS = Array.from({ length: 19 }, (_value, index) => `TSK-${String(index + 1).padStart(2, "0")}`);

function fail(message) {
    process.stderr.write(`smoke check: ${message}\n`);
    process.exit(1);
}

const target = process.argv[2];
if (typeof target !== "string" || target === "") {
    fail("usage: check-results.mjs <results.json>");
}

let payload;
try {
    payload = JSON.parse(readFileSync(target, "utf8"));
} catch (error) {
    fail(`could not read results: ${error instanceof Error ? error.message : String(error)}`);
}

if (payload === null || typeof payload !== "object" || !Array.isArray(payload.results)) {
    fail("results.json has no results array");
}

const byId = new Map();
for (const entry of payload.results) {
    if (entry === null || typeof entry !== "object" || typeof entry.id !== "string") {
        fail("results.json has an entry without an id");
    }
    if (byId.has(entry.id)) {
        fail(`duplicate result id: ${entry.id}`);
    }
    byId.set(entry.id, entry);
}

const unexpected = [...byId.keys()].filter((id) => !EXPECTED_IDS.includes(id));
if (unexpected.length > 0) {
    fail(`unexpected result ids: ${unexpected.join(", ")}`);
}

const failures = [];
let skipped = 0;
for (const id of EXPECTED_IDS) {
    const entry = byId.get(id);
    if (entry === undefined) {
        failures.push(`${id}: missing result`);
        continue;
    }
    const profile = typeof entry.serverProfile === "string" ? entry.serverProfile : "unknown";
    const screenshots = Array.isArray(entry.screenshots) ? entry.screenshots.length : 0;
    if (entry.status === "passed" && entry.pass === true) {
        process.stdout.write(
            `${id} PASS ${entry.title} (${entry.durationMs}ms) profile=${profile} screenshots=${screenshots}\n`,
        );
        continue;
    }
    if (
        entry.status === "skipped" &&
        typeof entry.skipReason === "string" &&
        entry.skipReason.trim() !== "" &&
        typeof entry.limitation === "string" &&
        entry.limitation.trim() !== ""
    ) {
        skipped += 1;
        process.stdout.write(`${id} SKIP ${entry.title}: ${entry.skipReason}\n`);
        continue;
    }
    const error = typeof entry.error === "string" && entry.error !== "" ? entry.error.split("\n")[0] : "no error text";
    failures.push(`${id}: ${entry.status}: ${error}`);
}

if (failures.length > 0) {
    for (const failure of failures) {
        process.stderr.write(`${failure}\n`);
    }
    fail(`${EXPECTED_IDS.length - failures.length}/${EXPECTED_IDS.length} specs passed (${skipped} skipped)`);
}

process.stdout.write(`SMOKE: OK (${EXPECTED_IDS.length - skipped}/${EXPECTED_IDS.length} passed, ${skipped} skipped)\n`);
