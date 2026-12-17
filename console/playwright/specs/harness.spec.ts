import { expect, test } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { chmodSync, cpSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { ApiClient } from "../harness/api";
import {
    LOCAL_STACK_DIR,
    assertDataDirectoryAllowed,
    assertNotLocalStackPath,
    assertPortAllowed,
    assertTmpdirAllowed,
    probeLocalStackHealthz,
} from "../harness/guards";
import { installModel, modelCacheDir, modelReady } from "../harness/model";
import { FORBIDDEN_PORTS, OLD_PROOF_PORTS, getFreePort, isPortAllowed } from "../harness/ports";
import { harnessBinaryPath, startHarness, type Harness } from "../harness/poph";
import { createAgent, createDepartment, createOrg, setDepartmentMembers } from "../harness/seed";
import { createIdentity, type Identity } from "../stubs/identity";
import { startLlmStub, type LlmStub } from "../stubs/llm";

interface CapabilitiesBody {
    search: { ready: boolean };
    llm: { configured: boolean };
}

interface IsolationBody {
    localStack: { unchanged: boolean };
    healthz18491: {
        before: { status: number | null };
        after: { status: number | null };
    };
}

interface MembersBody {
    items: { department_id: string; actor_ids: string[] }[];
}

const TEST_TIMEOUT_MS = 600_000;

let binary = "";
let llm: LlmStub | undefined;
let identity: Identity | undefined;
let outDir = "";

function uniqueSlug(prefix: string): string {
    return `${prefix}-${randomUUID().slice(0, 8)}`;
}

async function startInstance(modelsDir: string | null): Promise<Harness> {
    return startHarness({
        binary,
        llmUrl: (llm as LlmStub).url,
        llmModel: (llm as LlmStub).model,
        evolutionUrl: null,
        jwksFile: (identity as Identity).jwksFile,
        issuer: (identity as Identity).issuer,
        audience: (identity as Identity).audience,
        modelsDir,
        assistant: true,
        plugins: false,
        outDir,
    });
}

async function healthStatus(baseUrl: string): Promise<number> {
    const response = await fetch(`${baseUrl}/healthz`);
    await response.text();
    return response.status;
}

test.beforeAll(async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    binary = harnessBinaryPath();
    llm = await startLlmStub();
    identity = await createIdentity();
    const fromEnv = (process.env.POPH_E2E_OUT ?? "").trim();
    outDir =
        fromEnv === ""
            ? mkdtempSync(join(tmpdir(), "poph-e2e-harness-out-"))
            : fromEnv;
    await installModel(binary);
    expect(modelReady(modelCacheDir())).toBe(true);
});

test.afterAll(async () => {
    if (llm !== undefined) {
        await llm.stop();
    }
});

test("harness boots two isolated instances on distinct ports", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    const withModel = await startInstance(modelCacheDir());
    const withoutModel = await startInstance(null);
    try {
        expect(new Set([withModel.baseUrl, withoutModel.baseUrl]).size).toBe(2);
        expect(new URL(withModel.baseUrl).port).not.toBe(new URL(withoutModel.baseUrl).port);
        expect(await healthStatus(withModel.baseUrl)).toBe(200);
        expect(await healthStatus(withoutModel.baseUrl)).toBe(200);
    } finally {
        await withoutModel.stop();
        await withModel.stop();
    }
    for (const instance of [withModel, withoutModel]) {
        const configPath = join(dirname(instance.dataDir), "poph.toml");
        const probe = spawnSync("pgrep", ["-f", configPath], { encoding: "utf8" });
        expect(probe.status, `leftover process for ${configPath}`).toBe(1);
    }
    const isolationPath = join(outDir, "isolation.json");
    expect(existsSync(isolationPath)).toBe(true);
    const isolation = JSON.parse(readFileSync(isolationPath, "utf8")) as IsolationBody;
    expect(isolation.healthz18491.before.status).toBe(200);
    expect(isolation.healthz18491.after.status).toBe(200);
    expect(isolation.localStack.unchanged).toBe(true);
});

