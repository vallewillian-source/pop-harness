import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
    collectSecrets,
    copySanitized,
    createDisposablePoph,
    ensureDir,
    installFakeOpener,
    killPophForRoot,
    listProcesses,
    notifierLogPath,
    openLogPath,
    pophControl,
    prepareProfiles,
    sanitizeFile,
    sanitizeText,
    scenarioEnvironment,
} from "./lib/harness.mjs";
import { launchApp } from "./lib/harness.mjs";
import { withApp } from "./lib/flow.mjs";
import spec01 from "./specs/tsk-01-first-run.mjs";
import spec02 from "./specs/tsk-02-refusals.mjs";
import spec03 from "./specs/tsk-03-token-login.mjs";
import spec04 from "./specs/tsk-04-relaunch.mjs";
import spec05 from "./specs/tsk-05-change-server.mjs";
import spec06 from "./specs/tsk-06-offline-recovery.mjs";
import spec07 from "./specs/tsk-07-window-open.mjs";
import spec08 from "./specs/tsk-08-navigation.mjs";
import spec09 from "./specs/tsk-09-isolation.mjs";
import spec10 from "./specs/tsk-10-sandbox.mjs";
import spec11 from "./specs/tsk-11-fixed-mode.mjs";
import spec12 from "./specs/tsk-12-token-session.mjs";
import spec13 from "./specs/tsk-13-notifications.mjs";
import spec14 from "./specs/tsk-14-choice.mjs";
import spec15 from "./specs/tsk-15-local-setup.mjs";
import spec16 from "./specs/tsk-16-relaunch-quit.mjs";
import spec17 from "./specs/tsk-17-switch.mjs";
import spec18 from "./specs/tsk-18-setup-failure.mjs";
import spec19 from "./specs/tsk-19-upgrade.mjs";

const SPECS = [
    spec01,
    spec02,
    spec03,
    spec04,
    spec05,
    spec06,
    spec07,
    spec08,
    spec09,
    spec10,
    spec11,
    spec12,
    spec13,
    spec14,
    spec15,
    spec16,
    spec17,
    spec18,
    spec19,
];

function parseArgs(argv) {
    const options = {};
    let index = 0;
    while (index < argv.length) {
        const token = argv[index];
        if (token === "--keep") {
            options.keep = true;
            index += 1;
            continue;
        }
        if (!token.startsWith("--")) {
            throw new Error(`unexpected argument: ${token}`);
        }
        const value = argv[index + 1];
        if (value === undefined) {
            throw new Error(`${token} requires a value`);
        }
        options[token.slice(2)] = value;
        index += 2;
    }
    return options;
}

function requireOption(options, name) {
    const value = options[name];
    if (typeof value !== "string" || value === "") {
        throw new Error(`missing option --${name}`);
    }
    return value;
}

function formatError(error) {
    if (error instanceof Error) {
        return error.stack ?? error.message;
    }
    return String(error);
}

