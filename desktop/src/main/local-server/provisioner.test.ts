import { mkdirSync, existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { afterEach, describe, expect, it } from "vitest";
import { buildServerPaths, type ServerPaths } from "./paths.js";
import {
    LLM_TEST_TIMEOUT_MS,
    applyTokenHash,
    deriveOrganizationSlug,
    isValidOrganizationSlug,
    parseConfigFacts,
    provisionLocalServer,
    readLocalServerState,
    runProvisionStep,
    testLlmConnection,
    writeLocalServerState,
    type ProvisionOptions,
    type ProvisionProgress,
} from "./provisioner.js";
import { loadSecrets, type SafeStorageAdapter } from "./secrets.js";
import { PROVISION_STEP_IDS, type LocalServerState } from "./types.js";

const FAKE_POPH = fileURLToPath(new URL("./__fixtures__/fake-poph.mjs", import.meta.url));

const API_KEY = "sk-llm-secret-value-123456";

const NEW_API_KEY = "sk-llm-new-secret-987654";

const SAFE_STORAGE_PREFIX = "sealed:";

function createSafeStorage(options: { available?: boolean; selectedBackend?: string } = {}): SafeStorageAdapter {
    return {
        isEncryptionAvailable: () => options.available ?? true,
        getSelectedStorageBackend: () => options.selectedBackend ?? "gnome_libsecret",
        encryptString: (plainText: string) =>
            Buffer.from(`${SAFE_STORAGE_PREFIX}${Buffer.from(plainText, "utf8").toString("base64")}`, "utf8"),
        decryptString: (encrypted: Buffer) => {
            const text = encrypted.toString("utf8");
            if (!text.startsWith(SAFE_STORAGE_PREFIX)) {
                throw new Error("not sealed");
            }
            return Buffer.from(text.slice(SAFE_STORAGE_PREFIX.length), "base64").toString("utf8");
        },
    };
}

type FakeCall = { command: string | null; args: string[]; cwd: string };

type FakeOrg = { id: string; name: string; slug: string };

type FakeDepartment = { id: string; org_id: string; name: string };

type FakeState = { orgs: FakeOrg[]; departments: FakeDepartment[] };

type Harness = {
    root: string;
    paths: ServerPaths;
    options: ProvisionOptions;
    controlPath: string;
    callsPath: string;
    fakeStatePath: string;
    setControl: (value: Record<string, unknown>) => void;
    calls: () => FakeCall[];
    fakeState: () => FakeState;
    setFakeState: (value: FakeState) => void;
};

const roots: string[] = [];

afterEach(() => {
    while (roots.length > 0) {
        const root = roots.pop();
        if (root !== undefined) {
            rmSync(root, { recursive: true, force: true });
        }
    }
});

function createHarness(overrides: Partial<ProvisionOptions> = {}): Harness {
    const root = mkdtempSync(join(tmpdir(), "poph-dsi04a-unit-"));
    roots.push(root);
    const paths = buildServerPaths(join(root, "server"), process.platform);
    const home = join(root, "home");
    const temporary = join(root, "tmp");
    mkdirSync(home, { recursive: true, mode: 0o700 });
    mkdirSync(temporary, { recursive: true, mode: 0o700 });
    mkdirSync(paths.serverDir, { recursive: true, mode: 0o700 });
    const options: ProvisionOptions = {
        paths,
        pophBinary: FAKE_POPH,
        platform: "linux",
        parentEnv: {
            PATH: process.env["PATH"] ?? "/usr/bin:/bin",
            HOME: home,
            TMPDIR: temporary,
            LANG: "C.UTF-8",
        },
        safeStorage: createSafeStorage(),
        portProbe: () => true,
        organization: { name: "Acme Support", slug: "acme-support" },
        llm: { urlBase: "https://llm.example.test/v1", model: "model-a", apiKey: API_KEY },
        ...overrides,
    };
    const controlPath = join(paths.serverDir, ".fake-poph-control.json");
    const callsPath = join(paths.serverDir, ".fake-poph-calls.jsonl");
    const fakeStatePath = join(paths.serverDir, ".fake-poph-state.json");
    return {
        root,
        paths,
        options,
        controlPath,
        callsPath,
        fakeStatePath,
        setControl: (value) => {
            mkdirSync(paths.serverDir, { recursive: true, mode: 0o700 });
            writeFileSync(controlPath, `${JSON.stringify(value)}\n`, { mode: 0o600 });
        },
        calls: () => {
            if (!existsSync(callsPath)) {
                return [];
            }
            return readFileSync(callsPath, "utf8")
                .split("\n")
                .filter((line) => line.trim() !== "")
                .map((line) => JSON.parse(line) as FakeCall);
        },
        fakeState: () => {
            if (!existsSync(fakeStatePath)) {
                return { orgs: [], departments: [] };
            }
            return JSON.parse(readFileSync(fakeStatePath, "utf8")) as FakeState;
        },
        setFakeState: (value) => {
            writeFileSync(fakeStatePath, `${JSON.stringify(value)}\n`, { mode: 0o600 });
        },
    };
}

function secretValues(paths: ServerPaths, safeStorage: SafeStorageAdapter | null | undefined): string[] {
    const loaded = loadSecrets(paths.secretsPath, { safeStorage: safeStorage ?? null });
    if (!loaded.ok) {
        return [API_KEY, NEW_API_KEY];
    }
    return [loaded.record.cipherKey, loaded.record.adminToken ?? "", loaded.record.llmKey ?? "", API_KEY, NEW_API_KEY].filter(
        (value) => value !== "",
    );
}

function assertNoSecrets(text: string, values: readonly string[]): void {
    for (const value of values) {
        expect(text).not.toContain(value);
    }
}

function commandNames(calls: readonly FakeCall[]): (string | null)[] {
    return calls.map((call) => call.command);
}

describe("provisionLocalServer happy path", () => {
    it("runs every step in order and reports no secrets anywhere", async () => {
        const harness = createHarness();
        const events: ProvisionProgress[] = [];
        const result = await provisionLocalServer({
            ...harness.options,
            onProgress: (event) => events.push(event),
        });
        expect(result.ok).toBe(true);
        expect(result.cancelled).toBe(false);
        expect(result.error).toBeNull();
        expect(result.failedStep).toBeNull();
        expect(result.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        expect(result.state.port).toBe(7480);
        expect(result.state.version).toBe("0.3.0");
        expect(result.state.status).toBe("stopped");
        expect(result.state.lastError).toBeNull();
        expect(typeof result.state.updatedAt).toBe("string");
        expect(result.secretsBackend).toBe("safe_storage");
        expect(result.fallbackNotice).toBe(false);
        expect(result.steps.map((step) => step.step)).toEqual([...PROVISION_STEP_IDS]);
        expect(result.steps.every((step) => step.ok)).toBe(true);

        const loaded = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loaded.ok).toBe(true);
        if (!loaded.ok) {
            return;
        }
        const record = loaded.record;
        expect(Buffer.from(record.cipherKey, "base64")).toHaveLength(32);
        expect(record.llmKey).toBe(API_KEY);
        expect(record.adminToken).not.toBeNull();
        expect(record.adminToken?.startsWith("poph_gt_")).toBe(true);

        const secrets = secretValues(harness.paths, harness.options.safeStorage);
        expect(secrets.length).toBeGreaterThanOrEqual(3);

        expect(statSync(harness.paths.secretsPath).mode & 0o777).toBe(0o600);
        expect(statSync(harness.paths.configPath).mode & 0o777).toBe(0o600);
        expect(statSync(harness.paths.statePath).mode & 0o777).toBe(0o600);

        const configText = readFileSync(harness.paths.configPath, "utf8");
        expect(configText).toContain("[server]");
        expect(configText).toContain('address = "127.0.0.1"');
        expect(configText).toContain("port = 7480");
        expect(configText).toContain("[llm]");
        expect(configText).toContain('provider = "openai_compativel"');
        expect(configText).toContain('url_base = "https://llm.example.test/v1"');
        expect(configText).toContain('key_env = "POPH_DESKTOP_LLM_KEY"');
        expect(configText).toContain('model = "model-a"');
        expect(configText).toContain("[auth]");
        expect(configText).toContain('mode = "token"');
        expect(configText).toContain("[admin]");
        expect(configText).toContain('label = "desktop"');
        expect(configText).toContain('hash = "$argon2id$');
        assertNoSecrets(configText, secrets);

        const stateText = readFileSync(harness.paths.statePath, "utf8");
        assertNoSecrets(stateText, secrets);
        const secretsFileText = readFileSync(harness.paths.secretsPath, "utf8");
        assertNoSecrets(secretsFileText, secrets);

        const facts = parseConfigFacts(configText);
        expect(facts.port).toBe(7480);
        expect(facts.tokenHash?.startsWith("$argon2id$")).toBe(true);
        expect(facts.tokenLabel).toBe("desktop");

        for (const step of result.steps) {
            assertNoSecrets(step.output, secrets);
        }
        for (const event of events) {
            assertNoSecrets(event.output, secrets);
        }
        const tokenStep = result.steps.find((step) => step.step === "token");
        expect(tokenStep?.output).toContain("[hidden]");
        expect(tokenStep?.output).not.toContain(record.adminToken ?? "missing");

        const calls = harness.calls();
        expect(commandNames(calls)).toEqual([
            "version",
            "migrate",
            "model",
            "token",
            "org-show",
            "org-create",
            "department-list",
            "department-create",
        ]);
        for (const call of calls) {
            expect(call.args).toContain("--config");
            const configIndex = call.args.indexOf("--config");
            expect(call.args[configIndex + 1]).toBe(harness.paths.configPath);
            if (call.command === "version") {
                expect(call.args).toContain("--version");
            } else {
                expect(call.args).toContain("--json");
            }
        }
        const modelCall = calls.find((call) => call.command === "model");
        expect(modelCall?.args).toEqual([
            "--config",
            harness.paths.configPath,
            "model",
            "install",
            "--json",
        ]);
        const orgCall = calls.find((call) => call.command === "org-create");
        expect(orgCall?.args).toContain("--offline");
        expect(orgCall?.args).toContain("--slug");
        expect(orgCall?.args).toContain("acme-support");
        const departmentCall = calls.find((call) => call.command === "department-create");
        expect(departmentCall?.args).toContain("--offline");
        expect(departmentCall?.args).toContain("--org");
        expect(departmentCall?.args).toContain("Support");
        expect(harness.fakeState().orgs.map((org) => org.slug)).toEqual(["acme-support"]);
        expect(harness.fakeState().departments.map((department) => department.name)).toEqual(["Support"]);
        expect(events.map((event) => event.status)).toContain("completed");
    });
});

describe("resume after failure at each step", () => {
    for (const failedStep of PROVISION_STEP_IDS) {
        it(`resumes from the first unfinished step after ${failedStep} fails`, async () => {
            const harness = createHarness();
            const failedIndex = PROVISION_STEP_IDS.indexOf(failedStep);
            const expectedCompleted = PROVISION_STEP_IDS.slice(0, failedIndex);
            let configBlocked = false;
            if (failedStep === "check") {
                harness.setControl({ fail: ["version"] });
            } else if (failedStep === "config") {
                mkdirSync(harness.paths.configPath, { recursive: true });
                configBlocked = true;
            } else if (failedStep === "migrate") {
                harness.setControl({ fail: ["migrate"] });
            } else if (failedStep === "model") {
                harness.setControl({ fail: ["model"] });
            } else if (failedStep === "token") {
                harness.setControl({ fail: ["token"] });
            } else {
                harness.setControl({ fail: ["org-create"] });
            }
            const first = await provisionLocalServer(harness.options);
            expect(first.ok).toBe(false);
            expect(first.cancelled).toBe(false);
            expect(first.failedStep).toBe(failedStep);
            expect(first.error?.step).toBe(failedStep);
            expect(first.state.completedSteps).toEqual(expectedCompleted);
            expect(first.steps).toHaveLength(failedIndex + 1);
            expect(first.state.lastError).not.toBeNull();
            const storedAfterFailure = readLocalServerState(harness.paths.statePath);
            expect(storedAfterFailure.completedSteps).toEqual(expectedCompleted);
            expect(storedAfterFailure.lastError).toBe(first.state.lastError);
            const secretCheck = secretValues(harness.paths, harness.options.safeStorage);
            expect(first.error?.message ?? "").not.toContain(API_KEY);
            assertNoSecrets(readFileSync(harness.paths.statePath, "utf8"), secretCheck);
            const cipherBefore = (() => {
                const loaded = loadSecrets(harness.paths.secretsPath, {
                    safeStorage: harness.options.safeStorage ?? null,
                });
                return loaded.ok ? loaded.record.cipherKey : null;
            })();
            const callsBefore = harness.calls();
            const countsBefore = new Map<string, number>();
            for (const call of callsBefore) {
                const key = call.command ?? "unknown";
                countsBefore.set(key, (countsBefore.get(key) ?? 0) + 1);
            }
            if (configBlocked) {
                rmSync(harness.paths.configPath, { recursive: true, force: true });
            } else {
                harness.setControl({ fail: [] });
            }
            const second = await provisionLocalServer(harness.options);
            expect(second.ok).toBe(true);
            expect(second.error).toBeNull();
            expect(second.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
            expect(second.state.lastError).toBeNull();
            const callsAfter = harness.calls();
            const callsAfterResume = callsAfter.slice(callsBefore.length);
            const earlierNames = PROVISION_STEP_IDS.slice(0, failedIndex).flatMap((step) => {
                if (step === "check") {
                    return ["version", "doctor"];
                }
                if (step === "config") {
                    return [];
                }
                if (step === "migrate") {
                    return ["migrate"];
                }
                if (step === "model") {
                    return ["model"];
                }
                if (step === "token") {
                    return ["token"];
                }
                return ["org-show", "org-create", "department-list", "department-create"];
            });
            for (const name of earlierNames) {
                const after = callsAfterResume.filter((call) => call.command === name).length;
                if (name === "token" || name === "org-show" || name === "org-create" || name === "department-list" || name === "department-create") {
                    if (failedIndex > PROVISION_STEP_IDS.indexOf(name === "token" ? "token" : "organization")) {
                        expect(after).toBe(0);
                    }
                    continue;
                }
                expect(after).toBe(0);
            }
            const loadedAfter = loadSecrets(harness.paths.secretsPath, {
                safeStorage: harness.options.safeStorage ?? null,
            });
            expect(loadedAfter.ok).toBe(true);
            if (loadedAfter.ok && cipherBefore !== null) {
                expect(loadedAfter.record.cipherKey).toBe(cipherBefore);
            }
            const countsAfter = new Map<string, number>();
            for (const call of callsAfter) {
                const key = call.command ?? "unknown";
                countsAfter.set(key, (countsAfter.get(key) ?? 0) + 1);
            }
            if (failedStep === "token") {
                expect(countsAfter.get("token") ?? 0).toBe((countsBefore.get("token") ?? 0) + 1);
            }
            if (failedStep === "organization") {
                expect(countsAfter.get("token") ?? 0).toBe(countsBefore.get("token") ?? 0);
                expect(countsAfter.get("org-create") ?? 0).toBe((countsBefore.get("org-create") ?? 0) + 1);
            }
        });
    }
});

describe("focused provisioning", () => {
    it("skips the token step when a hash already exists", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const loadedBefore = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedBefore.ok).toBe(true);
        if (!loadedBefore.ok) {
            return;
        }
        const configBefore = readFileSync(harness.paths.configPath, "utf8");
        const tokenCallsBefore = harness.calls().filter((call) => call.command === "token").length;
        const outcome = await runProvisionStep("token", harness.options);
        expect(outcome.ok).toBe(true);
        expect(outcome.skipped).toBe(true);
        expect(harness.calls().filter((call) => call.command === "token").length).toBe(tokenCallsBefore);
        const loadedAfter = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedAfter.ok).toBe(true);
        if (loadedAfter.ok) {
            expect(loadedAfter.record.adminToken).toBe(loadedBefore.record.adminToken);
            expect(loadedAfter.record.cipherKey).toBe(loadedBefore.record.cipherKey);
        }
        expect(readFileSync(harness.paths.configPath, "utf8")).toBe(configBefore);
    });

    it("recovers after a crash that lost state.json", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const loadedBefore = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedBefore.ok).toBe(true);
        if (!loadedBefore.ok) {
            return;
        }
        rmSync(harness.paths.statePath);
        const second = await provisionLocalServer(harness.options);
        expect(second.ok).toBe(true);
        expect(second.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        const names = commandNames(harness.calls());
        expect(names.filter((name) => name === "token")).toHaveLength(1);
        expect(names.filter((name) => name === "org-create")).toHaveLength(1);
        expect(names.filter((name) => name === "department-create")).toHaveLength(1);
        const loadedAfter = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedAfter.ok).toBe(true);
        if (loadedAfter.ok) {
            expect(loadedAfter.record.cipherKey).toBe(loadedBefore.record.cipherKey);
            expect(loadedAfter.record.adminToken).toBe(loadedBefore.record.adminToken);
        }
    });

    it("skips org creation when the slug exists and still creates a missing department", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const state = harness.fakeState();
        harness.setFakeState({ orgs: state.orgs, departments: [] });
        const orgCallsBefore = harness.calls().filter((call) => call.command === "org-create").length;
        const second = await runProvisionStep("organization", harness.options);
        expect(second.ok).toBe(true);
        expect(second.skipped).toBe(false);
        expect(harness.calls().filter((call) => call.command === "org-create").length).toBe(orgCallsBefore);
        expect(harness.fakeState().departments.map((department) => department.name)).toEqual(["Support"]);
        const deptCallsBefore = harness.calls().filter((call) => call.command === "department-create").length;
        const third = await runProvisionStep("organization", harness.options);
        expect(third.ok).toBe(true);
        expect(third.skipped).toBe(true);
        expect(harness.calls().filter((call) => call.command === "department-create").length).toBe(deptCallsBefore);
    });

    it("skips the model step by choice", async () => {
        const harness = createHarness({ skipModel: true });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(true);
        expect(result.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        expect(commandNames(harness.calls())).not.toContain("model");
        const modelStep = result.steps.find((step) => step.step === "model");
        expect(modelStep?.skipped).toBe(true);
        expect(modelStep?.output).toContain("skipped");
    });

    it("uses the 0600 fallback when safeStorage is unavailable", async () => {
        const harness = createHarness({ safeStorage: null });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(true);
        expect(result.secretsBackend).toBe("file_0600");
        expect(result.fallbackNotice).toBe(true);
        expect(statSync(harness.paths.secretsPath).mode & 0o777).toBe(0o600);
        const loaded = loadSecrets(harness.paths.secretsPath, { safeStorage: null });
        expect(loaded.ok).toBe(true);
        if (loaded.ok) {
            expect(loaded.backend).toBe("file_0600");
            expect(loaded.fallbackNotice).toBe(true);
        }
        const secrets = secretValues(harness.paths, null);
        assertNoSecrets(readFileSync(harness.paths.secretsPath, "utf8"), secrets);
        assertNoSecrets(readFileSync(harness.paths.configPath, "utf8"), secrets);
        assertNoSecrets(readFileSync(harness.paths.statePath, "utf8"), secrets);
    });

    it("uses the 0600 fallback on a basic_text backend", async () => {
        const harness = createHarness({ safeStorage: createSafeStorage({ selectedBackend: "basic_text" }) });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(true);
        expect(result.secretsBackend).toBe("file_0600");
        expect(result.fallbackNotice).toBe(true);
    });

    it("redacts secrets from failed command output and state", async () => {
        const harness = createHarness();
        harness.setControl({
            fail: ["migrate"],
            leakVars: ["POPH_CIPHER_KEY", "POPH_DESKTOP_LLM_KEY"],
        });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(false);
        expect(result.failedStep).toBe("migrate");
        const loaded = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loaded.ok).toBe(true);
        if (!loaded.ok) {
            return;
        }
        const secrets = [loaded.record.cipherKey, loaded.record.llmKey ?? API_KEY, API_KEY];
        expect(result.error?.message).toContain("[hidden]");
        assertNoSecrets(result.error?.message ?? "", secrets);
        for (const step of result.steps) {
            assertNoSecrets(step.output, secrets);
        }
        assertNoSecrets(readFileSync(harness.paths.statePath, "utf8"), secrets);
        expect(readFileSync(harness.paths.statePath, "utf8")).toContain("[hidden]");
        harness.setControl({ fail: [] });
        const resumed = await provisionLocalServer(harness.options);
        expect(resumed.ok).toBe(true);
    });

    it("updates the provider configuration without rotating secrets or the token", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const loadedBefore = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedBefore.ok).toBe(true);
        if (!loadedBefore.ok) {
            return;
        }
        const factsBefore = parseConfigFacts(readFileSync(harness.paths.configPath, "utf8"));
        const tokenCallsBefore = harness.calls().filter((call) => call.command === "token").length;
        const updatedOptions: ProvisionOptions = {
            ...harness.options,
            llm: { urlBase: "https://new.example.test/v1", model: "model-b", apiKey: NEW_API_KEY },
        };
        const outcome = await runProvisionStep("config", updatedOptions);
        expect(outcome.ok).toBe(true);
        const configText = readFileSync(harness.paths.configPath, "utf8");
        expect(configText).toContain('url_base = "https://new.example.test/v1"');
        expect(configText).toContain('model = "model-b"');
        expect(configText).toContain('key_env = "POPH_DESKTOP_LLM_KEY"');
        expect(parseConfigFacts(configText).tokenHash).toBe(factsBefore.tokenHash);
        const loadedAfter = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedAfter.ok).toBe(true);
        if (loadedAfter.ok) {
            expect(loadedAfter.record.cipherKey).toBe(loadedBefore.record.cipherKey);
            expect(loadedAfter.record.adminToken).toBe(loadedBefore.record.adminToken);
            expect(loadedAfter.record.llmKey).toBe(NEW_API_KEY);
        }
        assertNoSecrets(configText, [API_KEY, NEW_API_KEY, loadedBefore.record.cipherKey, loadedBefore.record.adminToken ?? ""]);
        const tokenCheck = await runProvisionStep("token", updatedOptions);
        expect(tokenCheck.ok).toBe(true);
        expect(tokenCheck.skipped).toBe(true);
        expect(harness.calls().filter((call) => call.command === "token").length).toBe(tokenCallsBefore);
    });

    it("recreates a missing config and token hash while keeping the cipher key", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const loadedBefore = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedBefore.ok).toBe(true);
        if (!loadedBefore.ok) {
            return;
        }
        rmSync(harness.paths.configPath);
        const second = await provisionLocalServer(harness.options);
        expect(second.ok).toBe(true);
        expect(second.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        const loadedAfter = loadSecrets(harness.paths.secretsPath, {
            safeStorage: harness.options.safeStorage ?? null,
        });
        expect(loadedAfter.ok).toBe(true);
        if (loadedAfter.ok) {
            expect(loadedAfter.record.cipherKey).toBe(loadedBefore.record.cipherKey);
            expect(loadedAfter.record.adminToken).not.toBe(loadedBefore.record.adminToken);
        }
        expect(parseConfigFacts(readFileSync(harness.paths.configPath, "utf8")).tokenHash).not.toBeNull();
    });
});

