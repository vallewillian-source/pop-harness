import {
    createContext,
    createElement,
    useCallback,
    useContext,
    useEffect,
    useLayoutEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { useLocation, useNavigate, useParams } from "react-router-dom";
import { SofaButton } from "@sofacoding/sofa-ui";
import { getToken } from "../api/client";
import {
    AffordanceRegistry,
    PauseController,
    useAffordanceRegistry,
    useAssistantPaused,
} from "../assistant";
import { AssistantPanel } from "../components/assistant/AssistantPanel";
import { useAssistantDockOptional } from "../components/shell/assistantDock";
import { useFocusModeClaim } from "../components/shell/focusMode";
import { useI18n } from "../i18n";
import { useSession } from "../session/Session";
import { loginMode } from "../session/loginMode";
import { useTheme } from "../ui/theme";
import { useUiConfig, useUiConfigReady } from "../ui/UiConfigProvider";
import { PageHeader } from "../ui/PageHeader";
import type { ExtensionRegistryBuilder } from "./registry";
import { useModules } from "./modules/ModuleProvider";
import { createModuleAssistant } from "./modules/assistant";
import type { ModuleAssistant } from "./modules/contract";
import "../styles/pop-flow.css";

export const FLOW_MODULE_ABI = 1;
export const FLOW_MANIFEST_PATH = "/_pop-flow/manifest.json";
export const FLOW_ASSET_PREFIX = "/_pop-flow/assets/";
export const FLOW_ACCESS_PATH = "/v1/auth/flow-access";
export const FLOW_CAPABILITY_PREFIX = "/v1/pop-flow/orgs";
const FLOW_REQUEST_PREFIX = "/v1/pop-flow";
const FLOW_TIMEOUT_MS = 3000;
const BUILD_ID_PATTERN = /^[A-Za-z0-9._-]{1,128}$/;
const ASSET_FILE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}\.js$/;
const FLOW_METHODS = ["GET", "POST", "PUT", "PATCH"] as const;
const DENIED_REASONS: readonly string[] = [
    "denied",
    "access_denied",
    "TENANT_MISMATCH",
    "TENANT_DENIED",
    "UPSTREAM_DENIED",
    "UNAUTHORIZED",
];

export type PopFlowMethod = (typeof FLOW_METHODS)[number];
export type PopFlowPanel = "block" | "publish" | "test" | "history" | "problems";
export type PopFlowView = "map" | "list";
export type PopFlowLocale = "pt-BR" | "en-US";
export type PopFlowTheme = "light" | "dark";
export type PopFlowCapabilityStatus = "enabled" | "disabled" | "denied" | "unavailable";
export type PopFlowStatus = "disabled" | "probing" | "ready" | "unavailable";

export type PopFlowRoute =
    | {
          readonly name: "catalogue";
          readonly blank?: boolean;
          readonly template?: string;
          readonly importSource?: boolean;
      }
    | {
          readonly name: "editor";
          readonly draftId: string;
          readonly panel?: PopFlowPanel;
          readonly blockId?: string;
          readonly view?: PopFlowView;
          readonly node?: string;
          readonly problems?: boolean;
          readonly test?: boolean;
          readonly describe?: boolean;
          readonly generated?: boolean;
      };

export type PopFlowCapabilities = {
    readonly status: PopFlowCapabilityStatus;
    readonly abi: number | null;
    readonly features: readonly string[];
    readonly code?: string | null;
};

export type PopFlowManifest = {
    readonly abi: number;
    readonly entry: string;
    readonly build_id: string;
};

export type PopFlowRequest = {
    readonly method: PopFlowMethod;
    readonly path: string;
    readonly body?: unknown;
    readonly ifMatch?: string;
    readonly signal?: AbortSignal;
};

export type PopFlowResponse = {
    readonly status: number;
    readonly body: unknown;
    readonly etag?: string;
};

export type PopFlowRequestFn = (request: PopFlowRequest) => Promise<PopFlowResponse>;

export type PopFlowBotSlot = {
    claim(): () => void;
    attach?(container: HTMLElement | null): void;
    onOpenRequested?(listener: () => void): () => void;
    sendPrompt?(text: string): void;
};

export type PopFlowFocusMode = {
    claim(): () => void;
};

export type PopFlowHost = {
    readonly orgId: string;
    readonly locale: PopFlowLocale;
    readonly theme: PopFlowTheme;
    readonly route: PopFlowRoute;
    readonly capabilities: PopFlowCapabilities;
    navigate(to: PopFlowRoute): void;
    readonly request: PopFlowRequestFn;
    readonly botSlot?: PopFlowBotSlot;
    readonly focusMode?: PopFlowFocusMode;
    readonly assistant?: ModuleAssistant;
    requestAccess?(): void;
};

export type PopFlowModuleHandle = {
    update(nextHost: PopFlowHost): void;
    unmount(): void;
};

export type LoadedPopFlowModule = {
    mount(element: HTMLElement, host: PopFlowHost): PopFlowModuleHandle;
};

