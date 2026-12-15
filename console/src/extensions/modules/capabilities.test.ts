import { describe, expect, it, vi } from "vitest";
import { loadModuleCapabilities, parseModuleCapabilities } from "./capabilities";
import { ModuleError } from "./contract";

const ORG = "org_1";
const OTHER_ORG = "org_2";
const API = "/v1/sample-mod/";

function jsonResponse(status: number, body: unknown): Response {
    return {
        status,
        ok: status >= 200 && status < 300,
        headers: new Headers({ "content-type": "application/json" }),
        text: async () =>
            typeof body === "string" ? body : JSON.stringify(body),
    } as unknown as Response;
}

function capability(orgId: string, status = "enabled"): Record<string, unknown> {
    return { org_id: orgId, status, abi: 1, features: ["items.read"] };
}

describe("parseModuleCapabilities", () => {
    it("accepts an enabled capability for the route org", () => {
        expect(parseModuleCapabilities(capability(ORG))).toEqual({
            status: "enabled",
            abi: 1,
            orgId: ORG,
            features: ["items.read"],
        });
    });

    it("throws on an abi mismatch when enabled", () => {
        expect(() =>
            parseModuleCapabilities({ ...capability(ORG), abi: 2 }),
        ).toThrowError(new ModuleError("incompatible_abi"));
    });

    it("maps a missing abi when enabled to unavailable", () => {
        const body = capability(ORG);
        delete body["abi"];
        expect(parseModuleCapabilities(body)).toEqual({
            status: "unavailable",
            abi: null,
            orgId: ORG,
            features: [],
        });
    });
});

describe("loadModuleCapabilities", () => {
    it("denies without a bearer and never calls fetch", async () => {
        const fetcher = vi.fn(async () => jsonResponse(200, capability(ORG)));
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => null,
            fetcher,
        });
        expect(result).toEqual({
            status: "denied",
            abi: null,
            orgId: null,
            features: [],
            code: "missing_bearer",
        });
        expect(fetcher).not.toHaveBeenCalled();
    });

    it("re-probes exactly once after refresh when the org differs", async () => {
        let bearer: string | null = "tok-other";
        const fetcher = vi.fn(async () =>
            jsonResponse(200, capability(bearer === "tok-good" ? ORG : OTHER_ORG)),
        );
        const refreshForTab = vi.fn(async (): Promise<string | null> => {
            bearer = "tok-good";
            return bearer;
        });
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => bearer,
            refreshForTab,
            fetcher,
        });
        expect(result.status).toBe("enabled");
        expect(result.orgId).toBe(ORG);
        expect(refreshForTab).toHaveBeenCalledTimes(1);
        expect(fetcher).toHaveBeenCalledTimes(2);
        const secondInit = (
            fetcher.mock.calls[1] as unknown as [string, RequestInit] | undefined
        )?.[1] as RequestInit;
        expect(new Headers(secondInit.headers).get("authorization")).toBe("Bearer tok-good");
    });

    it("denies after one re-probe when the org still differs", async () => {
        const fetcher = vi.fn(async () => jsonResponse(200, capability(OTHER_ORG)));
        const refreshForTab = vi.fn(async (): Promise<string | null> => "tok-other");
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => "tok-other",
            refreshForTab,
            fetcher,
        });
        expect(result).toEqual({
            status: "denied",
            abi: null,
            orgId: OTHER_ORG,
            features: [],
            code: "TENANT_MISMATCH",
        });
        expect(refreshForTab).toHaveBeenCalledTimes(1);
        expect(fetcher).toHaveBeenCalledTimes(2);
    });

    it("keeps the denial when refresh yields no token", async () => {
        const fetcher = vi.fn(async () => jsonResponse(200, capability(OTHER_ORG)));
        const refreshForTab = vi.fn(async (): Promise<string | null> => null);
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => "tok-other",
            refreshForTab,
            fetcher,
        });
        expect(result.status).toBe("denied");
        expect(result.code).toBe("TENANT_MISMATCH");
        expect(fetcher).toHaveBeenCalledTimes(1);
    });

    it("passes a disabled status through without refreshing", async () => {
        const fetcher = vi.fn(async () =>
            jsonResponse(200, capability(ORG, "disabled")),
        );
        const refreshForTab = vi.fn(async (): Promise<string | null> => "tok");
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => "tok",
            refreshForTab,
            fetcher,
        });
        expect(result.status).toBe("disabled");
        expect(refreshForTab).not.toHaveBeenCalled();
        expect(fetcher).toHaveBeenCalledTimes(1);
    });

    it("re-probes once after a bare 403", async () => {
        const fetcher = vi
            .fn()
            .mockResolvedValueOnce(jsonResponse(403, { error: { code: "denied" } }))
            .mockResolvedValueOnce(jsonResponse(200, capability(ORG)));
        const refreshForTab = vi.fn(async (): Promise<string | null> => "tok-good");
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => "tok-stale",
            refreshForTab,
            fetcher,
        });
        expect(result.status).toBe("enabled");
        expect(fetcher).toHaveBeenCalledTimes(2);
    });

    it("denies an enabled capability without an org id", async () => {
        const body = capability(ORG);
        delete body["org_id"];
        const fetcher = vi.fn(async () => jsonResponse(200, body));
        const result = await loadModuleCapabilities({
            api: API,
            orgId: ORG,
            getBearer: () => "tok",
            fetcher,
        });
        expect(result.status).toBe("denied");
        expect(result.code).toBe("TENANT_MISMATCH");
    });
});