describe("cancellation", () => {
    it("cancels a running step and resumes without repeating finished steps", async () => {
        const harness = createHarness();
        harness.setControl({ delayMs: { migrate: 500 } });
        const controller = new AbortController();
        const events: ProvisionProgress[] = [];
        const first = await provisionLocalServer({
            ...harness.options,
            signal: controller.signal,
            onProgress: (event) => {
                events.push(event);
                if (event.step === "migrate" && event.status === "started") {
                    controller.abort();
                }
            },
        });
        expect(first.ok).toBe(false);
        expect(first.cancelled).toBe(true);
        expect(first.failedStep).toBe("migrate");
        expect(first.error?.code).toBe("cancelled");
        expect(first.state.completedSteps).toEqual(["check", "config"]);
        expect(first.state.lastError).toBeNull();
        expect(readLocalServerState(harness.paths.statePath).completedSteps).toEqual(["check", "config"]);
        expect(readLocalServerState(harness.paths.statePath).lastError).toBeNull();
        expect(events.some((event) => event.step === "migrate" && event.status === "failed")).toBe(true);
        expect(commandNames(harness.calls())).not.toContain("model");
        expect(commandNames(harness.calls())).not.toContain("token");
        expect(commandNames(harness.calls())).not.toContain("org-show");
        harness.setControl({ delayMs: {} });
        const resumed = await provisionLocalServer(harness.options);
        expect(resumed.ok).toBe(true);
        expect(resumed.state.completedSteps).toEqual([...PROVISION_STEP_IDS]);
        expect(harness.calls().filter((call) => call.command === "token")).toHaveLength(1);
    });

    it("does not start any step when the signal is already aborted", async () => {
        const harness = createHarness();
        const controller = new AbortController();
        controller.abort();
        const result = await provisionLocalServer({ ...harness.options, signal: controller.signal });
        expect(result.ok).toBe(false);
        expect(result.cancelled).toBe(true);
        expect(result.steps).toEqual([]);
        expect(result.state.completedSteps).toEqual([]);
        expect(harness.calls()).toEqual([]);
    });
});