export type PopFlowModuleLoader = (entry: string) => Promise<LoadedPopFlowModule>;

export class PopFlowError extends Error {
    readonly code: string;
    readonly status?: number;

    constructor(code: string, status?: number) {
        super(code);
        this.name = "PopFlowError";
        this.code = code;
        this.status = status;
    }
}

const PANEL_VALUES: readonly PopFlowPanel[] = [
    "block",
    "publish",
    "test",
    "history",
    "problems",
];

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === "object" && value !== null && !Array.isArray(value);
}

function errorCode(error: unknown): string {
    if (error instanceof PopFlowError) return error.code;
    if (error instanceof DOMException && error.name === "AbortError") return "aborted";
    return "unavailable";
}

function mediaType(response: Response): string {
    return (response.headers.get("content-type") ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
}

function isJson(response: Response): boolean {
    return mediaType(response) === "application/json";
}

function isJavaScript(response: Response): boolean {
    const type = mediaType(response);
    return (
        type === "text/javascript" ||
        type === "application/javascript" ||
        type === "application/x-javascript"
    );
}

async function fetchBounded(
    input: string,
    init: RequestInit,
    timeoutMs = FLOW_TIMEOUT_MS,
): Promise<Response> {
    const controller = new AbortController();
    const parent = init.signal;
    const abort = () => controller.abort();
    if (parent !== null && parent !== undefined) {
        if (parent.aborted) controller.abort();
        else parent.addEventListener("abort", abort, { once: true });
    }
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
        return await fetch(input, { ...init, signal: controller.signal });
    } finally {
        clearTimeout(timer);
        parent?.removeEventListener("abort", abort);
    }
}

async function readJson(response: Response): Promise<unknown> {
    if (!isJson(response)) throw new PopFlowError("wrong_mime");
    const text = await response.text();
    try {
        return JSON.parse(text) as unknown;
    } catch {
        throw new PopFlowError("invalid_json");
    }
}

function safeDecode(value: string): string {
    try {
        return decodeURIComponent(value);
    } catch {
        throw new PopFlowError("invalid_path");
    }
}

export function parsePopFlowManifest(value: unknown, origin: string): PopFlowManifest {
    if (!isRecord(value)) throw new PopFlowError("invalid_manifest");
    const abi = value["abi"];
    const entry = value["entry"];
    const buildId = value["build_id"];
    if (typeof abi !== "number" || !Number.isInteger(abi) || abi !== FLOW_MODULE_ABI) {
        throw new PopFlowError("incompatible_abi");
    }
    if (typeof entry !== "string" || entry === "" || entry.length > 2048) {
        throw new PopFlowError("invalid_entry");
    }
    if (typeof buildId !== "string" || !BUILD_ID_PATTERN.test(buildId)) {
        throw new PopFlowError("invalid_build");
    }
    let url: URL;
    try {
        url = new URL(entry, origin);
    } catch {
        throw new PopFlowError("invalid_entry");
    }
    if (url.origin !== origin || url.search !== "" || url.hash !== "") {
        throw new PopFlowError("invalid_entry");
    }
    if (!url.pathname.startsWith(FLOW_ASSET_PREFIX)) {
        throw new PopFlowError("invalid_entry");
    }
    const file = safeDecode(url.pathname.slice(FLOW_ASSET_PREFIX.length));
    if (!ASSET_FILE_PATTERN.test(file)) throw new PopFlowError("invalid_entry");
    return { abi, entry: url.pathname, build_id: buildId };
}

export async function loadPopFlowManifest(signal?: AbortSignal): Promise<PopFlowManifest> {
    const response = await fetchBounded(FLOW_MANIFEST_PATH, {
        method: "GET",
        headers: { accept: "application/json" },
        cache: "no-store",
        credentials: "same-origin",
        signal,
    });
    if (!response.ok) throw new PopFlowError("manifest_unavailable");
    return parsePopFlowManifest(await readJson(response), window.location.origin);
}

export type PopFlowAccess = {
    readonly accessToken: string;
    readonly expiresAt: number;
    readonly tenant: string;
};

function credentialClaims(token: string): Record<string, unknown> | null {
    const segments = token.split(".");
    if (segments.length !== 3) return null;
    const payload = segments[1] ?? "";
    if (payload === "") return null;
    const padded = payload.replace(/-/g, "+").replace(/_/g, "/");
    try {
        const decoded = atob(padded + "=".repeat((4 - (padded.length % 4)) % 4));
        const parsed: unknown = JSON.parse(decoded);
        return isRecord(parsed) ? parsed : null;
    } catch {
        return null;
    }
}

function nonEmptyString(value: unknown): string | null {
    return typeof value === "string" && value.trim() !== "" ? value.trim() : null;
}

function credentialTenant(token: string): string | null {
    const claims = credentialClaims(token);
    return claims === null ? null : nonEmptyString(claims["org_id"]);
}

