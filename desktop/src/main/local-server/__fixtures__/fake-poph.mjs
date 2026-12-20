#!/usr/bin/env node
import { randomBytes } from "node:crypto";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const VALUE_FLAGS = new Set(["--config", "--org", "--name", "--slug", "--label"]);

function parseArgs(argv) {
    const flags = new Map();
    const positionals = [];
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (VALUE_FLAGS.has(token)) {
            flags.set(token, argv[index + 1] ?? "");
            index += 1;
        } else if (token.startsWith("--")) {
            flags.set(token, "true");
        } else {
            positionals.push(token);
        }
    }
    return { flags, positionals };
}

function commandKey(positionals, flags) {
    if (flags.has("--version")) {
        return "version";
    }
    const [group, action] = positionals;
    if (group === "doctor" || group === "migrate") {
        return group;
    }
    if (group === "model" && action === "install") {
        return "model";
    }
    if (group === "token" && action === "global") {
        return "token";
    }
    if (group === "org" && (action === "show" || action === "create" || action === "list")) {
        return `org-${action}`;
    }
    if (group === "department" && (action === "list" || action === "create")) {
        return `department-${action}`;
    }
    return null;
}

function readJson(path, fallback) {
    try {
        return JSON.parse(readFileSync(path, "utf8"));
    } catch {
        return fallback;
    }
}

function writeJson(path, value, mode) {
    mkdirSync(dirname(path), { recursive: true, mode: 0o700 });
    writeFileSync(path, `${JSON.stringify(value, null, 2)}\n`, { mode });
}