function stripAnsi(value) {
    return value.replace(/\u001b\[[0-9;]*m/g, "");
}

function cleanupStrayProcesses(ctx) {
    const rootPrefix = ctx.root;
    for (const entry of listProcesses()) {
        if (entry.executable === "poph" && entry.args.some((arg) => arg.startsWith(join(rootPrefix, "serverdata")))) {
            try {
                process.kill(entry.pid, "SIGTERM");
            } catch {
                void 0;
            }
        }
        if (entry.args.includes("--pop-user-data") && entry.args.some((arg) => arg.startsWith(join(rootPrefix, "userdata")))) {
            try {
                process.kill(entry.pid, "SIGTERM");
            } catch {
                void 0;
            }
        }
    }
}

function sanitizeOutputs(ctx) {
    const logsDir = join(ctx.out, "logs");
    if (existsSync(logsDir)) {
        for (const name of readdirSync(logsDir)) {
            sanitizeFile(join(logsDir, name), ctx.secrets);
        }
    }
    const pophOut = join(ctx.out, "poph");
    if (existsSync(pophOut)) {
        for (const name of readdirSync(pophOut)) {
            const source = join(pophOut, name);
            sanitizeFile(source, ctx.secrets);
        }
        const first = readdirSync(pophOut).find((name) => name.endsWith(".log"));
        if (first !== undefined) {
            copySanitized(join(pophOut, first), join(logsDir, "poph.log"), ctx.secrets);
        }
    }
    copySanitized(notifierLogPath(ctx.root), join(ctx.out, "notifier.log"), ctx.secrets);
    copySanitized(openLogPath(ctx.root), join(ctx.out, "opener.log"), ctx.secrets);
}

async function main() {
    const options = parseArgs(process.argv.slice(2));
    const root = requireOption(options, "root");
    const out = requireOption(options, "out");
    const appDir = requireOption(options, "app-dir");
    const appBin = requireOption(options, "app-bin");
    const poph = requireOption(options, "poph");
    const serverBinDir = requireOption(options, "server-bin");
    const pophControlPath = requireOption(options, "poph-control");
    const desktopDir = requireOption(options, "desktop-dir");
    const tauriDriver = requireOption(options, "tauri-driver");
    const nativeDriver = requireOption(options, "native-driver");
    const only = typeof options.only === "string" && options.only !== "" ? options.only.split(",").map((item) => item.trim()).filter((item) => item !== "") : null;
    ensureDir(out);
    ensureDir(join(out, "logs"));
    ensureDir(join(out, "screenshots"));
    ensureDir(root);
    const ctx = {
        root,
        out,
        appDir,
        appBin,
        poph,
        serverBinDir,
        pophControl: pophControlPath,
        desktopDir,
        repoRoot: options["repo-root"] ?? join(desktopDir, ".."),
        tauriDriver,
        nativeDriver,
        statePath: null,
        state: null,
        baseUrl: null,
        serverOrigin: null,
        serverHost: null,
        secrets: [],
        profiles: null,
        current: null,
        launchCounter: 0,
        nextLaunch() {
            this.launchCounter += 1;
            return this.launchCounter;
        },
        async launch(launchOptions) {
            return launchApp(this, launchOptions);
        },
        async open(profile, launchOptions) {
            return launchApp(this, { profile, ...launchOptions });
        },
        async withApp(profile, launchOptions, callback) {
            return withApp(this, { profile, ...launchOptions }, callback);
        },
        popControl(command) {
            return pophControl(this, command);
        },
        scenarioEnvironment(scenario) {
            return scenarioEnvironment(this, scenario);
        },
    };
    installFakeOpener(ctx);
    let started = null;
    try {
        started = createDisposablePoph(ctx);
        ctx.statePath = started.statePath;
        ctx.state = started.state;
        ctx.baseUrl = started.state.baseUrl;
        ctx.serverOrigin = started.state.baseUrl;
        ctx.serverHost = new URL(ctx.baseUrl).host;
        ctx.secrets = collectSecrets(ctx.state);
        ctx.profiles = prepareProfiles(ctx);

        const selected = only === null ? SPECS : SPECS.filter((spec) => only.includes(spec.id));
        const results = [];
        for (const spec of selected) {
            const entry = {
                id: spec.id,
                title: spec.title,
                status: "failed",
                pass: false,
                error: null,
                durationMs: 0,
                screenshots: [],
                serverProfile: spec.serverProfile ?? null,
                limitations: null,
                details: null,
            };
            ctx.current = entry;
            ctx.currentEntry = entry;
            const startedAt = Date.now();
            process.stdout.write(`${spec.id} RUN ${spec.title}\n`);
            try {
                await spec.run(ctx);
                entry.status = "passed";
                entry.pass = true;
            } catch (error) {
                entry.status = "failed";
                entry.pass = false;
                entry.error = sanitizeText(stripAnsi(formatError(error)), ctx.secrets);
                entry.limitations = null;
            } finally {
                entry.durationMs = Math.round(Date.now() - startedAt);
                ctx.current = null;
                cleanupStrayProcesses(ctx);
                const template = JSON.parse(JSON.stringify(entry));
                const targetEntry = {
                    id: template.id,
                    title: template.title,
                    status: template.status,
                    pass: template.pass,
                    error: template.error,
                    durationMs: template.durationMs,
                    screenshots: template.screenshots,
                    serverProfile: template.serverProfile,
                };
                if (template.limitations !== null) {
                    targetEntry.limitations = template.limitations;
                }
                if (template.details !== null) {
                    targetEntry.details = template.details;
                }
                results.push(targetEntry);
                const verdict = template.pass ? "PASS" : "FAIL";
                process.stdout.write(
                    `${spec.id} ${verdict} ${spec.title} (${template.durationMs}ms) profile=${template.serverProfile ?? "unknown"} screenshots=${template.screenshots.length}\n`,
                );
                if (!template.pass) {
                    process.stdout.write(`${spec.id} error: ${String(template.error).split("\n")[0]}\n`);
                }
            }
        }
        const passed = results.filter((entry) => entry.pass).length;
        const payload = {
            schema: 1,
            generatedAt: new Date().toISOString(),
            outDir: out,
            server: {
                mode: "token",
                origin: ctx.baseUrl,
                binary: poph,
            },
            app: {
                kind: "tauri",
                executable: appBin,
                unpacked: appDir,
                tauriDriver,
                nativeDriver,
                profiles: {
                    prompt: ctx.profiles.prompt,
                    local: ctx.profiles.local,
                    fixed: ctx.profiles.fixed,
                },
            },
            results,
        };
        const resultsPath = join(out, "results.json");
        const temporary = `${resultsPath}.tmp-${process.pid}`;
        writeFileSync(temporary, `${JSON.stringify(payload, null, 2)}\n`);
        renameSync(temporary, resultsPath);
        process.stdout.write(
            `smoke results: ${passed}/${results.length} passed, ${results.length - passed} failed\nresults.json: ${resultsPath}\n`,
        );
        sanitizeOutputs(ctx);
        return results.length === 0 || passed < results.length ? 1 : 0;
    } finally {
        cleanupStrayProcesses(ctx);
        if (ctx.statePath !== null) {
            try {
                pophControl(ctx, "stop");
            } catch {
                void 0;
            }
        }
        if (existsSync(join(ctx.out, "logs"))) {
            sanitizeOutputs(ctx);
        }
        killPophForRoot(ctx);
    }
}

main()
    .then((code) => {
        process.exitCode = code;
    })
    .catch((error) => {
        process.stderr.write(`smoke runner: ${error instanceof Error ? error.stack ?? error.message : String(error)}\n`);
        process.exitCode = 1;
    });