export function parsePopFlowAccess(value: unknown): PopFlowAccess {
    if (!isRecord(value)) throw new PopFlowError("invalid_access");
    const token = value["access_token"];
    const expiresIn = value["expires_in"];
    if (typeof token !== "string" || token.trim() === "") {
        throw new PopFlowError("invalid_access");
    }
    if (typeof expiresIn !== "number" || !Number.isFinite(expiresIn) || expiresIn <= 0) {
        throw new PopFlowError("invalid_access");
    }
    const declared = nonEmptyString(value["org_id"]);
    const signed = credentialTenant(token);
    if (declared !== null && signed !== null && declared !== signed) {
        throw new PopFlowError("TENANT_MISMATCH");
    }
    const tenant = declared ?? signed;
    if (tenant === null) throw new PopFlowError("invalid_access");
    return { accessToken: token, expiresAt: Date.now() + expiresIn * 1000, tenant };
}

export async function exchangePopFlowAccess(signal?: AbortSignal): Promise<PopFlowAccess> {
    const human = getToken();
    if (human === null) throw new PopFlowError("access_denied");
    const response = await fetchBounded(FLOW_ACCESS_PATH, {
        method: "POST",
        headers: { accept: "application/json", authorization: `Bearer ${human}` },
        cache: "no-store",
        credentials: "same-origin",
        signal,
    });
    if (response.status === 401 || response.status === 403) {
        throw new PopFlowError("access_denied", response.status);
    }
    if (!response.ok) throw new PopFlowError("access_unavailable");
    return parsePopFlowAccess(await readJson(response));
}

async function exchangeAccessWithRetry(
    signal: AbortSignal | undefined,
    refreshForTab: (() => Promise<string | null>) | undefined,
): Promise<PopFlowAccess> {
    try {
        return await exchangePopFlowAccess(signal);
    } catch (error) {
        if (
            refreshForTab === undefined ||
            !(error instanceof PopFlowError) ||
            error.code !== "access_denied" ||
            error.status !== 403
        ) {
            throw error;
        }
        const token = await refreshForTab();
        if (token === null) throw error;
        return await exchangePopFlowAccess(signal);
    }
}

export function parsePopFlowCapabilities(value: unknown): PopFlowCapabilities {
    if (!isRecord(value)) throw new PopFlowError("invalid_capabilities");
    const status = value["status"];
    if (
        status !== "enabled" &&
        status !== "disabled" &&
        status !== "denied" &&
        status !== "unavailable"
    ) {
        throw new PopFlowError("invalid_capabilities");
    }
    const abi = value["abi"];
    const featureValues = value["features"];
    const features =
        Array.isArray(featureValues) &&
        featureValues.every((feature): feature is string => typeof feature === "string")
            ? featureValues
            : [];
    if (status === "enabled") {
        if (typeof abi !== "number" || !Number.isInteger(abi)) {
            return { status: "unavailable", abi: null, features: [] };
        }
        if (abi !== FLOW_MODULE_ABI) {
            throw new PopFlowError("incompatible_abi");
        }
        return { status: "enabled", abi, features };
    }
    return {
        status,
        abi: typeof abi === "number" && Number.isInteger(abi) ? abi : null,
        features: [],
    };
}

function capabilityErrorCode(value: unknown): string | null {
    if (!isRecord(value)) return null;
    const error = value["error"];
    if (!isRecord(error)) return null;
    return nonEmptyString(error["code"]);
}

async function readCapabilityErrorCode(response: Response): Promise<string | null> {
    if (!isJson(response)) return null;
    try {
        return capabilityErrorCode(await readJson(response));
    } catch {
        return null;
    }
}

export async function loadPopFlowCapabilities(
    orgId: string,
    accessToken: string,
    signal?: AbortSignal,
): Promise<PopFlowCapabilities> {
    const response = await fetchBounded(
        `${FLOW_CAPABILITY_PREFIX}/${encodeURIComponent(orgId)}/capabilities`,
        {
            method: "GET",
            headers: {
                accept: "application/json",
                authorization: `Bearer ${accessToken}`,
            },
            cache: "no-store",
            credentials: "same-origin",
            signal,
        },
    );
    if (response.status === 401 || response.status === 403) {
        const code = await readCapabilityErrorCode(response);
        return code === null
            ? { status: "denied", abi: null, features: [] }
            : { status: "denied", abi: null, features: [], code };
    }
    if (!response.ok) return { status: "unavailable", abi: null, features: [] };
    const body = await readJson(response);
    const declared = isRecord(body) ? nonEmptyString(body["org_id"]) : null;
    if (declared !== null && declared !== orgId) {
        return { status: "denied", abi: null, features: [], code: "TENANT_MISMATCH" };
    }
    const capabilities = parsePopFlowCapabilities(body);
    if (capabilities.status === "enabled") return capabilities;
    const code = capabilityErrorCode(body);
    return code === null ? capabilities : { ...capabilities, code };
}

