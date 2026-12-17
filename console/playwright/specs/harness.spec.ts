import { expect, test } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { ApiClient } from "../harness/api";
import {
    LOCAL_STACK_DIR,
    assertDataDirectoryAllowed,
    assertNotLocalStackPath,
    assertPortAllowed,
    probeLocalStackHealthz,
} from "../harness/guards";
import { installModel, modelCacheDir, modelReady } from "../harness/model";
import { FORBIDDEN_PORTS, getFreePort, isPortAllowed } from "../harness/ports";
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
    for (let attempt = 0; attempt < 3; attempt += 1) {
        const port = await getFreePort();
        expect(FORBIDDEN_PORTS.includes(port)).toBe(false);
    }
    expect(() => assertNotLocalStackPath(join(LOCAL_STACK_DIR, "data"))).toThrow();
    expect(() => assertDataDirectoryAllowed(join(LOCAL_STACK_DIR, "data"))).toThrow();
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