describe("check failures", () => {
    it("fails when the disk is below the minimum", async () => {
        const harness = createHarness({ freeDiskBytes: () => 10 });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(false);
        expect(result.failedStep).toBe("check");
        expect(result.error?.code).toBe("insufficient_disk");
        expect(result.state.completedSteps).toEqual([]);
        expect(readFileSync(harness.paths.statePath, "utf8")).toContain("free disk space");
    });

    it("fails when the binary is missing", async () => {
        const harness = createHarness({ pophBinary: "/nonexistent/poph-binary" });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(false);
        expect(result.failedStep).toBe("check");
        expect(result.error?.code).toBe("binary_unavailable");
    });

    it("fails when no port is free", async () => {
        const harness = createHarness({ portProbe: () => false });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(false);
        expect(result.failedStep).toBe("check");
        expect(result.error?.code).toBe("no_free_port");
    });

    it("runs doctor when a configuration already exists", async () => {
        const harness = createHarness();
        const first = await provisionLocalServer(harness.options);
        expect(first.ok).toBe(true);
        const outcome = await runProvisionStep("check", harness.options);
        expect(outcome.ok).toBe(true);
        const names = commandNames(harness.calls());
        expect(names.filter((name) => name === "doctor")).toHaveLength(1);
        expect(names.filter((name) => name === "version")).toHaveLength(2);
    });

    it("validates organization names and slugs", async () => {
        const harness = createHarness({ organization: { name: "Q", slug: "Q Bad!" } });
        const result = await provisionLocalServer(harness.options);
        expect(result.ok).toBe(false);
        expect(result.failedStep).toBe("organization");
        expect(result.error?.code).toBe("invalid_organization");
        expect(result.state.completedSteps).toEqual(["check", "config", "migrate", "model", "token"]);
        expect(commandNames(harness.calls())).not.toContain("org-create");
    });
});