async function defaultImportModule(entry: string): Promise<unknown> {
    return import(/* @vite-ignore */ entry) as Promise<unknown>;
}

export async function loadPopFlowModule(
    entry: string,
    importer: (entry: string) => Promise<unknown> = defaultImportModule,
    signal?: AbortSignal,
): Promise<LoadedPopFlowModule> {
    const manifest = parsePopFlowManifest(
        {
            abi: FLOW_MODULE_ABI,
            entry,
            build_id: "runtime",
        },
        window.location.origin,
    );
    const response = await fetchBounded(manifest.entry, {
        method: "GET",
        headers: { accept: "text/javascript" },
        cache: "force-cache",
        credentials: "same-origin",
        signal,
    });
    if (!response.ok) throw new PopFlowError("asset_unavailable");
    if (!isJavaScript(response)) throw new PopFlowError("wrong_mime");
    const loaded: unknown = await importer(manifest.entry);
    if (!isRecord(loaded)) throw new PopFlowError("invalid_module");
    const declaredAbi = loaded["FLOW_MODULE_ABI"];
    if (
        typeof declaredAbi === "number" &&
        Number.isInteger(declaredAbi) &&
        declaredAbi !== FLOW_MODULE_ABI
    ) {
        throw new PopFlowError("incompatible_abi");
    }
    const mount = loaded["mount"] ?? loaded["default"];
    if (typeof mount !== "function") throw new PopFlowError("invalid_module");
    return { mount: mount as LoadedPopFlowModule["mount"] };
}

export function popFlowRequestPath(orgId: string, request: PopFlowRequest): string {
    if (!FLOW_METHODS.includes(request.method)) {
        throw new PopFlowError("method_denied");
    }
    const path = request.path.trim();
    if (!path.startsWith("/") || path.startsWith("//") || path.includes("\\") || path.includes("#")) {
        throw new PopFlowError("path_denied");
    }
    let url: URL;
    try {
        url = new URL(`${FLOW_REQUEST_PREFIX}${path}`, window.location.origin);
    } catch {
        throw new PopFlowError("path_denied");
    }
    if (url.origin !== window.location.origin) throw new PopFlowError("path_denied");
    const segments = url.pathname
        .split("/")
        .filter((segment) => segment !== "")
        .map(safeDecode);
    if (segments.includes("..") || segments.includes(".")) {
        throw new PopFlowError("path_denied");
    }
    if (
        segments[0] !== "v1" ||
        segments[1] !== "pop-flow" ||
        segments[2] !== "orgs" ||
        segments[3] !== orgId
    ) {
        throw new PopFlowError("tenant_denied");
    }
    return `${url.pathname}${url.search}`;
}

async function sendFlowRequest(
    orgId: string,
    token: string,
    request: PopFlowRequest,
): Promise<PopFlowResponse> {
    const target = popFlowRequestPath(orgId, request);
    const headers = new Headers({ accept: "application/json" });
    headers.set("authorization", `Bearer ${token}`);
    if (request.ifMatch !== undefined) headers.set("if-match", request.ifMatch);
    const init: RequestInit = {
        method: request.method,
        headers,
        cache: "no-store",
        credentials: "same-origin",
        signal: request.signal,
    };
    if (request.body !== undefined && request.method !== "GET") {
        headers.set("content-type", "application/json");
        init.body = JSON.stringify(request.body);
    }
    const response = await fetchBounded(target, init);
    const text = await response.text();
    let body: unknown;
    if (text !== "") {
        try {
            body = JSON.parse(text) as unknown;
        } catch {
            body = text;
        }
    }
    const etag = response.headers.get("etag");
    return etag === null
        ? { status: response.status, body }
        : { status: response.status, body, etag };
}

type Discovery = {
    readonly status: PopFlowStatus;
    readonly orgId: string | null;
    readonly tenant: string | null;
    readonly manifest: PopFlowManifest | null;
    readonly capabilities: PopFlowCapabilities | null;
    readonly entry: string | null;
    readonly reason: string | null;
};

const DISABLED_DISCOVERY: Discovery = {
    status: "disabled",
    orgId: null,
    tenant: null,
    manifest: null,
    capabilities: null,
    entry: null,
    reason: null,
};

export type PopFlowContextValue = {
    readonly status: PopFlowStatus;
    readonly available: boolean;
    readonly tenant: string | null;
    readonly manifest: PopFlowManifest | null;
    readonly capabilities: PopFlowCapabilities | null;
    readonly entry: string | null;
    readonly reason: string | null;
    readonly moduleLoader: PopFlowModuleLoader;
    refresh(): void;
    request: PopFlowRequestFn;
};

const EmptyContext: PopFlowContextValue = {
    status: "disabled",
    available: false,
    tenant: null,
    manifest: null,
    capabilities: null,
    entry: null,
    reason: null,
    moduleLoader: loadPopFlowModule,
    refresh: () => undefined,
    request: async () => {
        throw new PopFlowError("disabled");
    },
};