test("harness guards refuse forbidden ports and the local stack path", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    for (const port of FORBIDDEN_PORTS) {
        expect(isPortAllowed(port)).toBe(false);
        expect(() => assertPortAllowed(port)).toThrow();
    }
    for (const port of OLD_PROOF_PORTS) {
        expect(isPortAllowed(port)).toBe(false);
        expect(() => assertPortAllowed(port)).toThrow();
    }
    for (let attempt = 0; attempt < 3; attempt += 1) {
        const port = await getFreePort();
        expect(FORBIDDEN_PORTS.includes(port)).toBe(false);
    }
    expect(() => assertNotLocalStackPath(join(LOCAL_STACK_DIR, "data"))).toThrow();
    expect(() => assertDataDirectoryAllowed(join(LOCAL_STACK_DIR, "data"))).toThrow();
    expect(() => assertDataDirectoryAllowed(tmpdir())).toThrow();
    expect(() => assertDataDirectoryAllowed(join(tmpdir(), "arbitrary-e2e-dir"))).toThrow();
    const allowed = mkdtempSync(join(tmpdir(), "poph-e2e-guard-"));
    try {
        expect(() => assertDataDirectoryAllowed(join(allowed, "data"))).not.toThrow();
    } finally {
        rmSync(allowed, { recursive: true, force: true });
    }
    const probe = await probeLocalStackHealthz();
    expect(probe.status).toBe(200);
});

test("harness reports search ready only with the model cache", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    const withModel = await startInstance(modelCacheDir());
    try {
        const api = new ApiClient(withModel.baseUrl);
        const org = await createOrg(api, withModel.globalToken, {
            name: "E2E Capabilities Org",
            slug: uniqueSlug("e2e-capabilities"),
            externalTenantId: uniqueSlug("tenant"),
        });
        const capabilities = await api.request<CapabilitiesBody>(
            "GET",
            `/admin/v1/orgs/${org.id}/capabilities`,
            withModel.globalToken,
        );
        expect(capabilities.search.ready).toBe(true);
    } finally {
        await withModel.stop();
    }
    const withoutModel = await startInstance(null);
    try {
        const api = new ApiClient(withoutModel.baseUrl);
        const org = await createOrg(api, withoutModel.globalToken, {
            name: "E2E No Model Org",
            slug: uniqueSlug("e2e-no-model"),
            externalTenantId: uniqueSlug("tenant"),
        });
        const capabilities = await api.request<CapabilitiesBody>(
            "GET",
            `/admin/v1/orgs/${org.id}/capabilities`,
            withoutModel.globalToken,
        );
        expect(capabilities.search.ready).toBe(false);
    } finally {
        await withoutModel.stop();
    }
});

test("harness seed creates org department members and agent", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    const instance = await startInstance(null);
    try {
        const api = new ApiClient(instance.baseUrl);
        const tenant = uniqueSlug("tenant");
        const org = await createOrg(api, instance.globalToken, {
            name: "E2E Seed Org",
            slug: uniqueSlug("e2e-seed"),
            externalTenantId: tenant,
        });
        expect(org.external_tenant_id).toBe(tenant);
        const department = await createDepartment(api, instance.globalToken, org.id, {
            name: "Support",
        });
        await setDepartmentMembers(api, instance.globalToken, org.id, department.id, [
            "user:e2e-seed-1",
        ]);
        const members = await api.request<MembersBody>(
            "GET",
            `/admin/v1/orgs/${org.id}/members`,
            instance.globalToken,
        );
        const entry = members.items.find((item) => item.department_id === department.id);
        expect(entry?.actor_ids).toContain("user:e2e-seed-1");
        const agent = await createAgent(api, instance.globalToken, org.id, {
            name: "E2E Seed Agent",
            slug: uniqueSlug("e2e-agent"),
            departmentId: department.id,
        });
        expect(agent.id).not.toBe("");
        expect(agent.default_department_id).toBe(department.id);
    } finally {
        await instance.stop();
    }
});

async function withEnv(
    values: Record<string, string>,
    run: () => Promise<void>,
): Promise<void> {
    const saved = new Map<string, string | undefined>();
    for (const name of Object.keys(values)) {
        saved.set(name, process.env[name]);
    }
    for (const [name, value] of Object.entries(values)) {
        process.env[name] = value;
    }
    try {
        await run();
    } finally {
        for (const [name, value] of saved) {
            if (value === undefined) {
                delete process.env[name];
            } else {
                process.env[name] = value;
            }
        }
    }
}