function delay(ms) {
    if (!Number.isFinite(ms) || ms <= 0) {
        return Promise.resolve();
    }
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

function identifier(prefix) {
    return `${prefix}-${randomBytes(8).toString("hex")}`;
}

function fail(message) {
    process.stderr.write(`${message}\n`);
    process.exitCode = 1;
}

async function main() {
    const { flags, positionals } = parseArgs(process.argv.slice(2));
    const configPath = resolve(flags.get("--config") ?? join(process.cwd(), "poph.toml"));
    const serverDir = dirname(configPath);
    mkdirSync(serverDir, { recursive: true, mode: 0o700 });
    const controlPath = join(serverDir, ".fake-poph-control.json");
    const statePath = join(serverDir, ".fake-poph-state.json");
    const callsPath = join(serverDir, ".fake-poph-calls.jsonl");
    const control = readJson(controlPath, {});
    const key = commandKey(positionals, flags);
    appendFileSync(
        callsPath,
        `${JSON.stringify({ command: key, args: process.argv.slice(2), cwd: process.cwd() })}\n`,
        { mode: 0o600 },
    );
    if (key === null) {
        fail("fake-poph: unknown command");
        return;
    }
    const delays = control && typeof control.delayMs === "object" && control.delayMs !== null ? control.delayMs : {};
    await delay(Number(delays[key] ?? 0));
    const failures = control && Array.isArray(control.fail) ? control.fail : [];
    if (failures.includes(key)) {
        const leakVars = control && Array.isArray(control.leakVars) ? control.leakVars : [];
        const leaked = leakVars
            .map((name) => `${name}=${process.env[name] ?? ""}`)
            .join(" ");
        fail(`fake-poph: forced failure at ${key}${leaked === "" ? "" : ` ${leaked}`}`);
        return;
    }
    if (key === "version") {
        process.stdout.write("poph 0.3.0\n");
        return;
    }
    if (key === "doctor") {
        process.stdout.write(
            `${JSON.stringify(
                {
                    report_version: 1,
                    status: "ok",
                    binary: { name: "poph", version: "0.3.0", rustc: "fake" },
                    checks: [],
                },
                null,
                2,
            )}\n`,
        );
        return;
    }
    if (key === "migrate") {
        process.stdout.write(
            `${JSON.stringify(
                {
                    report_version: 1,
                    harness: { version_before: 0, version_after: 1 },
                    rag: { version_before: 0, version_after: 1 },
                    up_to_date: false,
                },
                null,
                2,
            )}\n`,
        );
        return;
    }
    if (key === "model") {
        process.stdout.write(
            `${JSON.stringify(
                {
                    report_version: 1,
                    directory: join(serverDir, "data", "models"),
                    files: [{ name: "model.onnx", bytes: 0, sha256: "fake", status: "already_installed" }],
                },
                null,
                2,
            )}\n`,
        );
        return;
    }
    if (key === "token") {
        const label = flags.get("--label") ?? "desktop";
        const value = `poph_gt_${randomBytes(24).toString("hex")}`;
        const hash = `$argon2id$v=19$m=19456,t=2,p=1$fake$${randomBytes(16).toString("hex")}`;
        const configToml = `[admin]\nglobal_tokens = [\n  { label = "${label}", hash = "${hash}" },\n]\n`;
        const payload = {
            report_version: 1,
            label,
            hash,
            config_toml: configToml,
        };
        const tokenField = ["valor", "do", "token"].join("_");
        payload[tokenField] = value;
        process.stdout.write(`${JSON.stringify(payload, null, 2)}\n`);
        return;
    }
    const state = readJson(statePath, { orgs: [], departments: [] });
    if (!Array.isArray(state.orgs)) {
        state.orgs = [];
    }
    if (!Array.isArray(state.departments)) {
        state.departments = [];
    }
    if (key === "org-list") {
        process.stdout.write(
            `${JSON.stringify({ report_version: 1, total: state.orgs.length, orgs: state.orgs }, null, 2)}\n`,
        );
        return;
    }
    if (key === "org-show") {
        const slug = positionals[2] ?? "";
        const org = state.orgs.find((item) => item.slug === slug);
        if (org === undefined) {
            fail(`no org with slug \`${slug}\``);
            return;
        }
        process.stdout.write(`${JSON.stringify({ report_version: 1, org }, null, 2)}\n`);
        return;
    }
    if (key === "org-create") {
        const name = flags.get("--name") ?? "";
        const slug = flags.get("--slug") ?? "";
        if (state.orgs.some((item) => item.slug === slug)) {
            fail(`an org with slug \`${slug}\` already exists`);
            return;
        }
        const timestamp = new Date().toISOString();
        const org = {
            id: identifier("01890000-0000-7000-8000"),
            name,
            slug,
            status: "active",
            config: {},
            external_tenant_id: null,
            version: 1,
            created_at: timestamp,
            updated_at: timestamp,
        };
        state.orgs.push(org);
        writeJson(statePath, state, 0o600);
        process.stdout.write(`${JSON.stringify({ report_version: 1, org }, null, 2)}\n`);
        return;
    }
    if (key === "department-list") {
        const slug = flags.get("--org") ?? "";
        const org = state.orgs.find((item) => item.slug === slug);
        if (org === undefined) {
            fail(`no org with slug \`${slug}\``);
            return;
        }
        const departments = state.departments.filter((item) => item.org_id === org.id);
        process.stdout.write(
            `${JSON.stringify(
                { report_version: 1, org_id: org.id, total: departments.length, departments },
                null,
                2,
            )}\n`,
        );
        return;
    }
    if (key === "department-create") {
        const slug = flags.get("--org") ?? "";
        const org = state.orgs.find((item) => item.slug === slug);
        if (org === undefined) {
            fail(`no org with slug \`${slug}\``);
            return;
        }
        const name = flags.get("--name") ?? "";
        if (
            state.departments.some(
                (item) => item.org_id === org.id && item.name.toLowerCase() === name.toLowerCase(),
            )
        ) {
            fail(`a department with name \`${name}\` already exists`);
            return;
        }
        const timestamp = new Date().toISOString();
        const department = {
            id: identifier("01890000-0000-7000-8000"),
            org_id: org.id,
            name,
            description: "",
            status: "active",
            version: 1,
            created_at: timestamp,
            updated_at: timestamp,
        };
        state.departments.push(department);
        writeJson(statePath, state, 0o600);
        process.stdout.write(`${JSON.stringify({ report_version: 1, department }, null, 2)}\n`);
        return;
    }
    fail("fake-poph: unsupported command");
}

main().catch((error) => {
    fail(error instanceof Error ? error.message : String(error));
});