const PopFlowContext = createContext<PopFlowContextValue>(EmptyContext);

type FlowCredential = {
    readonly orgId: string;
    readonly tenant: string;
    readonly token: string;
    readonly expiresAt: number;
};

type InFlight = {
    readonly orgId: string;
    readonly promise: Promise<FlowCredential>;
};

export function PopFlowProvider({
    orgId,
    moduleLoader = loadPopFlowModule,
    children,
}: {
    orgId: string;
    moduleLoader?: PopFlowModuleLoader;
    children: ReactNode;
}) {
    const config = useUiConfig();
    const configReady = useUiConfigReady();
    const { session, refreshForTab } = useSession();
    const [discovery, setDiscovery] = useState<Discovery>(DISABLED_DISCOVERY);
    const [attempt, setAttempt] = useState(0);
    const credential = useRef<FlowCredential | null>(null);
    const inFlight = useRef<InFlight | null>(null);
    const tenantRef = useRef<string | null>(null);
    const orgRef = useRef(orgId);
    orgRef.current = orgId;

    const member =
        session !== null &&
        session.kind === "human" &&
        session.orgs.some((org) => org.id === orgId);
    const enabled =
        configReady &&
        config.pop_flow === true &&
        loginMode(config) === "account" &&
        member &&
        orgId !== "";
    const enabledRef = useRef(enabled);
    enabledRef.current = enabled;

    const exchange = useCallback(
        async (signal?: AbortSignal): Promise<FlowCredential> => {
            const expected = tenantRef.current;
            const current = credential.current;
            if (
                current !== null &&
                current.orgId === orgId &&
                (expected === null || current.tenant === expected) &&
                Date.now() < current.expiresAt - 10_000
            ) {
                return current;
            }
            const pending = inFlight.current;
            if (pending !== null && pending.orgId === orgId) return pending.promise;
            const promise = exchangeAccessWithRetry(signal, refreshForTab).then((access) => {
                const next: FlowCredential = {
                    orgId,
                    tenant: access.tenant,
                    token: access.accessToken,
                    expiresAt: access.expiresAt,
                };
                if (orgRef.current === orgId) credential.current = next;
                return next;
            });
            const entry: InFlight = { orgId, promise };
            inFlight.current = entry;
            try {
                return await promise;
            } finally {
                if (inFlight.current === entry) inFlight.current = null;
            }
        },
        [orgId, refreshForTab],
    );

    const refresh = useCallback(() => setAttempt((current) => current + 1), []);

    useEffect(() => {
        credential.current = null;
        inFlight.current = null;
        tenantRef.current = null;
        if (!enabled) {
            setDiscovery(DISABLED_DISCOVERY);
            return;
        }
        const controller = new AbortController();
        let active = true;
        setDiscovery({
            status: "probing",
            orgId,
            tenant: null,
            manifest: null,
            capabilities: null,
            entry: null,
            reason: null,
        });
        void (async () => {
            try {
                const manifest = await loadPopFlowManifest(controller.signal);
                if (!active) return;
                const access = await exchange(controller.signal);
                if (!active) return;
                const capabilities = await loadPopFlowCapabilities(
                    access.tenant,
                    access.token,
                    controller.signal,
                );
                if (!active) return;
                if (capabilities.status !== "enabled") {
                    setDiscovery({
                        status: "unavailable",
                        orgId,
                        tenant: access.tenant,
                        manifest: null,
                        capabilities,
                        entry: null,
                        reason: capabilities.code ?? capabilities.status,
                    });
                    return;
                }
                if (capabilities.abi !== manifest.abi) {
                    setDiscovery({
                        status: "unavailable",
                        orgId,
                        tenant: access.tenant,
                        manifest: null,
                        capabilities: null,
                        entry: null,
                        reason: "incompatible_abi",
                    });
                    return;
                }
                tenantRef.current = access.tenant;
                setDiscovery({
                    status: "ready",
                    orgId,
                    tenant: access.tenant,
                    manifest,
                    capabilities,
                    entry: manifest.entry,
                    reason: null,
                });
            } catch (error) {
                if (!active || controller.signal.aborted) return;
                setDiscovery({
                    status: "unavailable",
                    orgId,
                    tenant: null,
                    manifest: null,
                    capabilities: null,
                    entry: null,
                    reason: errorCode(error),
                });
            }
        })();
        return () => {
            active = false;
            controller.abort();
            credential.current = null;
            inFlight.current = null;
            tenantRef.current = null;
        };
    }, [attempt, enabled, exchange, orgId]);

    const request = useCallback<PopFlowRequestFn>(
        async (next) => {
            if (!enabledRef.current) throw new PopFlowError("disabled");
            const expected = tenantRef.current;
            if (expected === null || orgRef.current !== orgId) {
                throw new PopFlowError("stale_org");
            }
            const current = await exchange(next.signal);
            if (orgRef.current !== orgId) throw new PopFlowError("stale_org");
            if (current.tenant !== expected) throw new PopFlowError("TENANT_MISMATCH");
            const first = await sendFlowRequest(expected, current.token, next);
            if (orgRef.current !== orgId) throw new PopFlowError("stale_org");
            if (first.status !== 401) return first;
            credential.current = null;
            const renewed = await exchange(next.signal);
            if (orgRef.current !== orgId) throw new PopFlowError("stale_org");
            if (renewed.tenant !== expected) throw new PopFlowError("TENANT_MISMATCH");
            const retried = await sendFlowRequest(expected, renewed.token, next);
            if (orgRef.current !== orgId) throw new PopFlowError("stale_org");
            return retried;
        },
        [exchange, orgId],
    );

    const sameOrg = discovery.orgId === orgId;
    const status: PopFlowStatus = sameOrg
        ? discovery.status
        : enabled
          ? "probing"
          : "disabled";
    const available = sameOrg && discovery.status === "ready";

    const value = useMemo<PopFlowContextValue>(
        () => ({
            status,
            available,
            tenant: sameOrg ? discovery.tenant : null,
            manifest: sameOrg ? discovery.manifest : null,
            capabilities: sameOrg ? discovery.capabilities : null,
            entry: sameOrg ? discovery.entry : null,
            reason: sameOrg ? discovery.reason : null,
            moduleLoader,
            refresh,
            request,
        }),
        [
            available,
            discovery.capabilities,
            discovery.entry,
            discovery.manifest,
            discovery.reason,
            discovery.tenant,
            moduleLoader,
            refresh,
            request,
            sameOrg,
            status,
        ],
    );

    return <PopFlowContext.Provider value={value}>{children}</PopFlowContext.Provider>;
}