describe("state and config helpers", () => {
    it("derives organization slugs like the CLI", () => {
        expect(deriveOrganizationSlug("My organization")).toBe("my-organization");
        expect(deriveOrganizationSlug("Caf\u00e9 S\u00e3o Paulo")).toBe("cafe-sao-paulo");
        expect(deriveOrganizationSlug("  A -- B  ")).toBe("a-b");
        expect(deriveOrganizationSlug("1234567890".repeat(10))).toHaveLength(64);
        expect(deriveOrganizationSlug("!!")).toBe("");
        expect(isValidOrganizationSlug("acme-support")).toBe(true);
        expect(isValidOrganizationSlug("ab")).toBe(false);
        expect(isValidOrganizationSlug("Acme")).toBe(false);
        expect(isValidOrganizationSlug("bad slug")).toBe(false);
    });

    it("parses config facts and replaces the admin section idempotently", () => {
        const base = [
            "[server]",
            'address = "127.0.0.1"',
            "port = 7485",
            "",
            "[llm]",
            'model = "m"',
            "",
        ].join("\n");
        const first = applyTokenHash(base, "$argon2id$abc$def", "desktop");
        expect(parseConfigFacts(first)).toEqual({
            port: 7485,
            tokenHash: "$argon2id$abc$def",
            tokenLabel: "desktop",
        });
        const second = applyTokenHash(first, "$argon2id$new$hash", "owner");
        expect(parseConfigFacts(second)).toEqual({
            port: 7485,
            tokenHash: "$argon2id$new$hash",
            tokenLabel: "owner",
        });
        expect(second.match(/\[admin\]/g)).toHaveLength(1);
        expect(second).toContain("[llm]");
        expect(second).toContain('model = "m"');
        expect(second).not.toContain("$argon2id$abc$def");
    });

    it("reads and writes state with validation and 0600 permissions", () => {
        const harness = createHarness();
        expect(readLocalServerState(harness.paths.statePath)).toEqual({
            status: "stopped",
            port: null,
            version: null,
            lastError: null,
            updatedAt: null,
            completedSteps: [],
        });
        writeFileSync(harness.paths.statePath, "not json");
        expect(readLocalServerState(harness.paths.statePath).completedSteps).toEqual([]);
        const state: LocalServerState = {
            status: "failed",
            port: 7482,
            version: "0.1.0",
            lastError: "boom",
            updatedAt: "2026-12-20T00:00:00.000Z",
            completedSteps: ["token", "check", "bogus" as LocalServerState["completedSteps"][number]],
        };
        writeLocalServerState(harness.paths.statePath, state);
        expect(statSync(harness.paths.statePath).mode & 0o777).toBe(0o600);
        expect(readLocalServerState(harness.paths.statePath)).toEqual({
            status: "failed",
            port: 7482,
            version: "0.1.0",
            lastError: "boom",
            updatedAt: "2026-12-20T00:00:00.000Z",
            completedSteps: ["check", "token"],
        });
    });
});

