import {
    MODULE_ABI,
    ModuleError,
    type ModuleCapabilities,
} from "./contract";
import {
    fetchBounded,
    isJson,
    nonEmptyString,
    readJson,
    type FetchFn,
} from "./manifest";

const CAPABILITIES_TIMEOUT_MS = 3000;
const TENANT_MISMATCH = "TENANT_MISMATCH";

export function parseModuleCapabilities(value: unknown): ModuleCapabilities {
    if (typeof value !== "object" || value === null || Array.isArray(value)) {
        throw new ModuleError("invalid_capabilities");
    }
    const record = value as Record<string, unknown>;
    const status = record["status"];
    if (
        status !== "enabled" &&
        status !== "disabled" &&
        status !== "denied" &&
        status !== "unavailable"
    ) {
        throw new ModuleError("invalid_capabilities");
    }
    const abi = record["abi"];
    const featureValues = record["features"];
    const features =
        Array.isArray(featureValues) &&
        featureValues.every((feature): feature is string => typeof feature === "string")
            ? featureValues
            : [];
    const orgId = nonEmptyString(record["org_id"]);
    if (status === "enabled") {
        if (typeof abi !== "number" || !Number.isInteger(abi)) {
            return { status: "unavailable", abi: null, orgId, features: [] };
        }
        if (abi !== MODULE_ABI) {
            throw new ModuleError("incompatible_abi");
        }
        return { status: "enabled", abi, orgId, features };
    }
    return {
        status,
        abi: typeof abi === "number" && Number.isInteger(abi) ? abi : null,
        orgId,
        features: [],
    };
}

export function capabilityErrorCode(value: unknown): string | null {
    if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
    const error = (value as Record<string, unknown>)["error"];
    if (typeof error !== "object" || error === null || Array.isArray(error)) return null;
    return nonEmptyString((error as Record<string, unknown>)["code"]);
}

async function readCapabilityErrorCode(response: Response): Promise<string | null> {
    if (!isJson(response)) return null;
    try {
        return capabilityErrorCode(await readJson(response));
    } catch {
        return null;
    }
}

export type CapabilitiesProbe = {
    readonly api: string;
    readonly orgId: string;
    readonly getBearer: () => string | null;
    readonly refreshForTab?: () => Promise<string | null>;
    readonly signal?: AbortSignal;
    readonly fetcher?: FetchFn;
    readonly timeoutMs?: number;
};

function denied(code: string, orgId: string | null): ModuleCapabilities {
    return { status: "denied", abi: null, orgId, features: [], code };
}

async function probeOnce(probe: CapabilitiesProbe, bearer: string): Promise<ModuleCapabilities> {
    const response = await fetchBounded(
        `${probe.api}capabilities`,
        {
            method: "GET",
            headers: {
                accept: "application/json",
                authorization: `Bearer ${bearer}`,
            },
            cache: "no-store",
            credentials: "same-origin",
            signal: probe.signal,
        },
        probe.timeoutMs ?? CAPABILITIES_TIMEOUT_MS,
        probe.fetcher,
    );
    if (response.status === 401 || response.status === 403) {
        const code = await readCapabilityErrorCode(response);
        return denied(code ?? "denied", null);
    }
    if (!response.ok) return { status: "unavailable", abi: null, orgId: null, features: [] };
    const body = await readJson(response);
    const declared =
        typeof body === "object" && body !== null && !Array.isArray(body)
            ? nonEmptyString((body as Record<string, unknown>)["org_id"])
            : null;
    if (declared !== null && declared !== probe.orgId) {
        return denied(TENANT_MISMATCH, declared);
    }
    const capabilities = parseModuleCapabilities(body);
    if (capabilities.status === "enabled" && capabilities.orgId !== probe.orgId) {
        return denied(TENANT_MISMATCH, capabilities.orgId);
    }
    if (capabilities.status === "enabled") return capabilities;
    const code = capabilityErrorCode(body);
    return code === null ? capabilities : { ...capabilities, code };
}

function needsReprobe(capabilities: ModuleCapabilities): boolean {
    return (
        capabilities.status === "denied" &&
        (capabilities.code === TENANT_MISMATCH || capabilities.code === "denied")
    );
}

export async function loadModuleCapabilities(
    probe: CapabilitiesProbe,
): Promise<ModuleCapabilities> {
    const bearer = probe.getBearer();
    if (bearer === null || bearer.trim() === "") {
        return denied("missing_bearer", null);
    }
    const first = await probeOnce(probe, bearer);
    if (!needsReprobe(first) || probe.refreshForTab === undefined) {
        return first;
    }
    let refreshed: string | null;
    try {
        refreshed = await probe.refreshForTab();
    } catch {
        return first;
    }
    if (refreshed === null || refreshed.trim() === "") {
        return first;
    }
    return probeOnce(probe, refreshed);
}