export function usePopFlow(): PopFlowContextValue {
    return useContext(PopFlowContext);
}

function isPanel(value: string | null): value is PopFlowPanel {
    return value !== null && PANEL_VALUES.includes(value as PopFlowPanel);
}

function isFlag(params: URLSearchParams, name: string): boolean {
    const value = params.get(name);
    return value === "1" || value === "true";
}

function derivedPanel(
    route: Extract<PopFlowRoute, { readonly name: "editor" }>,
): PopFlowPanel | undefined {
    if (route.describe === true) return undefined;
    if (route.generated === true) return "publish";
    if (route.problems === true) return "problems";
    if (route.test === true) return "test";
    if (route.node !== undefined && route.node !== "") return "block";
    return undefined;
}

export function popFlowRouteFromLocation(
    pathname: string,
    search: string,
    orgId: string,
): PopFlowRoute {
    const base = `/orgs/${encodeURIComponent(orgId)}/flows`;
    const params = new URLSearchParams(search);
    const template = params.get("template");
    if (pathname === base || pathname === `${base}/`) {
        return {
            name: "catalogue",
            ...(params.get("blank") === "1" ? { blank: true } : {}),
            ...(template !== null && template !== "" ? { template } : {}),
            ...(params.get("import") === "1" ? { importSource: true } : {}),
        };
    }
    if (!pathname.startsWith(`${base}/`)) return { name: "catalogue" };
    let draftId: string;
    try {
        draftId = decodeURIComponent(pathname.slice(base.length + 1));
    } catch {
        return { name: "catalogue" };
    }
    if (draftId === "" || draftId.includes("/")) return { name: "catalogue" };
    const panel = params.get("panel");
    const blockId = params.get("block");
    const view = params.get("view");
    const node = params.get("node");
    return {
        name: "editor",
        draftId,
        ...(isPanel(panel) ? { panel } : {}),
        ...(blockId !== null && blockId !== "" ? { blockId } : {}),
        ...(view === "list" ? { view } : {}),
        ...(node !== null && node !== "" ? { node } : {}),
        ...(isFlag(params, "problems") ? { problems: true } : {}),
        ...(isFlag(params, "test") ? { test: true } : {}),
        ...(isFlag(params, "describe") ? { describe: true } : {}),
        ...(isFlag(params, "generated") ? { generated: true } : {}),
    };
}

export function popFlowPath(orgId: string, route: PopFlowRoute): string {
    const base = `/orgs/${encodeURIComponent(orgId)}/flows`;
    const params = new URLSearchParams();
    if (route.name === "catalogue") {
        if (route.blank === true) params.set("blank", "1");
        if (route.template !== undefined && route.template !== "") {
            params.set("template", route.template);
        }
        if (route.importSource === true) params.set("import", "1");
        const query = params.toString();
        return query === "" ? base : `${base}?${query}`;
    }
    const panel = route.panel ?? derivedPanel(route);
    if (panel !== undefined) params.set("panel", panel);
    const blockId =
        route.blockId !== undefined && route.blockId !== ""
            ? route.blockId
            : route.node !== undefined && route.node !== ""
              ? route.node
              : undefined;
    if (blockId !== undefined) params.set("block", blockId);
    if (route.view === "list") params.set("view", "list");
    if (route.node !== undefined && route.node !== "") params.set("node", route.node);
    if (route.problems === true) params.set("problems", "1");
    if (route.test === true) params.set("test", "1");
    if (route.describe === true) params.set("describe", "1");
    if (route.generated === true) params.set("generated", "1");
    const query = params.toString();
    const target = `${base}/${encodeURIComponent(route.draftId)}`;
    return query === "" ? target : `${target}?${query}`;
}