test("harness refuses a TMPDIR under the local stack without creating anything", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    const stackTmp = join(LOCAL_STACK_DIR, "tmp");
    const before = existsSync(stackTmp) ? readdirSync(stackTmp).sort() : [];
    await withEnv({ TMPDIR: stackTmp }, async () => {
        expect(() => assertTmpdirAllowed()).toThrow();
        await expect(startInstance(null)).rejects.toThrow();
    });
    const after = existsSync(stackTmp) ? readdirSync(stackTmp).sort() : [];
    expect(after).toEqual(before);
});

test("harness refuses LLM key env names colliding with managed variables", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    for (const name of ["PATH", "HOME", "POPH_CONFIG", "POPH_CIPHER_KEY", "9BAD"]) {
        await withEnv({ POPH_E2E_LLM_KEY_ENV: name }, async () => {
            await expect(startInstance(null)).rejects.toThrow();
        });
    }
});

test("harness always uses disposable secrets and a sanitized model env", async () => {
    test.setTimeout(TEST_TIMEOUT_MS);
    const workDir = mkdtempSync(join(tmpdir(), "poph-e2e-fakebin-"));
    const recordPrefix = join(workDir, "env-record");
    const wrapper = join(workDir, "poph-wrapper");
    const script = [
        "#!/bin/sh",
        `env > ${JSON.stringify(recordPrefix)}.$$.txt`,
        `exec ${JSON.stringify(binary)} "$@"`,
        "",
    ].join("\n");
    writeFileSync(wrapper, script, { mode: 0o755 });
    chmodSync(wrapper, 0o755);
    const modelsDir = mkdtempSync(join(tmpdir(), "poph-e2e-models-"));
    for (const file of ["model_int8.onnx", "tokenizer.json"]) {
        cpSync(join(modelCacheDir(), file), join(modelsDir, file));
    }
    try {
        await withEnv(
            {
                POPH_CIPHER_KEY: "sentinel-cipher-real",
                EVOLUTION_API_KEY: "sentinel-evo-real",
                POPH_MEDIA_SIGNING_KEY: "sentinel-media-real",
                POPH_E2E_LLM_KEY: "sentinel-llm-real",
                POPH_CONFIG: "/sentinel/poph-config.toml",
                POPH_DATA_DIRECTORY: "/sentinel/data",
            },
            async () => {
                await installModel(wrapper, modelsDir);
                const instance = await startHarness({
                    binary: wrapper,
                    llmUrl: (llm as LlmStub).url,
                    llmModel: (llm as LlmStub).model,
                    evolutionUrl: null,
                    jwksFile: (identity as Identity).jwksFile,
                    issuer: (identity as Identity).issuer,
                    audience: (identity as Identity).audience,
                    modelsDir,
                    assistant: false,
                    plugins: false,
                    outDir,
                });
                try {
                    expect(await healthStatus(instance.baseUrl)).toBe(200);
                } finally {
                    await instance.stop();
                }
            },
        );
        const records = readdirSync(workDir)
            .filter((name) => name.startsWith("env-record."))
            .map((name) => readFileSync(join(workDir, name), "utf8"));
        expect(records.length).toBeGreaterThanOrEqual(2);
        const combined = records.join("\n");
        for (const sentinel of [
            "sentinel-cipher-real",
            "sentinel-evo-real",
            "sentinel-media-real",
            "sentinel-llm-real",
            "/sentinel/poph-config.toml",
            "/sentinel/data",
            "POPH_CONFIG=",
        ]) {
            expect(combined).not.toContain(sentinel);
        }
        expect(/POPH_CIPHER_KEY=e2e-[0-9a-f]{48}/.test(combined)).toBe(true);
        expect(/EVOLUTION_API_KEY=e2e-[0-9a-f]{48}/.test(combined)).toBe(true);
        expect(/POPH_MEDIA_SIGNING_KEY=e2e-[0-9a-f]{48}/.test(combined)).toBe(true);
        expect(/POPH_E2E_LLM_KEY=e2e-[0-9a-f]{48}/.test(combined)).toBe(true);
        expect(records.some((record) => !record.includes("POPH_CIPHER_KEY="))).toBe(true);
    } finally {
        rmSync(workDir, { recursive: true, force: true });
        rmSync(modelsDir, { recursive: true, force: true });
    }
});