describe("testLlmConnection", () => {
    it("uses GET {url_base}/models with a five second default timeout", async () => {
        expect(LLM_TEST_TIMEOUT_MS).toBe(5000);
        const seen: { url: string; init: RequestInit | undefined }[] = [];
        const fakeFetch = (async (input: string | URL | Request, init?: RequestInit): Promise<Response> => {
            seen.push({ url: typeof input === "string" ? input : input.toString(), init });
            return new Response(JSON.stringify({ data: [{ id: "a" }, { id: "b" }] }), { status: 200 });
        }) as unknown as typeof fetch;
        const result = await testLlmConnection({
            urlBase: "https://api.example.test/v1/",
            apiKey: "sk-connection-secret",
            fetch: fakeFetch,
        });
        expect(result).toEqual({ ok: true, status: 200, modelCount: 2 });
        expect(seen).toHaveLength(1);
        expect(seen[0]?.url).toBe("https://api.example.test/v1/models");
        expect(seen[0]?.init?.method).toBe("GET");
        expect((seen[0]?.init?.headers as Record<string, string>)["Authorization"]).toBe(
            "Bearer sk-connection-secret",
        );
        expect(seen[0]?.init?.signal).toBeInstanceOf(AbortSignal);
    });

    it("omits authorization when no key is configured", async () => {
        let headers: Record<string, string> = {};
        const fakeFetch = (async (_input: string | URL | Request, init?: RequestInit): Promise<Response> => {
            headers = init?.headers as Record<string, string>;
            return new Response("{}", { status: 200 });
        }) as unknown as typeof fetch;
        const result = await testLlmConnection({ urlBase: "http://127.0.0.1:9/v1", fetch: fakeFetch });
        expect(result).toEqual({ ok: true, status: 200, modelCount: null });
        expect(headers["Authorization"]).toBeUndefined();
    });

    it("reports HTTP errors without exposing the key", async () => {
        const fakeFetch = (async (): Promise<Response> => new Response("nope", { status: 401 })) as unknown as typeof fetch;
        const result = await testLlmConnection({
            urlBase: "https://api.example.test/v1",
            apiKey: "sk-connection-secret",
            fetch: fakeFetch,
        });
        expect(result).toEqual({
            ok: false,
            code: "http_error",
            status: 401,
            message: "provider answered HTTP 401",
        });
        expect(JSON.stringify(result)).not.toContain("sk-connection-secret");
    });

    it("reports unreachable providers without exposing the key", async () => {
        const fakeFetch = (async (): Promise<Response> => {
            throw new Error("connect failed for sk-connection-secret");
        }) as unknown as typeof fetch;
        const result = await testLlmConnection({
            urlBase: "https://api.example.test/v1",
            apiKey: "sk-connection-secret",
            fetch: fakeFetch,
        });
        expect(result.ok).toBe(false);
        if (result.ok) {
            return;
        }
        expect(result.code).toBe("unreachable");
        expect(result.message).toContain("[hidden]");
        expect(result.message).not.toContain("sk-connection-secret");
    });

    it("times out a hanging request", async () => {
        const fakeFetch = (async (): Promise<Response> => new Promise<Response>(() => undefined)) as unknown as typeof fetch;
        const started = Date.now();
        const result = await testLlmConnection({
            urlBase: "https://api.example.test/v1",
            apiKey: "sk-connection-secret",
            timeoutMs: 30,
            fetch: fakeFetch,
        });
        expect(result.ok).toBe(false);
        if (result.ok) {
            return;
        }
        expect(result.code).toBe("timeout");
        expect(Date.now() - started).toBeLessThan(2000);
    });

    it("rejects malformed provider addresses", async () => {
        for (const urlBase of ["", "not-a-url", "ftp://host/v1", "https://user:pass@host/v1"]) {
            const result = await testLlmConnection({ urlBase });
            expect(result.ok).toBe(false);
            if (!result.ok) {
                expect(result.code).toBe("invalid_url");
            }
        }
    });

    it("performs a real GET against a local OpenAI-compatible stub", async () => {
        let seenPath: string | null = null;
        let seenAuthorization: string | undefined;
        const server = createServer((request, response) => {
            seenPath = request.url ?? null;
            seenAuthorization = request.headers.authorization;
            response.writeHead(200, { "Content-Type": "application/json" });
            response.end(JSON.stringify({ data: [{ id: "stub" }] }));
        });
        const port = await new Promise<number>((resolvePromise, rejectPromise) => {
            server.once("error", rejectPromise);
            server.listen(0, "127.0.0.1", () => {
                const address = server.address();
                if (address === null || typeof address === "string") {
                    rejectPromise(new Error("no port"));
                    return;
                }
                resolvePromise(address.port);
            });
        });
        try {
            const result = await testLlmConnection({
                urlBase: `http://127.0.0.1:${port}/v1`,
                apiKey: "sk-local-stub",
            });
            expect(result).toEqual({ ok: true, status: 200, modelCount: 1 });
            expect(seenPath).toBe("/v1/models");
            expect(seenAuthorization).toBe("Bearer sk-local-stub");
        } finally {
            await new Promise<void>((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        }
    });
});