function FlowFallback({
    title,
    message,
    retry,
    reason,
}: {
    title: string;
    message: string;
    retry?: () => void;
    reason?: string | null;
}) {
    const { translate } = useI18n();
    return (
        <section className="poph-popflow" data-pop-flow-reason={reason ?? undefined}>
            <PageHeader title={title} />
            <div className="poph-popflow__state">
                <p className="poph-popflow__message">{message}</p>
                {retry !== undefined && (
                    <SofaButton variant="subtle" onClick={retry}>
                        {translate("navigation.popFlowRetry")}
                    </SofaButton>
                )}
            </div>
        </section>
    );
}

function newPromptId(counter: { current: number }): string {
    const cryptoObject = globalThis.crypto;
    if (cryptoObject !== undefined && typeof cryptoObject.randomUUID === "function") {
        try {
            return cryptoObject.randomUUID();
        } catch {
            counter.current += 1;
            return `prompt-${counter.current}`;
        }
    }
    counter.current += 1;
    return `prompt-${counter.current}`;
}

function PopFlowBotPanel({
    orgId,
    draftId,
    pendingPrompt,
    onPromptConsumed,
}: {
    orgId: string;
    draftId: string;
    pendingPrompt: { readonly id: string; readonly text: string } | null;
    onPromptConsumed: (id: string) => void;
}) {
    const fallback = useRef<{ registry: AffordanceRegistry; pause: PauseController } | null>(null);
    if (fallback.current === null) {
        fallback.current = {
            registry: new AffordanceRegistry(),
            pause: new PauseController(),
        };
    }
    let registry = fallback.current.registry;
    let shellPaused = false;
    try {
        registry = useAffordanceRegistry();
    } catch {
        registry = fallback.current.registry;
    }
    try {
        shellPaused = useAssistantPaused().paused;
    } catch {
        shellPaused = false;
    }
    const pause = useMemo(() => new PauseController(), []);
    useEffect(() => {
        pause.set(shellPaused);
    }, [pause, shellPaused]);
    return (
        <AssistantPanel
            orgId={orgId}
            routeId="flows.editor"
            scope={`flow:${draftId}`}
            variant="inbox"
            registry={registry}
            pause={pause}
            pendingPrompt={pendingPrompt}
            onPromptConsumed={onPromptConsumed}
        />
    );
}

export function registerPopFlowExtension(
    builder: ExtensionRegistryBuilder,
): ExtensionRegistryBuilder {
    return builder
        .route({
            path: "/orgs/:orgId/flows",
            element: createElement(PopFlowScreen),
        })
        .route({
            path: "/orgs/:orgId/flows/*",
            element: createElement(PopFlowScreen),
        });
}

export function PopFlowScreen() {
    const { orgId = "" } = useParams();
    const location = useLocation();
    const navigate = useNavigate();
    const { locale, translate } = useI18n();
    const { theme } = useTheme();
    const dock = useAssistantDockOptional();
    const claimFocus = useFocusModeClaim();
    const popFlow = usePopFlow();
    const moduleHost = useModules();
    const assistant = useMemo(
        () =>
            moduleHost.assistantAsk === undefined
                ? undefined
                : createModuleAssistant(moduleHost.assistantAsk),
        [moduleHost.assistantAsk],
    );
    const [loadError, setLoadError] = useState(false);
    const [loadAttempt, setLoadAttempt] = useState(0);
    const [mounted, setMounted] = useState(false);
    const [botTarget, setBotTarget] = useState<HTMLElement | null>(null);
    const [pendingPrompt, setPendingPrompt] = useState<{
        readonly id: string;
        readonly text: string;
    } | null>(null);
    const openListeners = useRef<Set<() => void>>(new Set());
    const promptCounter = useRef(0);
    const mountElement = useRef<HTMLDivElement>(null);
    const handle = useRef<PopFlowModuleHandle | null>(null);
    const focusReleases = useRef<Set<() => void>>(new Set());
    const dockRef = useRef(dock);
    dockRef.current = dock;
    const route = useMemo(
        () => popFlowRouteFromLocation(location.pathname, location.search, orgId),
        [location.pathname, location.search, orgId],
    );
    const botSlot = useMemo<PopFlowBotSlot>(
        () => ({
            claim() {
                const current = dockRef.current;
                if (current === null) return () => undefined;
                const reopen = current.open;
                if (reopen) current.close();
                let released = false;
                return () => {
                    if (released) return;
                    released = true;
                    if (reopen) current.show();
                };
            },
            attach(container) {
                setBotTarget(container);
            },
            onOpenRequested(listener) {
                openListeners.current.add(listener);
                return () => {
                    openListeners.current.delete(listener);
                };
            },
            sendPrompt(text) {
                setPendingPrompt({ id: newPromptId(promptCounter), text });
            },
        }),
        [],
    );
    const focusMode = useMemo<PopFlowFocusMode>(
        () => ({
            claim() {
                const release = claimFocus();
                let released = false;
                const finish = () => {
                    if (released) return;
                    released = true;
                    focusReleases.current.delete(finish);
                    release();
                };
                focusReleases.current.add(finish);
                return finish;
            },
        }),
        [claimFocus],
    );
    const hostOrg = popFlow.tenant ?? orgId;
    const host = useMemo<PopFlowHost>(
        () => ({
            orgId: hostOrg,
            locale,
            theme,
            route,
            capabilities: popFlow.capabilities ?? {
                status: "unavailable",
                abi: null,
                features: [],
            },
            navigate(next) {
                navigate(popFlowPath(orgId, next));
            },
            request: popFlow.request,
            botSlot,
            focusMode,
            ...(assistant === undefined ? {} : { assistant }),
        }),
        [
            assistant,
            botSlot,
            focusMode,
            hostOrg,
            locale,
            navigate,
            orgId,
            popFlow.capabilities,
            popFlow.request,
            route,
            theme,
        ],
    );
    const hostRef = useRef(host);
    hostRef.current = host;

    const isEditor = route.name === "editor";
    const editorDraftId = route.name === "editor" ? route.draftId : null;
    const dockOpen = dock?.open ?? false;
    const closeDock = dock?.close;
    useLayoutEffect(() => {
        if (!isEditor || !dockOpen || closeDock === undefined) return;
        closeDock();
        for (const listener of Array.from(openListeners.current)) listener();
    }, [closeDock, dockOpen, isEditor]);

    useEffect(() => {
        if (route.name === "editor") return;
        setBotTarget(null);
        setPendingPrompt(null);
    }, [route.name]);

    useEffect(
        () => () => {
            setBotTarget(null);
            setPendingPrompt(null);
        },
        [],
    );

    useEffect(() => {
        handle.current?.update(host);
    }, [host]);

    useEffect(() => {
        if (popFlow.status !== "ready" || popFlow.entry === null) {
            setMounted(false);
            return;
        }
        let active = true;
        setLoadError(false);
        setMounted(false);
        void popFlow
            .moduleLoader(popFlow.entry)
            .then((module) => {
                if (!active || mountElement.current === null) return;
                try {
                    handle.current = module.mount(mountElement.current, hostRef.current);
                    setMounted(true);
                } catch {
                    if (active) setLoadError(true);
                }
            })
            .catch(() => {
                if (active) setLoadError(true);
            });
        return () => {
            active = false;
            handle.current?.unmount();
            handle.current = null;
            const outstanding = Array.from(focusReleases.current);
            focusReleases.current.clear();
            for (const release of outstanding) release();
        };
    }, [loadAttempt, popFlow.entry, popFlow.moduleLoader, popFlow.status]);

    if (popFlow.status === "disabled") {
        return (
            <FlowFallback
                title={translate("navigation.popFlow")}
                message={translate("navigation.popFlowDisabled")}
            />
        );
    }
    if (popFlow.status === "probing") {
        return (
            <FlowFallback
                title={translate("navigation.popFlow")}
                message={translate("navigation.popFlowLoading")}
            />
        );
    }
    if (popFlow.status === "unavailable") {
        const denied = popFlow.reason !== null && DENIED_REASONS.includes(popFlow.reason);
        return (
            <FlowFallback
                title={translate("navigation.popFlow")}
                message={translate(
                    denied ? "navigation.popFlowDenied" : "navigation.popFlowUnavailable",
                )}
                retry={popFlow.refresh}
                reason={popFlow.reason}
            />
        );
    }
    if (loadError) {
        return (
            <FlowFallback
                title={translate("navigation.popFlow")}
                message={translate("navigation.popFlowMountError")}
                retry={() => {
                    setLoadError(false);
                    setLoadAttempt((current) => current + 1);
                }}
            />
        );
    }
    return (
        <>
            <section className="poph-popflow" aria-busy={!mounted}>
                {!mounted && (
                    <p className="poph-popflow__loading">
                        {translate("navigation.popFlowLoading")}
                    </p>
                )}
                <div
                    ref={mountElement}
                    className="poph-popflow__mount"
                    data-pop-flow-host={hostOrg}
                />
            </section>
            {botTarget !== null &&
                editorDraftId !== null &&
                createPortal(
                    <PopFlowBotPanel
                        orgId={orgId}
                        draftId={editorDraftId}
                        pendingPrompt={pendingPrompt}
                        onPromptConsumed={(id) =>
                            setPendingPrompt((current) => (current?.id === id ? null : current))
                        }
                    />,
                    botTarget,
                )}
        </>
    );
}
